//! CGImage 编码 / 缩放原语（ImageIO + CoreGraphics，线程安全、不经 AppKit）：按 UTI
//! 编码为字节；等比缩进目标尺寸后编码 JPEG。window-manager 窗口切换器缩略图消费。

#![cfg(target_os = "macos")]

use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use std::ffi::c_void;

//（clashing_extern_declarations 对类型而非 ABI 敏感）。
#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    fn CFDataCreateMutable(allocator: *mut c_void, capacity: isize) -> *mut c_void;
    fn CGImageDestinationCreateWithData(
        data: *mut c_void,
        uti: *const c_void,
        count: usize,
        options: *mut c_void,
    ) -> *mut c_void;
    fn CGImageDestinationAddImage(dst: *mut c_void, image: *mut c_void, properties: *mut c_void);
    fn CGImageDestinationFinalize(dst: *mut c_void) -> bool;
    fn CFDataGetLength(data: *mut c_void) -> isize;
    fn CFDataGetBytePtr(data: *mut c_void) -> *const u8;
    fn CFRelease(cf: *mut c_void);
    // ── CoreGraphics 位图缩放（与 image 扩展桥声明逐字一致）──
    fn CGImageGetTypeID() -> core_foundation::base::CFTypeID;
    fn CGImageGetWidth(image: *mut c_void) -> usize;
    fn CGImageGetHeight(image: *mut c_void) -> usize;
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    pub(super) fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: *mut c_void,
        bitmap_info: u32,
    ) -> *mut c_void;
    fn CGContextSetInterpolationQuality(ctx: *mut c_void, quality: i32);
    fn CGContextSetRGBFillColor(ctx: *mut c_void, r: f64, g: f64, b: f64, a: f64);
    fn CGContextFillRect(ctx: *mut c_void, rect: objc2_foundation::NSRect);
    fn CGContextDrawImage(ctx: *mut c_void, rect: objc2_foundation::NSRect, image: *mut c_void);
    fn CGBitmapContextCreateImage(ctx: *mut c_void) -> *mut c_void;
    fn CGBitmapContextGetData(ctx: *const c_void) -> *const u8;
    fn CGContextRelease(ctx: *mut c_void);
    fn CGColorSpaceRelease(space: *mut c_void);
}

/// Create 规则 CFMutableData 的 RAII 守卫（drop 即 CFRelease）。
struct MutableData(*mut c_void);
impl Drop for MutableData {
    fn drop(&mut self) {
        // SAFETY: self.0 由 CFDataCreateMutable Create 规则获得
        unsafe { CFRelease(self.0) };
    }
}

/// CGImage → 编码字节。`uti` 为 ImageIO 类型（`public.jpeg` / `public.png`），
/// `quality` 仅对有损格式生效（0.0–1.0）。`image` 为 Create 规则引用，调用方自管释放。
pub(super) fn encode_cg_image(image: *mut c_void, uti: &str, quality: f64) -> Option<Vec<u8>> {
    if image.is_null() {
        return None;
    }
    // SAFETY: allocator null = 默认分配器，capacity 0 可增长
    let out = MutableData(unsafe { CFDataCreateMutable(std::ptr::null_mut(), 0) });
    if out.0.is_null() {
        return None;
    }
    let uti = CFString::new(uti);
    // SAFETY: ImageIO C API；out 为合法 CFMutableData，uti 为合法 CFString，options 传 null
    let dst = unsafe {
        CGImageDestinationCreateWithData(
            out.0,
            uti.as_concrete_TypeRef() as *const c_void,
            1,
            std::ptr::null_mut(),
        )
    };
    if dst.is_null() {
        return None;
    }
    let props = CFDictionary::<CFString, CFNumber>::from_CFType_pairs(&[(
        CFString::new("kCGImageDestinationLossyCompressionQuality"),
        CFNumber::from(quality),
    )]);
    // SAFETY: dst 非 null；image 由调用方保证为合法 CGImageRef；props 为合法 CFDictionary
    unsafe { CGImageDestinationAddImage(dst, image, props.as_concrete_TypeRef() as *mut c_void) };
    // SAFETY: 同上，Finalize 写出 out
    let ok = unsafe { CGImageDestinationFinalize(dst) };
    // SAFETY: dst 为 Create 规则，release 配平
    unsafe { CFRelease(dst) };
    if !ok {
        return None;
    }
    // SAFETY: out.0 非 null；Length/BytePtr 为 CFData 只读访问，拷贝后不再借用
    let bytes = unsafe {
        let len = CFDataGetLength(out.0) as usize;
        let ptr = CFDataGetBytePtr(out.0);
        if ptr.is_null() || len == 0 {
            None
        } else {
            Some(std::slice::from_raw_parts(ptr, len).to_vec())
        }
    };
    bytes
}

