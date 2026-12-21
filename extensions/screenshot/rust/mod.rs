//! 锁定固定带后，过长的截图只在内存维护当前视口。临时像素文件无目录项，随会话释放。
mod frames;

use crate::platform::{bitmap, screen};
use crate::runtime::{blocking, lock_or_recover, ServiceResult};
use frames::FrameStack;
use std::sync::{Arc, Mutex};
use std::{fs::File, io::Write, os::unix::fs::FileExt};
use tempfile::NamedTempFile;

#[derive(Default)]
struct Scroll {
    frames: FrameStack,
    dpi: u32,
    rows: Option<File>,
    output: Option<NamedTempFile>,
    preview: Preview,
}

#[derive(uniffi::Record)]
pub struct CaptureProgress {
    pub width: u32,
    pub height: u32,
    pub stopped: bool,
    pub preview: Option<Vec<u8>>,
}

impl Scroll {
    fn push(
        &mut self,
        w: usize,
        h: usize,
        pixels: Vec<u8>,
        point_width: f64,
        preview: bool,
    ) -> Result<CaptureProgress, String> {
        if self.output.is_some() {
            return Err("滚动截图已完成".into());
        }
        if w < 2 || h < 2 || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(pixels.len()) {
            return Err("无效的截屏尺寸".into());
        }
        let f = &mut self.frames;
        if f.pw == 0 {
            f.pw = w;
            f.ph_per_frame = h;
            self.dpi = 72 * (w as f64 / point_width).round().clamp(1., 3.) as u32;
        }
        if f.pw != w || f.ph_per_frame != h {
            return Err("显示器分辨率已变化".into());
        }
        // 在追加前约束乘法和下一个视口的分配。到达上限仍可导出已完成的部分。
        let allowed = (f.total_rows + h)
            .checked_mul(w)
            .is_some_and(|n| n <= 100_000_000);
        if allowed {
            if let Some(file) = &self.rows {
                let mut status = Ok(());
                frames::append_with(f, pixels, |_, offset, tail| {
                    status = file.write_all_at(tail, offset as u64);
                    self.preview.changed(offset / (w * 4));
                });
                status.map_err(|e| e.to_string())?;
            } else {
                let (_, changed) = frames::append_frame(f, pixels);
                if changed {
                    self.preview.changed(0);
                }
                // 首帧还可能参与固定带校准。锁定后匹配只看上一帧，之后只覆盖新增行和页脚。
                if f.bottom_locked && f.buf.len() >= 4 * 1024 * 1024 {
                    let file = tempfile::tempfile().map_err(|e| e.to_string())?;
                    file.write_all_at(&f.buf, 0).map_err(|e| e.to_string())?;
                    f.buf = Vec::new();
                    self.rows = Some(file);
                }
            }
        }
        let reduced = if preview && self.preview.dirty {
            Some(self.preview.png(f, self.rows.as_ref())?)
        } else {
            None
        };
        Ok(CaptureProgress {
            width: w as u32,
            height: f.total_rows as u32,
            stopped: !allowed || f.static_streak >= 20,
            preview: reduced,
        })
    }
    fn complete(&mut self) -> Result<String, String> {
        if let Some(out) = &self.output {
            return Ok(out.path().to_string_lossy().into_owned());
        }
        let frames = &mut self.frames;
        if frames.total_rows == 0 {
            return Err("没有可拼接的图像".into());
        }
        frames::finalize_session(frames);

        let mut output = tempfile::Builder::new()
            .prefix("vn-native-")
            .suffix(".png")
            .tempfile()
            .map_err(|e| e.to_string())?;
        encode_rows(
            self.rows.as_ref(),
            output.as_file_mut(),
            frames,
            Some(self.dpi),
        )?;
        self.rows = None;
        self.preview = Preview::default();
        let path = output.path().to_string_lossy().into_owned();
        self.output = Some(output);
        self.frames = FrameStack::default();
        Ok(path)
    }
}

