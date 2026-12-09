//! Declared source rectangles and rectangle merging for far-reading effects.

use alloc::vec::Vec;

use crate::wit;

/// A rectangle in document coordinates declared by [`EffectPlugin::source_regions`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl SourceRect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn right(self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }

    fn bottom(self) -> i64 {
        i64::from(self.y) + i64::from(self.height)
    }

    fn area(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// Returns `true` when document pixel `(x, y)` lies inside this rectangle.
    pub fn contains(self, x: i32, y: i32) -> bool {
        let (x, y) = (i64::from(x), i64::from(y));
        x >= i64::from(self.x) && x < self.right() && y >= i64::from(self.y) && y < self.bottom()
    }

    /// Returns the smallest rectangle containing both `self` and `other`.
    pub fn union(self, other: Self) -> Self {
        let left = i64::from(self.x).min(i64::from(other.x));
        let top = i64::from(self.y).min(i64::from(other.y));
        let right = self.right().max(other.right());
        let bottom = self.bottom().max(other.bottom());
        Self {
            x: i32::try_from(left).unwrap_or(i32::MIN),
            y: i32::try_from(top).unwrap_or(i32::MIN),
            width: u32::try_from(right - left).unwrap_or(u32::MAX),
            height: u32::try_from(bottom - top).unwrap_or(u32::MAX),
        }
    }

    #[doc(hidden)]
    pub fn from_wit(rect: wit::SourceRect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.w,
            height: rect.h,
        }
    }

    #[doc(hidden)]
    pub fn into_wit(self) -> wit::SourceRect {
        wit::SourceRect {
            x: self.x,
            y: self.y,
            w: self.width,
            h: self.height,
        }
    }
}

fn gap_distance_sq(a: SourceRect, b: SourceRect) -> u128 {
    let dx = 0_i64
        .max(i64::from(b.x) - a.right())
        .max(i64::from(a.x) - b.right());
    let dy = 0_i64
        .max(i64::from(b.y) - a.bottom())
        .max(i64::from(a.y) - b.bottom());
    let dx = i128::from(dx);
    let dy = i128::from(dy);
    (dx * dx + dy * dy) as u128
}

/// Merges rectangles into their bounding unions until at most `max_count`
/// remain. Small lists (up to 64 rectangles) merge the two closest each time;
/// larger ones are sorted in reading order (by `y`, then `x`) and cut into
/// `max_count` runs of neighbors, each replaced by its union. Either way the
/// cost stays within a plugin call's time limit.
pub fn merge_rects(rects: &mut Vec<SourceRect>, max_count: usize) {
    if rects.len() <= max_count {
        return;
    }
    if max_count == 0 {
        rects.clear();
        return;
    }
    if rects.len() > 64 {
        rects.sort_unstable_by_key(|rect| (rect.y, rect.x));
        let runs = rects.len().div_ceil(max_count);
        let merged: Vec<SourceRect> = rects
            .chunks(runs)
            .map(|run| run[1..].iter().fold(run[0], |acc, rect| acc.union(*rect)))
            .collect();
        *rects = merged;
        return;
    }
    while rects.len() > max_count {
        let mut best = None;
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                let merged = rects[i].union(rects[j]);
                let key = (gap_distance_sq(rects[i], rects[j]), merged.area());
                if best.is_none_or(|(_, _, best_key)| key < best_key) {
                    best = Some((i, j, key));
                }
            }
        }
        let Some((i, j, _)) = best else {
            break;
        };
        rects[i] = rects[i].union(rects[j]);
        rects.remove(j);
    }
}
