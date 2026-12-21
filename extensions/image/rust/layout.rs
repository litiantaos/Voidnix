//! 拼接几何。坐标以左上角为原点，负间距允许超出起点，绘制时裁剪。
use serde::Deserialize;
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Vertical,
    Horizontal,
}

/// 尺寸统一策略。
/// Width(n) = 统一缩放到宽度 n（纵向模式，等比缩放高度）；
/// Height(n) = 统一缩放到高度 n（横向模式，等比缩放宽度）。
#[derive(Deserialize, Clone)]
#[serde(tag = "mode", content = "value", rename_all = "lowercase")]
pub enum Resize {
    Width(u32),
    Height(u32),
}

pub fn resize(width: u32, height: u32, resize: &Resize) -> Result<(u32, u32), String> {
    let shape = match *resize {
        Resize::Width(n) if width > 0 => (
            u64::from(n),
            u64::from(n) * u64::from(height) / u64::from(width),
        ),
        Resize::Height(n) if height > 0 => (
            u64::from(n) * u64::from(width) / u64::from(height),
            u64::from(n),
        ),
        _ => return Err("图片尺寸无效".into()),
    };
    let dimension = |v| {
        u32::try_from(v)
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| "缩放后尺寸无效".to_string())
    };
    Ok((dimension(shape.0)?, dimension(shape.1)?))
}

#[derive(Debug)]
pub struct Layout {
    pub canvas_w: u32,
    pub canvas_h: u32,
    pub positions: Vec<(i64, i64)>,
}

pub fn compute_layout(
    images: &[(u32, u32)],
    direction: &Direction,
    gap: i64,
) -> Result<Layout, String> {
    let vertical = matches!(direction, Direction::Vertical);
    let axes = |(w, h)| if vertical { (w, h) } else { (h, w) };
    let cross = images.iter().map(|&s| axes(s).0).max().unwrap_or_default();
    let mut positions = Vec::with_capacity(images.len());
    let mut end = 0_i64;
    let mut length = 0_i64;
    for &size in images {
        let (span, along) = axes(size);
        let start = if positions.is_empty() {
            0
        } else {
            end.checked_add(gap).ok_or("间距溢出")?
        };
        let offset = i64::from((cross - span) / 2);
        positions.push(if vertical {
            (offset, start)
        } else {
            (start, offset)
        });
        end = start.checked_add(i64::from(along)).ok_or("画布尺寸溢出")?;
        length = length.max(end);
    }
    if cross == 0 || length <= 0 {
        return Err("画布尺寸无效".into());
    }
    let (canvas_w, canvas_h) = axes((cross, u32::try_from(length).map_err(|_| "画布尺寸过大")?));
    Ok(Layout {
        canvas_w,
        canvas_h,
        positions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_dimensions_and_overflow_are_rejected() {
        assert!(resize(0, 1, &Resize::Width(500)).is_err());
        assert!(resize(1, u32::MAX, &Resize::Width(2000)).is_err());
        assert_eq!(
            resize(300, 500, &Resize::Height(1000)).unwrap(),
            (600, 1000)
        );
        assert_eq!(resize(300, 500, &Resize::Width(500)).unwrap(), (500, 833));
        assert!(compute_layout(&[(2, 15), (1, 1)], &Direction::Vertical, i64::MAX).is_err());
        assert!(compute_layout(&[(u32::MAX, 12), (1, 3)], &Direction::Horizontal, 0).is_err());
    }

    #[test]
    fn vertical_no_gap() {
        let l = compute_layout(&[(100, 50), (100, 30)], &Direction::Vertical, 0).unwrap();
        assert_eq!(l.canvas_w, 100);
        assert_eq!(l.canvas_h, 80);
        assert_eq!(l.positions, vec![(0, 0), (0, 50)]);
    }

    #[test]
    fn vertical_with_gap() {
        let l = compute_layout(&[(100, 50), (100, 30)], &Direction::Vertical, 10).unwrap();
        assert_eq!(l.canvas_w, 100);
        assert_eq!(l.canvas_h, 90);
        assert_eq!(l.positions, vec![(0, 0), (0, 60)]);
    }

    #[test]
    fn vertical_with_overlap() {
        let l = compute_layout(&[(100, 50), (100, 30)], &Direction::Vertical, -10).unwrap();
        assert_eq!(l.canvas_w, 100);
        assert_eq!(l.canvas_h, 70);
        assert_eq!(l.positions, vec![(0, 0), (0, 40)]);
    }

    #[test]
    fn excessive_overlap_not_rejected() {
        // 重叠超过图高度不报错，超出部分自然裁剪
        let l = compute_layout(&[(100, 10), (100, 10)], &Direction::Vertical, -20).unwrap();
        assert_eq!(l.canvas_h, 10);
        assert_eq!(l.positions[1].1, -10);
    }

    #[test]
    fn horizontal_no_gap() {
        let l = compute_layout(&[(50, 100), (30, 100)], &Direction::Horizontal, 0).unwrap();
        assert_eq!(l.canvas_w, 80);
        assert_eq!(l.canvas_h, 100);
        assert_eq!(l.positions, vec![(0, 0), (50, 0)]);
    }

    #[test]
    fn center_align_mixed_widths() {
        let l = compute_layout(&[(100, 50), (60, 30)], &Direction::Vertical, 0).unwrap();
        assert_eq!(l.positions[0].0, 0);
        assert_eq!(l.positions[1].0, 20);
    }

    #[test]
    fn three_images_vertical() {
        let l =
            compute_layout(&[(100, 50), (100, 50), (100, 50)], &Direction::Vertical, 0).unwrap();
        assert_eq!(l.canvas_w, 100);
        assert_eq!(l.canvas_h, 150);
        assert_eq!(l.positions[2], (0, 100));
    }
}
