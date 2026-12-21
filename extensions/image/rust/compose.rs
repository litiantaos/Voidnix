//! 以固定内存的水平带输出 PNG。上图覆盖下图，间隙透明。
use super::{
    layout::{compute_layout, resize, Direction, Resize},
    Photo,
};
use crate::platform::{bitmap, path_guard};
use core_graphics::geometry::{CGPoint, CGRect, CGSize};
use std::path::Path;

const STRIP: usize = 2 * 1024 * 1024;

pub fn write(
    images: &[Photo],
    vertical: bool,
    edge: u32,
    gap: i32,
    file: &mut std::fs::File,
) -> Result<(), String> {
    if images.len() < 2 {
        return Err("至少需要两张图片".into());
    }
    let (axis, scale) = if vertical {
        (Direction::Vertical, Resize::Width(edge))
    } else {
        (Direction::Horizontal, Resize::Height(edge))
    };
    let sizes = images
        .iter()
        .map(|image| {
            if !path_guard::validate(Path::new(&image.path)) {
                return Err("图片丢失或路径无效".into());
            }
            resize(image.width, image.height, &scale)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let layout = compute_layout(&sizes, &axis, i64::from(gap))?;
    let (width, height) = (layout.canvas_w, layout.canvas_h);
    let stride = width as usize * 4;
    if stride > STRIP || u64::from(width) * u64::from(height) > 1 << 30 {
        return Err("拼接结果过大，请降低尺寸或间距".into());
    }
    let rows = (STRIP / stride).min(height as usize);
    let mut buffer = bitmap::rgba(width as usize, rows).ok_or("创建位图失败")?;
    bitmap::write_png(file, width, height, None, |writer| {
        // 横拼的每个水平带会再次经过相同源图。按真实行长限制解码缓存，纵拼越过底边即释放。
        let mut cache = vec![None; images.len()];
        let mut used = 0_usize;
        for top in (0..height as usize).step_by(rows) {
            let count = rows.min(height as usize - top);
            let bottom = top as i64 + rows as i64;
            buffer.clear_rect(CGRect::new(
                &CGPoint::new(0., 0.),
                &CGSize::new(f64::from(width), rows as f64),
            ));
            for (i, &(x, y)) in layout.positions.iter().enumerate().rev() {
                let (w, h) = sizes[i];
                if y >= bottom || y + i64::from(h) <= top as i64 {
                    continue;
                }
                let source = &images[i];
                let limit = w.max(h).min(source.width.max(source.height));
                let image = match cache[i].take() {
                    Some((bytes, image)) => {
                        used -= bytes;
                        image
                    }
                    None => bitmap::thumbnail(Path::new(&source.path), limit)
                        .ok_or_else(|| format!("无法读取图片 {}", source.path))?,
                };
                let destination = CGRect::new(
                    &CGPoint::new(x as f64, (bottom - y - i64::from(h)) as f64),
                    &CGSize::new(w.into(), h.into()),
                );
                buffer.draw_image(destination, &image);
                let bytes = image.bytes_per_row().saturating_mul(image.height());
                if y + i64::from(h) > bottom
                    && (vertical && used == 0
                        || bytes <= (6 * 1024 * 1024usize).saturating_sub(used))
                {
                    used += bytes;
                    cache[i] = Some((bytes, image));
                }
            }
            let pixels = &mut buffer.data()[..count * stride];
            bitmap::straight_alpha(pixels);
            writer.write_all(pixels).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs::File,
        io::{BufReader, Seek},
    };

    fn solid(dir: &Path, name: &str, width: u32, height: u32, rgba: [u8; 4]) -> Photo {
        let p = dir.join(name);
        let mut png = png::Encoder::new(File::create(&p).unwrap(), width, height);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        let mut out = png.write_header().unwrap();
        out.write_image_data(&rgba.repeat((width * height) as usize))
            .unwrap();
        out.finish().unwrap();
        Photo {
            path: p.to_string_lossy().into_owned(),
            width,
            height,
        }
    }
    fn read(mut file: File) -> (u32, u32, Vec<u8>) {
        file.rewind().unwrap();
        let mut decoder = png::Decoder::new(BufReader::new(file)).read_info().unwrap();
        let mut bytes = vec![0; decoder.output_buffer_size().unwrap()];
        let meta = decoder.next_frame(&mut bytes).unwrap();
        (meta.width, meta.height, bytes)
    }
    #[test]
    fn strip_seam_padding_overlap_and_horizontal_order() {
        let tmp = tempfile::tempdir().unwrap();
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        let photos = [
            solid(tmp.path(), "红.png", 16, 16, red),
            solid(tmp.path(), "蓝.png", 16, 16, blue),
        ];
        for (vertical, gap) in [(true, 7), (true, -12), (false, 7), (false, -12)] {
            let mut file = tempfile::tempfile().unwrap();
            write(&photos, vertical, 800, gap, &mut file).unwrap();
            let (w, h, data) = read(file);
            let span = (1600 + gap) as u32;
            assert_eq!((w, h), if vertical { (800, span) } else { (span, 800) });
            for (p, pixel) in data.as_chunks::<4>().0.iter().enumerate() {
                let n = if vertical {
                    p / w as usize
                } else {
                    p % w as usize
                };
                let expected = if n < 800 {
                    red
                } else if n < (800 + gap) as usize {
                    [0; 4]
                } else {
                    blue
                };
                assert_eq!(*pixel, expected, "{p} of {w}x{h}");
            }
        }
    }
    #[test]
    fn transparency_and_invalid_sources() {
        let tmp = tempfile::tempdir().unwrap();
        let mut photos = [
            solid(tmp.path(), "玻璃.png", 10, 10, [255, 0, 0, 128]),
            solid(tmp.path(), "蓝.png", 10, 10, [0, 0, 255, 255]),
        ];
        let mut file = tempfile::tempfile().unwrap();
        write(&photos, true, 10, -2, &mut file).unwrap();
        let (_, _, data) = read(file);
        assert_eq!(&data[..4], &[255, 0, 0, 128]);
        assert_eq!(&data[320..324], &[128, 0, 127, 255]);
        photos[1].path.clear();
        assert!(write(&photos, true, 500, 0, &mut tempfile::tempfile().unwrap()).is_err());
    }
}
