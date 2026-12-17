//! Paint.NET 5.2's distortion pipeline, shared by Bulge, Twist, Polar
//! Inversion, Spherize, Tile Reflection, and Waves. Each package keeps an
//! identical copy of this file (a test in `openpaintr-plugins` checks it), because a
//! package may depend on the SDK only.
//!
//! Fitted to the Paint.NET 5.2 references 644–763: each output pixel averages
//! `Quality²` samples of the source at the positions an effect's map gives.
//! The samples sit on a `Quality × Quality` grid, rotated by `atan(1 /
//! Quality)` and stretched by `√(Quality² + 1) / Quality`, so that grid point
//! `(x, y)` moves to `(x − y / Quality, y + x / Quality)`. Each sample is
//! bilinear, in premultiplied linear light, with its fractional weights
//! rounded to 1/256 as a GPU sampler does. Edge Behavior folds the texel
//! coordinates: Clamp repeats the edge, Wrap tiles, Reflect mirrors with the
//! edge pixel repeated, and Transparent reads nothing outside. A sample whose
//! position is not a number (the exact center of Twist and Polar Inversion)
//! counts as transparent.

use openpdnr_plugin_sdk::{OperationContext, SourceRect, TileMut, TileRegion, TileView, math};

/// Edge Behavior, in the order of Paint.NET's choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Clamp,
    Wrap,
    Reflect,
    Transparent,
}

impl Edge {
    // Twist has no Edge Behavior choice.
    #[allow(dead_code)]
    pub fn from_choice(index: u32) -> Self {
        match index {
            1 => Self::Wrap,
            2 => Self::Reflect,
            3 => Self::Transparent,
            _ => Self::Clamp,
        }
    }

    /// The texel that coordinate `i` reads on an axis of `n` pixels, or `None`
    /// when it reads transparency.
    fn fold(self, i: i64, n: i64) -> Option<i64> {
        match self {
            Self::Clamp => Some(i.clamp(0, n - 1)),
            Self::Wrap => Some(i.rem_euclid(n)),
            Self::Reflect => {
                let v = i.rem_euclid(2 * n);
                Some(if v < n { v } else { 2 * n - 1 - v })
            }
            Self::Transparent => (0..n).contains(&i).then_some(i),
        }
    }
}

/// A map from an output position to the source position it reads, both in
/// document pixels with pixel `i`'s center at `i + 0.5`.
pub trait Warp {
    fn map(&self, x: f64, y: f64) -> (f64, f64);
}

/// The sample offsets within a pixel for `quality` (1 to 8).
pub fn offsets(quality: i32) -> Vec<(f64, f64)> {
    let q = quality.clamp(1, 8);
    let qf = f64::from(q);
    let mut out = Vec::with_capacity((q * q) as usize);
    for j in 0..q {
        for i in 0..q {
            let x = (f64::from(i) + 0.5) / qf - 0.5;
            let y = (f64::from(j) + 0.5) / qf - 0.5;
            out.push((x - y / qf, y + x / qf));
        }
    }
    out
}

/// The top-left texel of a bilinear sample at `f` and the weight of the next
/// one, rounded to 1/256.
fn split(f: f64) -> (i64, f64) {
    let u = f - 0.5;
    let base = math::floor(u);
    let t = math::round((u - base) * 256.0) / 256.0;
    // `as` saturates: a coordinate far outside still folds deterministically.
    (base as i64, t)
}

/// Calls `visit` with each document texel the samples of `region` read.
fn for_each_texel(
    ctx: &OperationContext,
    (x0, y0, width, height): (u32, u32, u32, u32),
    samples: &[(f64, f64)],
    warp: &impl Warp,
    edge: Edge,
    mut visit: impl FnMut(i64, i64),
) {
    let (w, h) = (i64::from(ctx.doc_width), i64::from(ctx.doc_height));
    for y in y0..y0 + height {
        for x in x0..x0 + width {
            for &(ox, oy) in samples {
                let (fx, fy) = warp.map(f64::from(x) + 0.5 + ox, f64::from(y) + 0.5 + oy);
                if !fx.is_finite() || !fy.is_finite() {
                    continue;
                }
                let (ix, _) = split(fx);
                let (iy, _) = split(fy);
                for ty in [iy, iy.saturating_add(1)] {
                    let Some(sy) = edge.fold(ty, h) else { continue };
                    for tx in [ix, ix.saturating_add(1)] {
                        if let Some(sx) = edge.fold(tx, w) {
                            visit(sx, sy);
                        }
                    }
                }
            }
        }
    }
}

/// The most rectangles one call may declare (plugin architecture, 5.1).
const MAX_RECTS: usize = 4096;

/// The source rectangles that rendering `region` reads: the touched cells of a
/// grid over the document, 32 pixels wide, coarsened until their runs fit.
pub fn source_regions(
    ctx: &OperationContext,
    region: &TileRegion,
    quality: i32,
    warp: &impl Warp,
    edge: Edge,
) -> Vec<SourceRect> {
    let (w, h) = (ctx.doc_width, ctx.doc_height);
    if region.width == 0 || region.height == 0 || w == 0 || h == 0 {
        return Vec::new();
    }
    let mut cell = 32_u32;
    let mut cols = w.div_ceil(cell) as usize;
    let mut rows = h.div_ceil(cell) as usize;
    let mut touched = vec![false; cols * rows];
    for_each_texel(
        ctx,
        (region.x, region.y, region.width, region.height),
        &offsets(quality),
        warp,
        edge,
        |sx, sy| {
            touched[(sy as usize / 32) * cols + sx as usize / 32] = true;
        },
    );
    loop {
        let rects = runs(&touched, cols, rows, cell, w, h);
        if rects.len() <= MAX_RECTS {
            return rects;
        }
        let (new_cols, new_rows) = (cols.div_ceil(2), rows.div_ceil(2));
        let mut coarse = vec![false; new_cols * new_rows];
        for r in 0..rows {
            for c in 0..cols {
                if touched[r * cols + c] {
                    coarse[(r / 2) * new_cols + c / 2] = true;
                }
            }
        }
        (touched, cols, rows, cell) = (coarse, new_cols, new_rows, cell * 2);
    }
}