fn encode_rows(
    input: Option<&File>,
    output: impl Write,
    f: &FrameStack,
    dpi: Option<u32>,
) -> Result<(), String> {
    bitmap::write_png(output, f.pw as u32, f.total_rows as u32, dpi, |writer| {
        let Some(input) = input else {
            return writer.write_all(&f.buf).map_err(|e| e.to_string());
        };
        let stride = f.row_bytes();
        let batch = (512 * 1024 / stride).max(1).min(f.total_rows);
        let mut buffer = vec![0u8; batch * stride];
        for y in (0..f.total_rows).step_by(batch) {
            let bytes = &mut buffer[..(f.total_rows - y).min(batch) * stride];
            input
                .read_exact_at(bytes, (y * stride) as u64)
                .map_err(|e| e.to_string())?;
            writer.write_all(bytes).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

/// 只采样有变动的尾部。步长变化时再按新的网格读取全图。
#[derive(Default)]
struct Preview {
    pixels: Vec<u8>,
    dirty: bool,
    valid_rows: usize,
    step: usize,
}
impl Preview {
    fn changed(&mut self, start: usize) {
        self.dirty = true;
        self.valid_rows = self.valid_rows.min(start);
    }
    fn png(&mut self, f: &FrameStack, rows: Option<&File>) -> Result<Vec<u8>, String> {
        self.dirty = false;
        // 浮窗宽 360 pt，给 Retina 留满物理像素。整块下采样后再由合成器做最后一次等比缩放。
        let factor = (f.pw / 720).max(f.total_rows / 2000).max(1);
        let mut output = Vec::new();
        if factor == 1 {
            encode_rows(rows, &mut output, f, None)?;
            return Ok(output);
        }
        let w = f.pw.div_ceil(factor);
        let h = f.total_rows.div_ceil(factor);
        if self.step != factor {
            self.valid_rows = 0;
            self.step = factor;
        }
        // 回滚或追加都可能修改最后一个不完整的采样块。
        let first = self.valid_rows / factor;
        self.pixels.truncate(first * w * 4);
        self.pixels.reserve((h - first) * w * 4);
        let stride = f.row_bytes();
        let mut block = Vec::new();
        let mut sums = vec![[0_u32; 4]; w];
        for y in (first * factor..f.total_rows).step_by(factor) {
            let lines = factor.min(f.total_rows - y);
            let bytes = if let Some(file) = rows {
                block.resize(lines * stride, 0);
                file.read_exact_at(&mut block, (y * stride) as u64)
                    .map_err(|e| e.to_string())?;
                block.as_slice()
            } else {
                &f.buf[y * stride..(y + lines) * stride]
            };
            sums.fill([0; 4]);
            for row in bytes.chunks_exact(stride) {
                for (sum, pixels) in sums.iter_mut().zip(row.as_chunks::<4>().0.chunks(factor)) {
                    for pixel in pixels {
                        for (total, channel) in sum.iter_mut().zip(pixel) {
                            *total += u32::from(*channel);
                        }
                    }
                }
            }
            for (x, sum) in sums.iter().enumerate() {
                let count = (lines * factor.min(f.pw - x * factor)) as u32;
                self.pixels
                    .extend(sum.map(|v| ((v + count / 2) / count) as u8));
            }
        }
        self.valid_rows = f.total_rows;
        bitmap::write_png(&mut output, w as u32, h as u32, None, |writer| {
            writer.write_all(&self.pixels).map_err(|e| e.to_string())
        })?;
        Ok(output)
    }
}

#[derive(uniffi::Object)]
pub struct ScrollCapture {
    inner: Arc<Mutex<Scroll>>,
}

#[uniffi::export]
impl ScrollCapture {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Arc::default(),
        })
    }

    pub async fn sample(
        &self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        below: u32,
        preview: bool,
    ) -> ServiceResult<CaptureProgress> {
        let session = self.inner.clone();
        blocking(move || {
            #[cfg(feature = "fixtures")]
            if below == 0 && width == 480.0 && height == 320.0 && (0.0..=7680.0).contains(&y) {
                let bytes = sample_frame((y * 2.) as usize);
                return lock_or_recover(&session).push(960, 640, bytes, width, preview);
            }
            if below == 0 || cfg!(feature = "fixtures") {
                return Err("无效的目标窗口".into());
            }
            let frame =
                screen::below_window(x, y, width, height, below).ok_or("无法获取选区画面")?;
            let (w, h) = (frame.width(), frame.height());
            if w.saturating_mul(h) > 100_000_000 {
                return Err("选区过大".into());
            }
            let pixels = bitmap::rgba_pixels(&frame).ok_or("解码截屏失败")?;
            drop(frame);
            lock_or_recover(&session).push(w, h, pixels, width, preview)
        })
        .await
    }
    pub async fn finish(&self) -> ServiceResult<String> {
        let session = self.inner.clone();
        blocking(move || lock_or_recover(&session).complete()).await
    }
}

#[cfg(any(feature = "fixtures", test))]
fn sample_frame(offset: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(960 * 640 * 4);
    for row in 0..640usize {
        let n = if (32..608).contains(&row) {
            row + offset
        } else {
            row
        };
        for col in 0..960usize {
            let v = n * 127 + (col / 31) * 79;
            bytes.extend_from_slice(&[(v >> 3) as u8, v as u8, (v >> 8) as u8, 255]);
        }
    }

    bytes
}

#[cfg(test)]
mod tests {
    #[test]
    fn retina_preview_and_saved_png_keep_each_source_pixel() {
        let (w, h) = (256, 160);
        let mut canvas = bitmap::rgba(w, h).unwrap();
        for (i, px) in canvas.data().as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *px = [
                if i % 2 == 0 { 0 } else { 255 },
                (i / w) as u8,
                i as u8,
                255,
            ];
        }
        let image = canvas.create_image().unwrap();
        let pixels = bitmap::rgba_pixels(&image).unwrap();
        let mut scroll = Scroll::default();
        let state = scroll.push(w, h, pixels, 128., true).unwrap();
        let preview = state.preview.unwrap();
        let saved = std::fs::read(scroll.complete().unwrap()).unwrap();
        for png in [&preview, &saved] {
            let mut decoder = png::Decoder::new(std::io::Cursor::new(png))
                .read_info()
                .unwrap();
            assert_eq!(decoder.info().size(), (w as u32, h as u32));
            let mut bytes = vec![0; w * h * 4];
            decoder.next_frame(&mut bytes).unwrap();
            assert!(bytes == canvas.data(), "单像素细线、方向或颜色改变");
        }
    }
    #[test]
    fn preview_keeps_thin_lines_and_the_last_partial_block() {
        let row = [[0_u8, 0, 0, 255], [255, 255, 255, 255]].repeat(720);
        let mut pixels = row.repeat(3);
        for line in 0..3 {
            pixels.insert(line * 1441 + 1440, [60, 90, 120, 255]);
        }
        let mut scroll = Scroll::default();
        scroll
            .push(1441, 3, pixels.as_flattened().to_vec(), 1441., true)
            .unwrap();
        let reduced = &scroll.preview.pixels;
        assert_eq!(reduced.len(), 721 * 2 * 4);
        for line in reduced.as_chunks::<{ 721 * 4 }>().0 {
            assert!(line[..720 * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p == &[128, 128, 128, 255]));
            assert_eq!(&line[720 * 4..], &[60, 90, 120, 255]);
        }
    }
    #[test]
    fn disk_tail_matches_every_pixel_after_backtracking() {
        use std::io::BufReader;
        let mut scroll = Scroll::default();
        let mut displayed = None;
        for i in (0..=23).chain((7..23).rev()) {
            let state = scroll
                .push(960, 640, sample_frame(i * 160), 480., true)
                .unwrap();
            let mut full = Preview::default();
            let expected = full.png(&scroll.frames, scroll.rows.as_ref()).unwrap();
            displayed = state.preview.or(displayed);
            assert!(
                displayed.as_ref() == Some(&expected),
                "第 {i} 步显示的缩略图与全图采样不一致"
            );
            if i >= 3 {
                assert_eq!(state.height, 640 + i as u32 * 160);
            }
        }
        assert!(scroll.rows.is_some() && scroll.frames.buf.capacity() == 0);
        let path = scroll.complete().unwrap();
        assert!(scroll.rows.is_none());
        let mut decoder = png::Decoder::new(BufReader::new(File::open(path).unwrap()))
            .read_info()
            .unwrap();
        let (width, height) = decoder.info().size();
        assert_eq!((width, height), (960, 1760));
        let density = decoder.info().pixel_dims.unwrap();
        assert_eq!(
            (density.xppu, density.yppu, density.unit),
            (5669, 5669, png::Unit::Meter)
        );
        for row in 0..height as usize {
            let n = if row >= height as usize - 32 {
                row - 1120
            } else {
                row
            };
            let line = decoder.next_row().unwrap().unwrap();
            for (col, &pixel) in line.data().as_chunks::<4>().0.iter().enumerate() {
                let v = n * 127 + (col / 31) * 79;
                assert_eq!(
                    pixel,
                    [(v >> 3) as u8, v as u8, (v >> 8) as u8, 255],
                    "({col},{row})"
                );
            }
        }
    }

    use super::*;
    #[test]
    fn preview_and_image_are_bounded_by_owner() {
        let mut scroll = Scroll::default();
        assert!(scroll.complete().is_err());
        assert!(scroll
            .push(usize::MAX, usize::MAX, vec![], 1., true)
            .is_err());
        let pixels = [32, 65, 255, 255].repeat(321 * 100);
        let first = scroll.push(321, 100, pixels.clone(), 321., true).unwrap();
        assert!(first.preview.unwrap().starts_with(b"\x89PNG"));
        for i in 1..=20 {
            let next = scroll.push(321, 100, pixels.clone(), 321., true).unwrap();
            assert!(next.preview.is_none());
            assert_eq!(next.stopped, i >= 20);
        }
        assert!(scroll.push(100, 321, pixels.clone(), 100., false).is_err());
        let path = scroll.complete().unwrap();
        assert_eq!(scroll.complete().unwrap(), path);
        assert!(std::fs::read(&path).unwrap().starts_with(b"\x89PNG"));
        assert!(scroll.push(321, 100, pixels, 321., true).is_err());
        drop(scroll);
        assert!(!std::path::Path::new(&path).exists());
    }
}