/// `CGImageAlphaInfo`：预乘 alpha 在末字节（kCGImageAlphaPremultipliedLast）。
/// 与 `BYTE_ORDER_32_LITTLE` 组合后内存序为 **BGRA**（alpha 在每像素第 4 字节）。
const ALPHA_PREMULTIPLIED_LAST: u32 = 1;
/// `CGBitmapInfo`：32 位小端字节序
const BYTE_ORDER_32_LITTLE: u32 = 2 << 12;
/// `CGInterpolationQuality` 高质量
const INTERPOLATION_HIGH: i32 = 3;
/// 不透明像素占比下限：低于此视为「画布上只有一小块内容」的无效帧
const MIN_OPAQUE_FRACTION: f32 = 0.5;
/// 非白像素占比下限：低于此视为空白帧（被收起 / 最小化的窗口可能交出纯白画布）。
/// 阈值取极低值——真实内容哪怕只是一个浅色页面，文字 / 边框也远超 0.5%
const MIN_INK_FRACTION: f32 = 0.005;
const WHITE_CHANNEL_MIN: u8 = 235;

/// cover-top 裁剪布局：把 `w×h` 源图按 `max_w:max_h` 目标宽高比从**顶部居中**裁剪，
/// 再等比缩进目标框（不放大）。返回 `(源裁剪左缘 cx, 缩放系数, 输出宽, 输出高)`。
///
/// 与前端瓦片 `object-fit: cover; object-position: top center` 完全一致：窗口顶部
/// （标题栏 / 工具栏）信息优先，高窗裁底、宽窗裁两侧；先裁后缩，竖窗 / 超宽窗也
/// 不会因为先整体 contain 再被 CSS 放大而发糊。
fn cover_top_layout(
    w: usize,
    h: usize,
    max_w: usize,
    max_h: usize,
) -> Option<(f64, f64, usize, usize)> {
    if w == 0 || h == 0 || max_w == 0 || max_h == 0 {
        return None;
    }
    let target_aspect = max_w as f64 / max_h as f64;
    let src_aspect = w as f64 / h as f64;
    // 源裁剪区宽高（源像素）：宽图裁两侧、窄图从顶部裁掉底部
    let (cw, ch) = if src_aspect > target_aspect {
        ((h as f64 * target_aspect).round().max(1.0), h as f64)
    } else {
        (w as f64, (w as f64 / target_aspect).round().max(1.0))
    };
    let cx = ((w as f64 - cw) / 2.0).round().max(0.0);
    let scale = (max_w as f64 / cw).min(max_h as f64 / ch).min(1.0);
    let out_w = ((cw * scale).round() as usize).max(1);
    let out_h = ((ch * scale).round() as usize).max(1);
    Some((cx, scale, out_w, out_h))
}