/// One rectangle per horizontal run of touched cells, clipped to the document.
fn runs(touched: &[bool], cols: usize, rows: usize, cell: u32, w: u32, h: u32) -> Vec<SourceRect> {
    let mut rects = Vec::new();
    for r in 0..rows {
        let mut c = 0;
        while c < cols {
            if !touched[r * cols + c] {
                c += 1;
                continue;
            }
            let start = c;
            while c < cols && touched[r * cols + c] {
                c += 1;
            }
            let x = start as u32 * cell;
            let y = r as u32 * cell;
            let right = (c as u32 * cell).min(w);
            let bottom = (y + cell).min(h);
            rects.push(SourceRect::new(x as i32, y as i32, right - x, bottom - y));
        }
    }
    rects
}

fn srgb_to_linear_lut() -> [f64; 256] {
    core::array::from_fn(|i| {
        let v = i as f64 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            math::pow((v + 0.055) / 1.055, 2.4)
        }
    })
}

fn linear_to_srgb_u8(linear: f64) -> u8 {
    let v = linear.clamp(0.0, 1.0);
    let s = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * math::pow(v, 1.0 / 2.4) - 0.055
    };
    math::round(s * 255.0).clamp(0.0, 255.0) as u8
}

/// Renders the output tile `dst` by sampling the declared source regions.
pub fn render(
    ctx: &OperationContext,
    quality: i32,
    warp: &impl Warp,
    edge: Edge,
    src: &TileView,
    dst: &mut TileMut,
) -> Result<(), String> {
    let lut = srgb_to_linear_lut();
    let samples = offsets(quality);
    let count = samples.len() as f64;
    let (w, h) = (i64::from(ctx.doc_width), i64::from(ctx.doc_height));
    let texel = |sx: i64, sy: i64| -> Result<[f64; 4], String> {
        let [r, g, b, a] = src
            .source(sx as i32, sy as i32)
            .ok_or_else(|| format!("missing declared source pixel ({sx}, {sy})"))?;
        let alpha = f64::from(a) / 255.0;
        Ok([
            lut[usize::from(r)] * alpha,
            lut[usize::from(g)] * alpha,
            lut[usize::from(b)] * alpha,
            alpha,
        ])
    };
    for y in 0..dst.height() {
        let doc_y = f64::from(dst.origin_y() + y);
        for x in 0..dst.width() {
            let doc_x = f64::from(dst.origin_x() + x);
            let mut acc = [0.0_f64; 4];
            for &(ox, oy) in &samples {
                let (fx, fy) = warp.map(doc_x + 0.5 + ox, doc_y + 0.5 + oy);
                if !fx.is_finite() || !fy.is_finite() {
                    continue;
                }
                let (ix, tx) = split(fx);
                let (iy, ty) = split(fy);
                for (row, wy) in [(iy, 1.0 - ty), (iy.saturating_add(1), ty)] {
                    let Some(sy) = edge.fold(row, h) else {
                        continue;
                    };
                    for (col, wx) in [(ix, 1.0 - tx), (ix.saturating_add(1), tx)] {
                        let Some(sx) = edge.fold(col, w) else {
                            continue;
                        };
                        let weight = wx * wy;
                        if weight == 0.0 {
                            continue;
                        }
                        let p = texel(sx, sy)?;
                        for (sum, v) in acc.iter_mut().zip(p) {
                            *sum += v * weight;
                        }
                    }
                }
            }
            let alpha = (acc[3] / count).clamp(0.0, 1.0);
            let a8 = math::round(alpha * 255.0) as u8;
            let out = if a8 == 0 {
                [0, 0, 0, 0]
            } else {
                let unpremultiply = |c: f64| linear_to_srgb_u8(c / count / alpha);
                [
                    unpremultiply(acc[0]),
                    unpremultiply(acc[1]),
                    unpremultiply(acc[2]),
                    a8,
                ]
            };
            dst.set_rgba8(x, y, out);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_stay_inside_the_pixel_and_average_to_its_center() {
        for q in 1..=8 {
            let o = offsets(q);
            assert_eq!(o.len(), (q * q) as usize);
            let (sx, sy) = o.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x, b + y));
            assert!(sx.abs() < 1e-12 && sy.abs() < 1e-12, "{q}");
            assert!(o.iter().all(|(x, y)| x.abs() < 1.0 && y.abs() < 1.0));
        }
        assert_eq!(offsets(1), vec![(0.0, 0.0)]);
    }

    #[test]
    fn edges_fold_like_paint_net() {
        assert_eq!(Edge::Clamp.fold(-3, 4), Some(0));
        assert_eq!(Edge::Wrap.fold(-1, 4), Some(3));
        assert_eq!(Edge::Reflect.fold(-1, 4), Some(0));
        assert_eq!(Edge::Reflect.fold(4, 4), Some(3));
        assert_eq!(Edge::Reflect.fold(i64::MAX, 4), Some(0));
        assert_eq!(Edge::Transparent.fold(4, 4), None);
    }
}
