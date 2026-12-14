use crate::Pixel;

/// The size of a canvas's thumbnail and the canvas pixel behind each of its
/// pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThumbnailGrid {
    pub width: u32,
    pub height: u32,
    source: (u32, u32),
}

impl ThumbnailGrid {
    /// A thumbnail of a `width` x `height` canvas at most `max_side` wide and
    /// tall.
    pub fn new(width: u32, height: u32, max_side: u32) -> Self {
        if width == 0 || height == 0 {
            return Self {
                width: 0,
                height: 0,
                source: (width, height),
            };
        }
        let max_side = max_side.max(1);
        let (thumb_w, thumb_h) = if width >= height {
            let thumb_w = width.min(max_side).max(1);
            let thumb_h = ((u64::from(height) * u64::from(thumb_w)).div_ceil(u64::from(width))
                as u32)
                .clamp(1, max_side);
            (thumb_w, thumb_h)
        } else {
            let thumb_h = height.min(max_side).max(1);
            let thumb_w = ((u64::from(width) * u64::from(thumb_h)).div_ceil(u64::from(height))
                as u32)
                .clamp(1, max_side);
            (thumb_w, thumb_h)
        };
        Self {
            width: thumb_w,
            height: thumb_h,
            source: (width, height),
        }
    }

    /// The canvas pixel sampled by each thumbnail pixel, row by row.
    pub fn positions(self) -> impl Iterator<Item = (u32, u32)> {
        let center = |index: u32, count: u32, length: u32| {
            if length == 0 || count == 0 {
                return 0;
            }
            ((u64::from(index) * 2 + 1) * u64::from(length) / (2 * u64::from(count)))
                .min(u64::from(length - 1)) as u32
        };
        (0..self.height).flat_map(move |ty| {
            let y = center(ty, self.height, self.source.1);
            (0..self.width).map(move |tx| (center(tx, self.width, self.source.0), y))
        })
    }
}

pub(crate) fn sample_thumbnail(
    pixels: &[Pixel],
    width: u32,
    height: u32,
    max_side: u32,
) -> (u32, u32, Vec<Pixel>) {
    let grid = ThumbnailGrid::new(width, height, max_side);
    let out = grid
        .positions()
        .map(|(x, y)| pixels[y as usize * width as usize + x as usize])
        .collect();
    (grid.width, grid.height, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_dimensions_produce_empty_grid_without_panicking() {
        for (w, h) in [(0, 0), (10, 0), (0, 10)] {
            let grid = ThumbnailGrid::new(w, h, 32);
            assert_eq!((grid.width, grid.height), (0, 0));
            assert_eq!(grid.positions().count(), 0);
        }
    }
}
