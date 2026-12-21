//! Blurs that average samples along a path through each pixel, provided by
//! the SDK and shared by Radial Blur and Zoom Blur.
//!
//! Each output pixel averages bilinear samples of the image at the positions
//! a [`Path`] gives, weighted, in premultiplied linear light (IEC 61966-2-1).
//! A texel outside the image either takes no part, its share of the weight
//! left out of the average, or repeats the nearest edge texel, as the path
//! chooses.

use alloc::{format, string::String, vec, vec::Vec};

use crate::{OperationContext, SourceRect, TileMut, TileRegion, TileView, math};

/// The samples of one output pixel.
pub trait Path {
    /// Calls `visit(x, y, weight)` for each sample of the pixel whose center is
    /// `(x, y)`, in document pixels (texel centers at `i + 0.5`).
    fn samples(&self, x: f64, y: f64, visit: &mut dyn FnMut(f64, f64, f64));

    /// Calls `visit(x0, y0, x1, y1)` with bounding boxes, in document pixels,
    /// that together contain every position the samples of any point of the
    /// rectangle `(x0, y0, x1, y1)` can reach.
    fn reaches(&self, rect: (f64, f64, f64, f64), visit: &mut dyn FnMut(f64, f64, f64, f64));

    /// Whether a texel outside the image repeats the nearest edge texel
    /// instead of being left out.
    fn clamps_edges(&self) -> bool {
        false
    }
}

/// The most rectangles one call may declare (plugin architecture, 5.1).
const MAX_RECTS: usize = 4096;

/// The source rectangles that rendering `region` reads: the cells of a grid
/// over the document, 32 pixels wide, that the paths of `region` touch,
/// coarsened until their runs fit.
pub fn source_regions(
    ctx: &OperationContext,
    region: &TileRegion,
    path: &impl Path,
) -> Vec<SourceRect> {
    let (w, h) = (ctx.doc_width, ctx.doc_height);
    if region.width == 0 || region.height == 0 || w == 0 || h == 0 {
        return Vec::new();
    }
    let mut cell = 32_u32;
    let mut cols = w.div_ceil(cell) as usize;
    let mut rows = h.div_ceil(cell) as usize;
    let mut touched = vec![false; cols * rows];
    let clamps = path.clamps_edges();
    let (xmax, ymax) = (f64::from(w) - 1.0, f64::from(h) - 1.0);
    path.reaches(
        (
            f64::from(region.x),
            f64::from(region.y),
            f64::from(region.x + region.width),
            f64::from(region.y + region.height),
        ),
        &mut |x0, y0, x1, y1| {
            mark(
                &mut touched,
                cols,
                cell,
                clamps,
                xmax,
                ymax,
                (x0, y0, x1, y1),
            );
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

/// Marks the cells one visited box touches, one texel wider on each side for
/// the bilinear neighbors of its positions.
fn mark(
    touched: &mut [bool],
    cols: usize,
    cell: u32,
    clamps: bool,
    xmax: f64,
    ymax: f64,
    (x0, y0, x1, y1): (f64, f64, f64, f64),
) {
    if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
        return;
    }
    let (mut left, mut top) = (math::floor(x0) - 1.0, math::floor(y0) - 1.0);
    let (mut right, mut bottom) = (math::ceil(x1) + 1.0, math::ceil(y1) + 1.0);
    if clamps {
        // A box outside the image still marks the nearest edge cells.
        (left, right) = (left.clamp(0.0, xmax), right.clamp(0.0, xmax));
        (top, bottom) = (top.clamp(0.0, ymax), bottom.clamp(0.0, ymax));
    } else {
        if right < 0.0 || bottom < 0.0 || left > xmax || top > ymax {
            return;
        }
        (left, top) = (left.max(0.0), top.max(0.0));
        (right, bottom) = (right.min(xmax), bottom.min(ymax));
    }
    let step = cell as usize;
    let (c0, c1) = ((left as usize) / step, (right as usize) / step);
    let (r0, r1) = ((top as usize) / step, (bottom as usize) / step);
    for r in r0..=r1 {
        for c in c0..=c1 {
            touched[r * cols + c] = true;
        }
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

/// Renders `dst` from the declared source region.
pub fn render(
    ctx: &OperationContext,
    path: &impl Path,
    src: &TileView,
    dst: &mut TileMut,
) -> Result<(), String> {
    let lut = srgb_to_linear_lut();
    let (w, h) = (i64::from(ctx.doc_width), i64::from(ctx.doc_height));
    let mut missing = None;
    let clamps = path.clamps_edges();
    for y in 0..dst.height() {
        let doc_y = f64::from(dst.origin_y() + y) + 0.5;
        for x in 0..dst.width() {
            let doc_x = f64::from(dst.origin_x() + x) + 0.5;
            let mut acc = [0.0_f64; 4];
            let mut cover = 0.0_f64;
            path.samples(doc_x, doc_y, &mut |fx, fy, weight| {
                if !fx.is_finite() || !fy.is_finite() || weight == 0.0 {
                    return;
                }
                let (ux, uy) = (fx - 0.5, fy - 0.5);
                let (ix, iy) = (math::floor(ux), math::floor(uy));
                let (tx, ty) = (ux - ix, uy - iy);
                let (ix, iy) = (ix as i64, iy as i64);
                for (row, wy) in [(iy, 1.0 - ty), (iy + 1, ty)] {
                    let row = if clamps { row.clamp(0, h - 1) } else { row };
                    if row < 0 || row >= h || wy == 0.0 {
                        continue;
                    }
                    for (col, wx) in [(ix, 1.0 - tx), (ix + 1, tx)] {
                        let col = if clamps { col.clamp(0, w - 1) } else { col };
                        if col < 0 || col >= w || wx == 0.0 {
                            continue;
                        }
                        let Some([r, g, b, a]) = src.source(col as i32, row as i32) else {
                            missing = Some((col, row));
                            continue;
                        };
                        let k = weight * wx * wy;
                        let alpha = f64::from(a) / 255.0;
                        acc[0] += lut[usize::from(r)] * alpha * k;
                        acc[1] += lut[usize::from(g)] * alpha * k;
                        acc[2] += lut[usize::from(b)] * alpha * k;
                        acc[3] += alpha * k;
                        cover += k;
                    }
                }
            });
            let out = if cover <= 0.0 {
                [0, 0, 0, 0]
            } else {
                let alpha = (acc[3] / cover).clamp(0.0, 1.0);
                let a8 = math::round(alpha * 255.0) as u8;
                if a8 == 0 {
                    [0, 0, 0, 0]
                } else {
                    let color = |c: f64| linear_to_srgb_u8(c / cover / alpha);
                    [color(acc[0]), color(acc[1]), color(acc[2]), a8]
                }
            };
            dst.set_rgba8(x, y, out);
        }
    }
    match missing {
        Some((x, y)) => Err(format!("missing declared source pixel ({x}, {y})")),
        None => Ok(()),
    }
}

/// How many samples a path `length` pixels long takes at `quality` (1 to 8):
/// about one per pixel at Quality 1, never fewer than 2 nor more than 256.
pub fn sample_count(length: f64, quality: f64) -> u32 {
    let n = math::ceil(length * quality.clamp(1.0, 8.0)) + 1.0;
    if n.is_finite() {
        n.clamp(2.0, 256.0) as u32
    } else {
        2
    }
}
