use core_graphics::{
    access::ScreenCaptureAccess,
    geometry::{CGPoint, CGRect, CGSize},
    image::CGImage,
    window::{create_image, kCGWindowImageBestResolution, kCGWindowListOptionOnScreenBelowWindow},
};

/// 调用方给出全局左上角点坐标和排除边界。没有权限时此处不触发系统提示。
pub(crate) fn below_window(x: f64, y: f64, w: f64, h: f64, window: u32) -> Option<CGImage> {
    if window == 0
        || ![x, y, w, h].into_iter().all(f64::is_finite)
        || !(1.0..=32768.0).contains(&w)
        || !(1.0..=32768.0).contains(&h)
        || w * h > 32_000_000.0
        || !ScreenCaptureAccess.preflight()
    {
        return None;
    }
    let region = CGRect::new(&CGPoint::new(x, y), &CGSize::new(w, h));
    create_image(
        region,
        kCGWindowListOptionOnScreenBelowWindow,
        window,
        kCGWindowImageBestResolution,
    )
}
