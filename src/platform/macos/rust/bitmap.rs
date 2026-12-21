//! ImageIO 在解码阶段限长边并应用 EXIF 方向。返回值遵循 CoreGraphics 的 Create 所有权。
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_foundation::url::CFURL;
use core_graphics::{color_space::CGColorSpace, context::CGContext, image::CGImage};
use foreign_types::ForeignType;
use std::{
    ffi::c_void,
    io::{BufWriter, Write},
    path::Path,
    ptr,
};

#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    static kCGImageSourceCreateThumbnailFromImageAlways: *const c_void;
    static kCGImageSourceCreateThumbnailWithTransform: *const c_void;
    static kCGImageSourceThumbnailMaxPixelSize: *const c_void;
    static kCGImageSourceShouldCacheImmediately: *const c_void;
    fn CGImageSourceCreateWithURL(url: *const c_void, options: *const c_void) -> *const c_void;
    fn CGImageSourceCreateThumbnailAtIndex(
        src: *const c_void,
        index: usize,
        options: *const c_void,
    ) -> *mut core_graphics::sys::CGImage;
}

pub fn thumbnail(path: &Path, edge: u32) -> Option<CGImage> {
    objc2::rc::autoreleasepool(|_| read_thumbnail(path, edge))
}
fn read_thumbnail(path: &Path, edge: u32) -> Option<CGImage> {
    if edge == 0 {
        return None;
    }
    let url = CFURL::from_path(path, false)?;
    // SAFETY: URL 和字典在调用返回前保持存活。源与位图按 Create 规则各接管一次。
    unsafe {
        let raw = CGImageSourceCreateWithURL(url.as_CFTypeRef(), ptr::null());
        if raw.is_null() {
            return None;
        }
        let source = CFType::wrap_under_create_rule(raw);
        let key = |name: *const c_void| CFString::wrap_under_get_rule(name.cast());
        let yes = CFBoolean::true_value().as_CFType();
        let options = CFDictionary::<CFString, CFType>::from_CFType_pairs(&[
            (
                key(kCGImageSourceCreateThumbnailFromImageAlways),
                yes.clone(),
            ),
            (key(kCGImageSourceCreateThumbnailWithTransform), yes.clone()),
            (key(kCGImageSourceShouldCacheImmediately), yes),
            (
                key(kCGImageSourceThumbnailMaxPixelSize),
                CFNumber::from(i64::from(edge)).as_CFType(),
            ),
        ]);
        let image =
            CGImageSourceCreateThumbnailAtIndex(source.as_CFTypeRef(), 0, options.as_CFTypeRef());
        if image.is_null() {
            None
        } else {
            Some(CGImage::from_ptr(image))
        }
    }
}

pub fn rgba(width: usize, height: usize) -> Option<CGContext> {
    // SAFETY: 空指针让 CoreGraphics 自行分配和管理缓冲。
    unsafe { rgba_context(width, height, ptr::null_mut()) }
}

/// 在原始像素网格上绘制一次。返回 PNG 用的直通 RGBA，避免额外拷贝整帧。
pub fn rgba_pixels(image: &CGImage) -> Option<Vec<u8>> {
    use core_graphics::geometry::{CGPoint, CGRect, CGSize};
    let (w, h) = (image.width(), image.height());
    let len = w.checked_mul(h)?.checked_mul(4)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).ok()?;
    pixels.resize(len, 0);
    // SAFETY: 在 ctx 析构前，独占已初始化的 w*h*4 缓冲，不扩容或移动。
    let ctx = unsafe { rgba_context(w, h, pixels.as_mut_ptr().cast())? };
    ctx.draw_image(
        CGRect::new(&CGPoint::new(0., 0.), &CGSize::new(w as f64, h as f64)),
        image,
    );
    drop(ctx);
    straight_alpha(&mut pixels);
    Some(pixels)
}

// data 为空或指向调用方在 context 存活期间独占的 width*height*4 字节。
unsafe fn rgba_context(width: usize, height: usize, data: *mut c_void) -> Option<CGContext> {
    let stride = width.checked_mul(4)?;
    let bytes = stride.checked_mul(height)?;
    if bytes == 0 || bytes > isize::MAX as usize {
        return None;
    }
    let rgb = CGColorSpace::create_device_rgb();
    // SAFETY: 行长与像素总量已检查，缓冲由调用者保证。1 为预乘 RGBA。
    unsafe {
        let ptr = super::image::CGBitmapContextCreate(
            data,
            width,
            height,
            8,
            stride,
            rgb.as_ptr().cast(),
            1,
        );
        if ptr.is_null() {
            None
        } else {
            Some(CGContext::from_ptr(ptr.cast()))
        }
    }
}

pub fn jpeg(image: &CGImage, quality: f64) -> Option<Vec<u8>> {
    super::image::encode_cg_image(image.as_ptr().cast(), "public.jpeg", quality)
}

/// 逐带输出，显式收尾像素流和文件尾，避免丢失写盘失败。
pub fn write_png(
    file: impl Write,
    width: u32,
    height: u32,
    dpi: Option<u32>,
    draw: impl FnOnce(&mut dyn Write) -> Result<(), String>,
) -> Result<(), String> {
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    if let Some(dpi) = dpi {
        let ppm = (f64::from(dpi) / 0.0254).round() as u32;
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: ppm,
            yppu: ppm,
            unit: png::Unit::Meter,
        }));
    }
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.set_filter(png::Filter::Sub);
    let mut png = encoder.write_header().map_err(|e| e.to_string())?;
    let mut writer = png
        .stream_writer_with_size(65536)
        .map_err(|e| e.to_string())?;
    draw(&mut writer)?;
    writer.finish().map_err(|e| e.to_string())?;
    png.finish().map_err(|e| e.to_string())
}

// CoreGraphics 保存预乘 RGBA，PNG 需要直通色。每行写入后会清空，不需要额外副本。
pub fn straight_alpha(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let a = u16::from(pixel[3]);
        if a == 0 || a == 255 {
            continue;
        }
        for c in &mut pixel[..3] {
            *c = ((u16::from(*c) * 255 + a / 2) / a).min(255) as u8;
        }
    }
}