/// CGImage 按 `max_w×max_h` 宽高比从顶部居中裁剪、缩进（不放大）后编码 JPEG。
/// 缩略图消费方拿到的是窗口表面的全尺寸帧，两类无效帧返回 None（调用方回退缓存）：
/// 窗口被系统缩放显示（台前调度条带快照）时画布上只有一小块不透明内容（不透明占比
/// < `MIN_OPAQUE_FRACTION`）；窗口已无可采表面时交出纯白 / 全透明画布（非白占比
/// < `MIN_INK_FRACTION`）。透明像素以白底合成（JPEG 无 alpha）。
/// 按借用期持有系统返回的对象，先验证其实际类型再调用 CoreGraphics。
pub fn scaled_jpeg_cover_top(
    image: &CFType,
    max_w: usize,
    max_h: usize,
    quality: f64,
) -> Option<Vec<u8>> {
    // SAFETY: CGImageGetTypeID 不访问传入对象。类型匹配后，借用贯穿同步绘制。
    if image.type_of() != unsafe { CGImageGetTypeID() } {
        return None;
    }
    let image = image.as_CFTypeRef() as *mut c_void;
    let (w, h) = unsafe { (CGImageGetWidth(image), CGImageGetHeight(image)) };
    let (crop_x, scale, out_w, out_h) = cover_top_layout(w, h, max_w, max_h)?;
    // 整幅源图按 scale 绘制，左上角对齐到裁剪区左上角；context 自然裁掉多余部分
    let draw_rect = objc2_foundation::NSRect {
        origin: objc2_foundation::NSPoint {
            x: -(crop_x * scale),
            y: out_h as f64 - h as f64 * scale,
        },
        size: objc2_foundation::NSSize {
            width: w as f64 * scale,
            height: h as f64 * scale,
        },
    };
    let bounds = objc2_foundation::NSRect {
        origin: objc2_foundation::NSPoint { x: 0.0, y: 0.0 },
        size: objc2_foundation::NSSize {
            width: out_w as f64,
            height: out_h as f64,
        },
    };
    // SAFETY: CoreGraphics C API；space 由 Create 规则获得并立即释放；ctx 为 Create 规则
    let space = unsafe { CGColorSpaceCreateDeviceRGB() };
    if space.is_null() {
        return None;
    }
    let ctx = unsafe {
        CGBitmapContextCreate(
            std::ptr::null_mut(),
            out_w,
            out_h,
            8,
            out_w * 4,
            space,
            ALPHA_PREMULTIPLIED_LAST | BYTE_ORDER_32_LITTLE,
        )
    };
    unsafe { CGColorSpaceRelease(space) };
    if ctx.is_null() {
        return None;
    }
    unsafe {
        CGContextSetInterpolationQuality(ctx, INTERPOLATION_HIGH);
        CGContextDrawImage(ctx, draw_rect, image);
    }
    // 读回缩放后位图（out_w×out_h，BGRA）统计不透明 / 非白像素，遍历成本可忽略
    // SAFETY: ctx 为合法位图上下文，GetData 返回其内部缓冲（out_w*out_h*4 字节，紧凑）
    let (opaque, ink) = unsafe {
        let data = CGBitmapContextGetData(ctx);
        if data.is_null() {
            (0, 0)
        } else {
            std::slice::from_raw_parts(data, out_w * out_h * 4)
                .as_chunks::<4>()
                .0
                .iter()
                .fold((0, 0), |(opaque, ink), px| {
                    let is_opaque = px[3] > 8;
                    let is_ink = px[0] < WHITE_CHANNEL_MIN
                        || px[1] < WHITE_CHANNEL_MIN
                        || px[2] < WHITE_CHANNEL_MIN;
                    (
                        opaque + is_opaque as usize,
                        ink + (is_opaque && is_ink) as usize,
                    )
                })
        }
    };
    let total = (out_w * out_h) as f32;
    if (opaque as f32 / total) < MIN_OPAQUE_FRACTION || (ink as f32 / total) < MIN_INK_FRACTION {
        // SAFETY: ctx 为 Create 规则
        unsafe { CGContextRelease(ctx) };
        return None;
    }
    // JPEG 无 alpha：透明角落合成白底——先铺白底再把图像画回去（不透明白色 source-over
    // 会整幅覆盖，直接在已画好的图上填白等于涂掉内容）。占比判定须在铺白之前
    // SAFETY: 同上
    let scaled = unsafe {
        CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, 1.0);
        CGContextFillRect(ctx, bounds);
        CGContextDrawImage(ctx, draw_rect, image);
        CGBitmapContextCreateImage(ctx)
    };
    unsafe { CGContextRelease(ctx) };
    if scaled.is_null() {
        return None;
    }
    let out = encode_cg_image(scaled, "public.jpeg", quality);
    // SAFETY: scaled 为 Create 规则
    unsafe { CFRelease(scaled) };
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_image_objects_and_null_buffers_are_rejected() {
        assert!(
            scaled_jpeg_cover_top(&CFString::new("not an image").as_CFType(), 640, 400, 0.9)
                .is_none()
        );
        assert!(encode_cg_image(std::ptr::null_mut(), "public.jpeg", 0.9).is_none());
    }

    #[test]
    fn cover_top_crop_matches_tile_aspect() {
        // 4:3 源：宽度不变，顶部裁剪到 16:10
        let (cx, scale, out_w, out_h) = cover_top_layout(1600, 1200, 640, 400).unwrap();
        assert_eq!((cx, out_w, out_h), (0.0, 640, 400));
        assert!((out_w as f64 / scale - 1600.0).abs() < 0.01);
        assert!((out_h as f64 / scale - 1000.0).abs() < 0.01);
        // 超宽源：高度不变，左右居中裁剪到 16:10
        let (cx, scale, out_w, out_h) = cover_top_layout(2400, 1000, 640, 400).unwrap();
        assert_eq!((cx, out_w, out_h), (400.0, 640, 400));
        assert!((out_w as f64 / scale - 1600.0).abs() < 0.01);
        assert!((out_h as f64 / scale - 1000.0).abs() < 0.01);
        // 竖窗：宽度不变，从顶部裁掉底部，仍输出 640×400
        let (cx, scale, out_w, out_h) = cover_top_layout(800, 1600, 640, 400).unwrap();
        assert_eq!((cx, out_w, out_h), (0.0, 640, 400));
        assert!((out_w as f64 / scale - 800.0).abs() < 0.01);
        assert!((out_h as f64 / scale - 500.0).abs() < 0.01);
        // 小图不放大
        let (cx, scale, out_w, out_h) = cover_top_layout(400, 250, 640, 400).unwrap();
        assert_eq!((cx, scale, out_w, out_h), (0.0, 1.0, 400, 250));
    }
}
