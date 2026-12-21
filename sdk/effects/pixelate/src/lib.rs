//! Pixelate: document-anchored linear-light two-pass downscale/upscale
//! pixelation (Direct2D Scale model fitted to Paint.NET 5.2 references).
//!
//! Verified against Paint.NET 5.2 references (tests 65–81) for default
//! `anchor = (0.0, 0.0)`, `scale_down = MultisampleBilinear`, and
//! `scale_up = Nearest`. Other parameter combinations (`anchor != (0.0, 0.0)`,
//! `scale_down` modes `Anisotropic`, `BicubicHq`, `Bicubic`, `Bilinear`,
//! `Nearest`, and `scale_up` modes `Bicubic`, `Bilinear`) were fitted to
//! tests 785–795: Anisotropic is trilinear filtering of a box mip chain at
//! `log2(cell size)`; Bicubic (High Quality) stays an approximation.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, SourceRect,
    TileMut, TileRegion, TileView, export_effect, math,
};

#[derive(Default)]
pub struct Pixelate;

/// D3D11 standard 4× MSAA sub-cell sample positions in `[0.0, 1.0]^2`
/// (`(-2,-6)`, `(6,-2)`, `(-6,2)`, `(2,6)` in 16ths around cell center).
const MSAA4_TAPS: [(f64, f64); 4] = [
    (6.0 / 16.0, 2.0 / 16.0),
    (14.0 / 16.0, 6.0 / 16.0),
    (2.0 / 16.0, 10.0 / 16.0),
    (10.0 / 16.0, 14.0 / 16.0),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScaleDown {
    /// Trilinear filtering of a box mip chain at `log2(cell_size)` (test 785).
    Anisotropic,
    /// Approximation: separable scaled Catmull-Rom (`a = -0.5`) over `±2 * cell_size` (test 786 misses the target).
    BicubicHq,
    /// Verified against tests 65–81: 4-tap D3D11 MSAA bilinear average.
    MultisampleBilinear,
    /// 4×4 Catmull-Rom interpolation at the cell center (test 787).
    Bicubic,
    /// 2×2 bilinear interpolation at the cell center (test 788).
    Bilinear,
    /// Nearest source pixel to the cell center (test 789).
    Nearest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScaleUp {
    /// 4×4 Catmull-Rom interpolation between cell centers (tests 790–791).
    Bicubic,
    /// 2×2 bilinear interpolation between cell centers (tests 792–793).
    Bilinear,
    /// Verified against tests 65–81: nearest cell lookup.
    Nearest,
}

fn cell_size(params: &Params) -> u32 {
    params.i32_or("cell_size", 2).clamp(1, 256) as u32
}

fn anchor(params: &Params) -> (f64, f64) {
    let (raw_x, raw_y) = params.pair_or("anchor", (0.0, 0.0));
    let ax = if raw_x.is_finite() {
        f64::from(raw_x.clamp(-1.0, 1.0))
    } else {
        0.0
    };
    let ay = if raw_y.is_finite() {
        f64::from(raw_y.clamp(-1.0, 1.0))
    } else {
        0.0
    };
    (ax, ay)
}

fn scale_down(params: &Params) -> ScaleDown {
    match params.choice_or("scale_down", 2) {
        0 => ScaleDown::Anisotropic,
        1 => ScaleDown::BicubicHq,
        3 => ScaleDown::Bicubic,
        4 => ScaleDown::Bilinear,
        5 => ScaleDown::Nearest,
        _ => ScaleDown::MultisampleBilinear,
    }
}

fn scale_up(params: &Params) -> ScaleUp {
    match params.choice_or("scale_up", 2) {
        0 => ScaleUp::Bicubic,
        1 => ScaleUp::Bilinear,
        _ => ScaleUp::Nearest,
    }
}

/// Builds the 256-entry IEC 61966-2-1 sRGB-to-linear lookup table.
fn srgb_to_linear_table() -> [f64; 256] {
    let mut table = [0.0_f64; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let c = (i as f64) / 255.0;
        *slot = if c <= 0.04045 {
            c / 12.92
        } else {
            math::pow((c + 0.055) / 1.055, 2.4)
        };
    }
    table
}

/// Converts a linear-light channel value in `0.0..=1.0` back to an sRGB byte.
fn linear_to_srgb_u8(linear: f64) -> u8 {
    let l = linear.clamp(0.0, 1.0);
    let c = if l <= 0.0031308 {
        12.92 * l
    } else {
        1.055 * math::pow(l, 1.0 / 2.4) - 0.055
    };
    math::round((c * 255.0).clamp(0.0, 255.0)) as u8
}

/// Converts a premultiplied linear-light pixel to straight RGBA8.
fn linear_premul_to_rgba8(acc: [f64; 4]) -> [u8; 4] {
    let raw_a = acc[3];
    let out_a = math::round(raw_a.clamp(0.0, 1.0) * 255.0) as u8;
    let rgb = if raw_a > 1e-12 {
        [
            linear_to_srgb_u8((acc[0] / raw_a).clamp(0.0, 1.0)),
            linear_to_srgb_u8((acc[1] / raw_a).clamp(0.0, 1.0)),
            linear_to_srgb_u8((acc[2] / raw_a).clamp(0.0, 1.0)),
        ]
    } else {
        [0, 0, 0]
    };
    [rgb[0], rgb[1], rgb[2], out_a]
}

/// Catmull-Rom (`a = -0.5`) cubic kernel weight.
fn catmull_rom(t: f64) -> f64 {
    let x = math::fabs(t);
    if x < 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

/// The mip level below the cell's level of detail `log2(cs)`, and the weight of
/// the next level up (Direct3D trilinear filtering, as Direct2D's anisotropic
/// mode uses when the scale is the same on both axes).
fn mip_lod(cs: f64) -> (u32, f64) {
    let lod = math::log(cs.max(1.0)) / core::f64::consts::LN_2;
    let level = math::floor(lod);
    (level as u32, lod - level)
}

/// The size of mip level `level` of a `doc_w × doc_h` document.
fn mip_size(doc_w: u32, doc_h: u32, level: u32) -> (u32, u32) {
    ((doc_w >> level).max(1), (doc_h >> level).max(1))
}

/// The document rows (or columns) that bilinear taps on mip level `level` read
/// for sample positions `c_min..=c_max`. Level `level` has `doc_len >> level`
/// texels (at least one) spanning the whole document, as Direct3D's mip chain
/// does, so a texel covers `doc_len / texels` pixels.
fn mip_rows(c_min: f64, c_max: f64, level: u32, doc_len: u32) -> (i32, i32) {
    let texels = (doc_len >> level).max(1);
    let scale = f64::from(doc_len) / f64::from(texels);
    let last = i64::from(texels) - 1;
    let first = (math::floor(c_min / scale - 0.5) as i64).clamp(0, last);
    let end = (math::floor(c_max / scale - 0.5) as i64 + 1).clamp(0, last);
    let lo = math::floor(first as f64 * scale) as i32;
    let hi = (math::ceil((end + 1) as f64 * scale) as i32).min(doc_len as i32) - 1;
    (lo, hi)
}

/// Returns the inclusive cell index range `[k_min, k_max]` needed along one
/// axis for output pixels `out_start..out_start + out_len`.
fn cell_range(out_start: u32, out_len: u32, center: f64, cs: f64, up: ScaleUp) -> (i32, i32) {
    let x_first = center + (f64::from(out_start) + 0.5 - center) / cs;
    let x_last = center + (f64::from(out_start + out_len - 1) + 0.5 - center) / cs;
    match up {
        ScaleUp::Nearest => (math::floor(x_first) as i32, math::floor(x_last) as i32),
        ScaleUp::Bilinear => (
            math::floor(x_first - 0.5) as i32,
            math::floor(x_last - 0.5) as i32 + 1,
        ),
        ScaleUp::Bicubic => (
            math::floor(x_first - 0.5) as i32 - 1,
            math::floor(x_last - 0.5) as i32 + 2,
        ),
    }
}

/// Returns the inclusive source coordinate range `[s_min, s_max]` (clamped to
/// `[0, doc_len - 1]`) required to evaluate cells `k_min..=k_max` on one axis.
fn source_range(
    k_min: i32,
    k_max: i32,
    center: f64,
    cs: f64,
    down: ScaleDown,
    doc_len: u32,
) -> (i32, i32) {
    let s_start_min = center + (f64::from(k_min) - center) * cs;
    let s_start_max = center + (f64::from(k_max) - center) * cs;
    let (raw_min, raw_max) = match down {
        ScaleDown::MultisampleBilinear => (
            math::floor(s_start_min + (2.0 / 16.0) * cs - 0.5) as i32,
            math::floor(s_start_max + (14.0 / 16.0) * cs - 0.5) as i32 + 1,
        ),
        ScaleDown::Anisotropic => {
            let (level, frac) = mip_lod(cs);
            let c_min = s_start_min + 0.5 * cs;
            let c_max = s_start_max + 0.5 * cs;
            let (a_lo, a_hi) = mip_rows(c_min, c_max, level, doc_len);
            if frac <= 0.0 {
                (a_lo, a_hi)
            } else {
                let (b_lo, b_hi) = mip_rows(c_min, c_max, level + 1, doc_len);
                (a_lo.min(b_lo), a_hi.max(b_hi))
            }
        }
        ScaleDown::BicubicHq => (
            math::floor(s_start_min + 0.5 * cs - 2.0 * cs) as i32,
            math::ceil(s_start_max + 0.5 * cs + 2.0 * cs) as i32,
        ),
        ScaleDown::Bicubic => (
            math::floor(s_start_min + 0.5 * cs - 0.5) as i32 - 1,
            math::floor(s_start_max + 0.5 * cs - 0.5) as i32 + 2,
        ),
        ScaleDown::Bilinear => (
            math::floor(s_start_min + 0.5 * cs - 0.5) as i32,
            math::floor(s_start_max + 0.5 * cs - 0.5) as i32 + 1,
        ),
        ScaleDown::Nearest => (
            math::floor(s_start_min + 0.5 * cs) as i32,
            math::floor(s_start_max + 0.5 * cs) as i32,
        ),
    };
    let max_coord = doc_len as i32 - 1;
    let lo = raw_min.clamp(0, max_coord);
    let hi = raw_max.clamp(0, max_coord);
    (lo.min(hi), lo.max(hi))
}

struct LinearSource {
    x0: i32,
    y0: i32,
    w: usize,
    h: usize,
    pixels: Vec<[f64; 4]>,
    doc_w: u32,
    doc_h: u32,
}

impl LinearSource {
    fn from_tile_view(
        src: &TileView,
        sx_min: i32,
        sx_max: i32,
        sy_min: i32,
        sy_max: i32,
        lut: &[f64; 256],
    ) -> Result<Self, String> {
        let w = (sx_max - sx_min + 1) as usize;
        let h = (sy_max - sy_min + 1) as usize;
        let mut pixels = Vec::with_capacity(w * h);
        for sy in sy_min..=sy_max {
            for sx in sx_min..=sx_max {
                let [r, g, b, a] = src
                    .source(sx, sy)
                    .ok_or_else(|| format!("missing declared source pixel ({sx}, {sy})"))?;
                let af = f64::from(a) / 255.0;
                pixels.push([
                    lut[usize::from(r)] * af,
                    lut[usize::from(g)] * af,
                    lut[usize::from(b)] * af,
                    af,
                ]);
            }
        }
        Ok(Self {
            x0: sx_min,
            y0: sy_min,
            w,
            h,
            pixels,
            doc_w: 0,
            doc_h: 0,
        })
    }

    /// Reads premultiplied linear-light pixel at `(sx, sy)` with edge clamping
    /// inside the fetched document bounds.
    fn get_clamped(&self, sx: i32, sy: i32) -> [f64; 4] {
        let cx = (sx - self.x0).clamp(0, self.w as i32 - 1) as usize;
        let cy = (sy - self.y0).clamp(0, self.h as i32 - 1) as usize;
        self.pixels[cy * self.w + cx]
    }

    /// Pixel `(i, j)` of mip level `level`: the area-weighted mean of the
    /// document pixels it covers. The level has `doc >> level` texels per axis
    /// (at least one) spanning the whole document, so each covers
    /// `doc / texels` pixels; the index is clamped to the level's size.
    fn mip_pixel(&self, level: u32, i: i64, j: i64) -> [f64; 4] {
        let (lw, lh) = mip_size(self.doc_w, self.doc_h, level);
        let sx_scale = f64::from(self.doc_w) / f64::from(lw);
        let sy_scale = f64::from(self.doc_h) / f64::from(lh);
        let i = i.clamp(0, i64::from(lw) - 1) as f64;
        let j = j.clamp(0, i64::from(lh) - 1) as f64;
        let (x0, x1) = (i * sx_scale, (i + 1.0) * sx_scale);
        let (y0, y1) = (j * sy_scale, (j + 1.0) * sy_scale);
        let mut acc = [0.0_f64; 4];
        let mut total = 0.0_f64;
        for sy in math::floor(y0) as i32..math::ceil(y1) as i32 {
            let wy = (y1.min(f64::from(sy + 1)) - y0.max(f64::from(sy))).max(0.0);
            for sx in math::floor(x0) as i32..math::ceil(x1) as i32 {
                let wx = (x1.min(f64::from(sx + 1)) - x0.max(f64::from(sx))).max(0.0);
                let w = wx * wy;
                let p = self.get_clamped(sx, sy);
                acc[0] += p[0] * w;
                acc[1] += p[1] * w;
                acc[2] += p[2] * w;
                acc[3] += p[3] * w;
                total += w;
            }
        }
        [
            acc[0] / total,
            acc[1] / total,
            acc[2] / total,
            acc[3] / total,
        ]
    }

    /// Bilinear sample of mip level `level` at document position `(fx, fy)`.
    fn sample_mip(&self, level: u32, fx: f64, fy: f64) -> [f64; 4] {
        let (lw, lh) = mip_size(self.doc_w, self.doc_h, level);
        let ux = fx * f64::from(lw) / f64::from(self.doc_w) - 0.5;
        let uy = fy * f64::from(lh) / f64::from(self.doc_h) - 0.5;
        let ix = math::floor(ux);
        let iy = math::floor(uy);
        let tx = ux - ix;
        let ty = uy - iy;
        let (ix, iy) = (ix as i64, iy as i64);
        let p00 = self.mip_pixel(level, ix, iy);
        let p10 = self.mip_pixel(level, ix + 1, iy);
        let p01 = self.mip_pixel(level, ix, iy + 1);
        let p11 = self.mip_pixel(level, ix + 1, iy + 1);
        let mut out = [0.0_f64; 4];
        for c in 0..4 {
            out[c] = (p00[c] * (1.0 - tx) + p10[c] * tx) * (1.0 - ty)
                + (p01[c] * (1.0 - tx) + p11[c] * tx) * ty;
        }
        out
    }

    fn sample_bilinear(&self, fx: f64, fy: f64) -> [f64; 4] {
        let ux = fx - 0.5;
        let uy = fy - 0.5;
        let ix = math::floor(ux) as i32;
        let iy = math::floor(uy) as i32;
        let tx = ux - f64::from(ix);
        let ty = uy - f64::from(iy);

        let p00 = self.get_clamped(ix, iy);
        let p10 = self.get_clamped(ix + 1, iy);
        let p01 = self.get_clamped(ix, iy + 1);
        let p11 = self.get_clamped(ix + 1, iy + 1);

        let w00 = (1.0 - tx) * (1.0 - ty);
        let w10 = tx * (1.0 - ty);
        let w01 = (1.0 - tx) * ty;
        let w11 = tx * ty;

        [
            p00[0] * w00 + p10[0] * w10 + p01[0] * w01 + p11[0] * w11,
            p00[1] * w00 + p10[1] * w10 + p01[1] * w01 + p11[1] * w11,
            p00[2] * w00 + p10[2] * w10 + p01[2] * w01 + p11[2] * w11,
            p00[3] * w00 + p10[3] * w10 + p01[3] * w01 + p11[3] * w11,
        ]
    }

    fn sample_bicubic(&self, fx: f64, fy: f64) -> [f64; 4] {
        let ux = fx - 0.5;
        let uy = fy - 0.5;
        let ix = math::floor(ux) as i32;
        let iy = math::floor(uy) as i32;
        let tx = ux - f64::from(ix);
        let ty = uy - f64::from(iy);

        let wx = [
            catmull_rom(tx + 1.0),
            catmull_rom(tx),
            catmull_rom(tx - 1.0),
            catmull_rom(tx - 2.0),
        ];
        let wy = [
            catmull_rom(ty + 1.0),
            catmull_rom(ty),
            catmull_rom(ty - 1.0),
            catmull_rom(ty - 2.0),
        ];

        let mut acc = [0.0_f64; 4];
        for (dy, &wy_val) in wy.iter().enumerate() {
            let sy = iy + dy as i32 - 1;
            for (dx, &wx_val) in wx.iter().enumerate() {
                let w = wx_val * wy_val;
                let p = self.get_clamped(ix + dx as i32 - 1, sy);
                acc[0] += p[0] * w;
                acc[1] += p[1] * w;
                acc[2] += p[2] * w;
                acc[3] += p[3] * w;
            }
        }
        acc
    }

    /// Evaluates the entire `(kx_min..=kx_max) x (ky_min..=ky_max)` cell grid
    /// for `ScaleDown::BicubicHq` as two 1D separable passes (horizontal then
    /// vertical), folding clamped border taps so each cell evaluates `O(cs)`
    /// taps instead of `O(cs^2)`.
    #[allow(clippy::too_many_arguments)]
    fn eval_bicubic_hq_grid(
        &self,
        kx_min: i32,
        kx_max: i32,
        ky_min: i32,
        ky_max: i32,
        cx_center: f64,
        cy_center: f64,
        cs: f64,
    ) -> Vec<[f64; 4]> {
        let cell_w = (kx_max - kx_min + 1) as usize;
        let cell_h = (ky_max - ky_min + 1) as usize;

        // Build compact clamped 1D weight lists per cell column:
        // `(col_lo, weights_over_clamped_cols, weight_sum, center_x)`.
        let mut x_kernels: Vec<(usize, Vec<f64>, f64, f64)> = Vec::with_capacity(cell_w);
        let max_cx = self.w as i32 - 1;
        for kx in kx_min..=kx_max {
            let xs = cx_center + (f64::from(kx) - cx_center) * cs;
            let cx = xs + 0.5 * cs;
            let ix0 = math::floor(cx - 2.0 * cs) as i32;
            let ix1 = math::ceil(cx + 2.0 * cs) as i32;
            let c_lo = (ix0 - self.x0).clamp(0, max_cx) as usize;
            let c_hi = (ix1 - self.x0).clamp(0, max_cx) as usize;
            let mut weights = vec![0.0_f64; c_hi - c_lo + 1];
            let mut w_sum = 0.0_f64;
            for sx in ix0..=ix1 {
                let wx = catmull_rom((f64::from(sx) + 0.5 - cx) / cs);
                if wx != 0.0 {
                    let c = (sx - self.x0).clamp(0, max_cx) as usize;
                    weights[c - c_lo] += wx;
                    w_sum += wx;
                }
            }
            x_kernels.push((c_lo, weights, w_sum, cx));
        }

        // Horizontal pass: for each source row `r` in `0..self.h`, compute the
        // weighted horizontal sum for every cell column `col_idx`.
        let mut horiz = vec![[0.0_f64; 4]; self.h * cell_w];
        for r in 0..self.h {
            let src_row = &self.pixels[r * self.w..(r + 1) * self.w];
            let h_row = &mut horiz[r * cell_w..(r + 1) * cell_w];
            for (col_idx, (c_lo, weights, _, _)) in x_kernels.iter().enumerate() {
                let mut acc = [0.0_f64; 4];
                for (offset, &wx) in weights.iter().enumerate() {
                    if wx == 0.0 {
                        continue;
                    }
                    let p = src_row[c_lo + offset];
                    acc[0] += p[0] * wx;
                    acc[1] += p[1] * wx;
                    acc[2] += p[2] * wx;
                    acc[3] += p[3] * wx;
                }
                h_row[col_idx] = acc;
            }
        }

        // Vertical pass: combine horizontal sums per cell row `ky`.
        let mut cells = vec![[0.0_f64; 4]; cell_w * cell_h];
        let max_cy = self.h as i32 - 1;
        let mut y_weights = Vec::new();
        for (row_idx, ky) in (ky_min..=ky_max).enumerate() {
            let ys = cy_center + (f64::from(ky) - cy_center) * cs;
            let cy = ys + 0.5 * cs;
            let iy0 = math::floor(cy - 2.0 * cs) as i32;
            let iy1 = math::ceil(cy + 2.0 * cs) as i32;
            let r_lo = (iy0 - self.y0).clamp(0, max_cy) as usize;
            let r_hi = (iy1 - self.y0).clamp(0, max_cy) as usize;
            y_weights.clear();
            y_weights.resize(r_hi - r_lo + 1, 0.0_f64);
            let mut wy_sum = 0.0_f64;
            for sy in iy0..=iy1 {
                let wy = catmull_rom((f64::from(sy) + 0.5 - cy) / cs);
                if wy != 0.0 {
                    let r = (sy - self.y0).clamp(0, max_cy) as usize;
                    y_weights[r - r_lo] += wy;
                    wy_sum += wy;
                }
            }

            let dst_row = &mut cells[row_idx * cell_w..(row_idx + 1) * cell_w];
            for (offset, &wy) in y_weights.iter().enumerate() {
                if wy == 0.0 {
                    continue;
                }
                let h_row = &horiz[(r_lo + offset) * cell_w..(r_lo + offset + 1) * cell_w];
                for (d, s) in dst_row.iter_mut().zip(h_row.iter()) {
                    d[0] += s[0] * wy;
                    d[1] += s[1] * wy;
                    d[2] += s[2] * wy;
                    d[3] += s[3] * wy;
                }
            }

            let fallback_y = math::floor(cy) as i32;
            for (col_idx, (_, _, wx_sum, cx)) in x_kernels.iter().enumerate() {
                let w_sum = *wx_sum * wy_sum;
                if w_sum != 0.0 {
                    let inv = 1.0 / w_sum;
                    dst_row[col_idx][0] *= inv;
                    dst_row[col_idx][1] *= inv;
                    dst_row[col_idx][2] *= inv;
                    dst_row[col_idx][3] *= inv;
                } else {
                    dst_row[col_idx] = self.get_clamped(math::floor(*cx) as i32, fallback_y);
                }
            }
        }

        cells
    }

    fn eval_cell(&self, xs: f64, ys: f64, cs: f64, down: ScaleDown) -> [f64; 4] {
        match down {
            ScaleDown::MultisampleBilinear => {
                let mut acc = [0.0_f64; 4];
                for &(u, v) in &MSAA4_TAPS {
                    let s = self.sample_bilinear(xs + u * cs, ys + v * cs);
                    acc[0] += s[0];
                    acc[1] += s[1];
                    acc[2] += s[2];
                    acc[3] += s[3];
                }
                [acc[0] * 0.25, acc[1] * 0.25, acc[2] * 0.25, acc[3] * 0.25]
            }
            ScaleDown::Anisotropic => {
                let (level, frac) = mip_lod(cs);
                let (cx, cy) = (xs + 0.5 * cs, ys + 0.5 * cs);
                let lo = self.sample_mip(level, cx, cy);
                if frac <= 0.0 {
                    return lo;
                }
                let hi = self.sample_mip(level + 1, cx, cy);
                [
                    lo[0] + (hi[0] - lo[0]) * frac,
                    lo[1] + (hi[1] - lo[1]) * frac,
                    lo[2] + (hi[2] - lo[2]) * frac,
                    lo[3] + (hi[3] - lo[3]) * frac,
                ]
            }
            ScaleDown::BicubicHq => {
                let cx = xs + 0.5 * cs;
                let cy = ys + 0.5 * cs;
                let ix0 = math::floor(cx - 2.0 * cs) as i32;
                let ix1 = math::ceil(cx + 2.0 * cs) as i32;
                let iy0 = math::floor(cy - 2.0 * cs) as i32;
                let iy1 = math::ceil(cy + 2.0 * cs) as i32;

                let mut acc = [0.0_f64; 4];
                let mut w_sum = 0.0_f64;
                for sy in iy0..=iy1 {
                    let wy = catmull_rom((f64::from(sy) + 0.5 - cy) / cs);
                    if wy == 0.0 {
                        continue;
                    }
                    for sx in ix0..=ix1 {
                        let wx = catmull_rom((f64::from(sx) + 0.5 - cx) / cs);
                        if wx == 0.0 {
                            continue;
                        }
                        let w = wx * wy;
                        let p = self.get_clamped(sx, sy);
                        acc[0] += p[0] * w;
                        acc[1] += p[1] * w;
                        acc[2] += p[2] * w;
                        acc[3] += p[3] * w;
                        w_sum += w;
                    }
                }
                if w_sum != 0.0 {
                    [
                        acc[0] / w_sum,
                        acc[1] / w_sum,
                        acc[2] / w_sum,
                        acc[3] / w_sum,
                    ]
                } else {
                    self.get_clamped(math::floor(cx) as i32, math::floor(cy) as i32)
                }
            }
            ScaleDown::Bicubic => self.sample_bicubic(xs + 0.5 * cs, ys + 0.5 * cs),
            ScaleDown::Bilinear => self.sample_bilinear(xs + 0.5 * cs, ys + 0.5 * cs),
            ScaleDown::Nearest => self.get_clamped(
                math::floor(xs + 0.5 * cs) as i32,
                math::floor(ys + 0.5 * cs) as i32,
            ),
        }
    }
}

impl EffectPlugin for Pixelate {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            0,
            BorderMode::Clamp,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn source_regions(
        &self,
        ctx: &OperationContext,
        params: &Params,
        region: &TileRegion,
    ) -> Result<Vec<SourceRect>, String> {
        let cs_u32 = cell_size(params);
        if cs_u32 <= 1 || region.width == 0 || region.height == 0 {
            return Ok(Vec::new());
        }
        let cs = f64::from(cs_u32);
        let (ax, ay) = anchor(params);
        let cx_center = f64::from(ctx.doc_width) * (ax + 1.0) * 0.5;
        let cy_center = f64::from(ctx.doc_height) * (ay + 1.0) * 0.5;
        let down = scale_down(params);
        let up = scale_up(params);

        let (kx_min, kx_max) = cell_range(region.x, region.width, cx_center, cs, up);
        let (ky_min, ky_max) = cell_range(region.y, region.height, cy_center, cs, up);
        let (sx_min, sx_max) = source_range(kx_min, kx_max, cx_center, cs, down, ctx.doc_width);
        let (sy_min, sy_max) = source_range(ky_min, ky_max, cy_center, cs, down, ctx.doc_height);

        Ok(vec![SourceRect::new(
            sx_min,
            sy_min,
            (sx_max - sx_min + 1) as u32,
            (sy_max - sy_min + 1) as u32,
        )])
    }

    fn render_tile(
        &self,
        ctx: &OperationContext,
        params: &Params,
        _reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        let cs_u32 = cell_size(params);
        if cs_u32 <= 1 {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    dst.set_rgba8(x, y, src.rgba8(x as i32, y as i32));
                }
            }
            return Ok(());
        }
        if dst.width() == 0 || dst.height() == 0 {
            return Ok(());
        }

        let cs = f64::from(cs_u32);
        let (ax, ay) = anchor(params);
        let cx_center = f64::from(ctx.doc_width) * (ax + 1.0) * 0.5;
        let cy_center = f64::from(ctx.doc_height) * (ay + 1.0) * 0.5;
        let down = scale_down(params);
        let up = scale_up(params);

        let (kx_min, kx_max) = cell_range(dst.origin_x(), dst.width(), cx_center, cs, up);
        let (ky_min, ky_max) = cell_range(dst.origin_y(), dst.height(), cy_center, cs, up);
        let (sx_min, sx_max) = source_range(kx_min, kx_max, cx_center, cs, down, ctx.doc_width);
        let (sy_min, sy_max) = source_range(ky_min, ky_max, cy_center, cs, down, ctx.doc_height);

        let lut = srgb_to_linear_table();
        let mut linear_src =
            LinearSource::from_tile_view(src, sx_min, sx_max, sy_min, sy_max, &lut)?;
        linear_src.doc_w = ctx.doc_width;
        linear_src.doc_h = ctx.doc_height;

        let cell_w = (kx_max - kx_min + 1) as usize;
        let cell_h = (ky_max - ky_min + 1) as usize;
        let cells = if down == ScaleDown::BicubicHq {
            linear_src
                .eval_bicubic_hq_grid(kx_min, kx_max, ky_min, ky_max, cx_center, cy_center, cs)
        } else {
            let mut cells = Vec::with_capacity(cell_w * cell_h);
            for ky in ky_min..=ky_max {
                let ys = cy_center + (f64::from(ky) - cy_center) * cs;
                for kx in kx_min..=kx_max {
                    let xs = cx_center + (f64::from(kx) - cx_center) * cs;
                    cells.push(linear_src.eval_cell(xs, ys, cs, down));
                }
            }
            cells
        };

        if up == ScaleUp::Nearest {
            let cells_rgba: Vec<[u8; 4]> = cells
                .iter()
                .map(|&acc| linear_premul_to_rgba8(acc))
                .collect();
            for y in 0..dst.height() {
                let doc_y = dst.origin_y() + y;
                let y_mid = cy_center + (f64::from(doc_y) + 0.5 - cy_center) / cs;
                let iy = (math::floor(y_mid) as i32 - ky_min) as usize;
                let row = iy * cell_w;
                for x in 0..dst.width() {
                    let doc_x = dst.origin_x() + x;
                    let x_mid = cx_center + (f64::from(doc_x) + 0.5 - cx_center) / cs;
                    let ix = (math::floor(x_mid) as i32 - kx_min) as usize;
                    dst.set_rgba8(x, y, cells_rgba[row + ix]);
                }
            }
            return Ok(());
        }

        let cell_at = |kx: i32, ky: i32| -> [f64; 4] {
            let ix = (kx - kx_min) as usize;
            let iy = (ky - ky_min) as usize;
            cells[iy * cell_w + ix]
        };

        for y in 0..dst.height() {
            let doc_y = dst.origin_y() + y;
            let y_mid = cy_center + (f64::from(doc_y) + 0.5 - cy_center) / cs;
            for x in 0..dst.width() {
                let doc_x = dst.origin_x() + x;
                let x_mid = cx_center + (f64::from(doc_x) + 0.5 - cx_center) / cs;

                let acc = match up {
                    ScaleUp::Nearest => {
                        cell_at(math::floor(x_mid) as i32, math::floor(y_mid) as i32)
                    }
                    ScaleUp::Bilinear => {
                        let ux = x_mid - 0.5;
                        let uy = y_mid - 0.5;
                        let ix = math::floor(ux) as i32;
                        let iy = math::floor(uy) as i32;
                        let tx = ux - f64::from(ix);
                        let ty = uy - f64::from(iy);
                        let p00 = cell_at(ix, iy);
                        let p10 = cell_at(ix + 1, iy);
                        let p01 = cell_at(ix, iy + 1);
                        let p11 = cell_at(ix + 1, iy + 1);
                        let w00 = (1.0 - tx) * (1.0 - ty);
                        let w10 = tx * (1.0 - ty);
                        let w01 = (1.0 - tx) * ty;
                        let w11 = tx * ty;
                        [
                            p00[0] * w00 + p10[0] * w10 + p01[0] * w01 + p11[0] * w11,
                            p00[1] * w00 + p10[1] * w10 + p01[1] * w01 + p11[1] * w11,
                            p00[2] * w00 + p10[2] * w10 + p01[2] * w01 + p11[2] * w11,
                            p00[3] * w00 + p10[3] * w10 + p01[3] * w01 + p11[3] * w11,
                        ]
                    }
                    ScaleUp::Bicubic => {
                        let ux = x_mid - 0.5;
                        let uy = y_mid - 0.5;
                        let ix = math::floor(ux) as i32;
                        let iy = math::floor(uy) as i32;
                        let tx = ux - f64::from(ix);
                        let ty = uy - f64::from(iy);
                        let wx = [
                            catmull_rom(tx + 1.0),
                            catmull_rom(tx),
                            catmull_rom(tx - 1.0),
                            catmull_rom(tx - 2.0),
                        ];
                        let wy = [
                            catmull_rom(ty + 1.0),
                            catmull_rom(ty),
                            catmull_rom(ty - 1.0),
                            catmull_rom(ty - 2.0),
                        ];
                        let mut sum = [0.0_f64; 4];
                        for (dy, &wy_val) in wy.iter().enumerate() {
                            let cy_idx = iy + dy as i32 - 1;
                            for (dx, &wx_val) in wx.iter().enumerate() {
                                let w = wx_val * wy_val;
                                let p = cell_at(ix + dx as i32 - 1, cy_idx);
                                sum[0] += p[0] * w;
                                sum[1] += p[1] * w;
                                sum[2] += p[2] * w;
                                sum[3] += p[3] * w;
                            }
                        }
                        sum
                    }
                };

                dst.set_rgba8(x, y, linear_premul_to_rgba8(acc));
            }
        }
        Ok(())
    }
}

export_effect!(Pixelate);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("pixelate", true)
            .int("cell_size", "param.cell_size", 1, 256, 2)
            .center_offset("anchor", "param.anchor", 0.0, 0.0)
            .choice(
                "scale_down",
                "param.scale_down",
                2,
                &[
                    "option.anisotropic",
                    "option.bicubic_hq",
                    "option.multisample_bilinear",
                    "option.bicubic",
                    "option.bilinear",
                    "option.nearest",
                ],
            )
            .choice(
                "scale_up",
                "param.scale_up",
                2,
                &["option.bicubic", "option.bilinear", "option.nearest"],
            )
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn srgb_round_trip() {
        let lut = srgb_to_linear_table();
        for byte in 0..=255_u8 {
            let round_tripped = linear_to_srgb_u8(lut[usize::from(byte)]);
            assert_eq!(round_tripped, byte, "sRGB round trip failed at {byte}");
        }
    }

    #[test]
    fn separable_bicubic_hq_matches_2d_reference() {
        let lut = srgb_to_linear_table();
        let w = 24_usize;
        let h = 20_usize;
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let r = ((x * 23 + y * 11) % 256) as u8;
                let g = ((x * 7 + y * 31) % 256) as u8;
                let b = ((x * 17 + y * 19) % 256) as u8;
                let a = if (x + y) % 4 == 0 { 0 } else { 255 };
                let af = f64::from(a) / 255.0;
                pixels.push([
                    lut[usize::from(r)] * af,
                    lut[usize::from(g)] * af,
                    lut[usize::from(b)] * af,
                    af,
                ]);
            }
        }
        let src = LinearSource {
            x0: 0,
            y0: 0,
            w,
            h,
            pixels,
            doc_w: w as u32,
            doc_h: h as u32,
        };
        for &(cs, ax, ay) in &[(4.0_f64, 0.0_f64, 0.0_f64), (7.0, -0.35, 0.25)] {
            let cx_center = f64::from(src.doc_w) * (ax + 1.0) * 0.5;
            let cy_center = f64::from(src.doc_h) * (ay + 1.0) * 0.5;
            let (kx_min, kx_max) = cell_range(0, src.doc_w, cx_center, cs, ScaleUp::Bicubic);
            let (ky_min, ky_max) = cell_range(0, src.doc_h, cy_center, cs, ScaleUp::Bicubic);
            let fast =
                src.eval_bicubic_hq_grid(kx_min, kx_max, ky_min, ky_max, cx_center, cy_center, cs);
            let cell_w = (kx_max - kx_min + 1) as usize;
            for (row_idx, ky) in (ky_min..=ky_max).enumerate() {
                let ys = cy_center + (f64::from(ky) - cy_center) * cs;
                for (col_idx, kx) in (kx_min..=kx_max).enumerate() {
                    let xs = cx_center + (f64::from(kx) - cx_center) * cs;
                    let expected = src.eval_cell(xs, ys, cs, ScaleDown::BicubicHq);
                    let got = fast[row_idx * cell_w + col_idx];
                    for c in 0..4 {
                        assert!(
                            (got[c] - expected[c]).abs() <= 1e-12,
                            "mismatch at cell ({kx},{ky}) ch {c}: got={} expected={}",
                            got[c],
                            expected[c]
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn bicubic_alpha_overshoot_does_not_brighten_unpremultiplied_rgb() {
        // Uniform mid-gray opaque block next to transparent pixels: bicubic
        // upscale rings alpha above 1.0, and unpremultiplying by raw_a must
        // preserve the exact gray value instead of brightening it.
        let plugin = Pixelate;
        let doc_w = 16_u32;
        let doc_h = 8_u32;
        let mut pixels = vec![0_u8; (doc_w * doc_h * 4) as usize];
        for y in 0..doc_h {
            for x in 0..doc_w {
                let i = ((y * doc_w + x) * 4) as usize;
                if (4..12).contains(&x) {
                    pixels[i] = 128;
                    pixels[i + 1] = 128;
                    pixels[i + 2] = 128;
                    pixels[i + 3] = 255;
                }
            }
        }
        let region = openpdnr_plugin_sdk::wit::TileRegion {
            out_x: 0,
            out_y: 0,
            out_w: doc_w,
            out_h: doc_h,
            halo: 0,
        };
        let sources = [openpdnr_plugin_sdk::wit::SourceBlock {
            rect: openpdnr_plugin_sdk::wit::SourceRect {
                x: 0,
                y: 0,
                w: doc_w,
                h: doc_h,
            },
            pixels: pixels.clone(),
        }];
        let view = TileView::from_wit_with_sources(region, &pixels, &sources).expect("tile view");
        let ctx = OperationContext {
            doc_width: doc_w,
            doc_height: doc_h,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed: 0,
            dpi_x: 96.0,
            dpi_y: 96.0,
        };
        let mut params = Params::new();
        params.set("cell_size", openpdnr_plugin_sdk::Value::Int32(4));
        params.set("scale_down", openpdnr_plugin_sdk::Value::Choice(5)); // Nearest
        params.set("scale_up", openpdnr_plugin_sdk::Value::Choice(0)); // Bicubic
        let mut dst = TileMut::new(0, 0, doc_w, doc_h);
        plugin
            .render_tile(&ctx, &params, None, &view, &mut dst)
            .expect("render");
        let out = dst.into_bytes();
        for chunk in out.as_chunks::<4>().0 {
            if chunk[3] > 0 {
                assert_eq!(chunk[0], 128, "unexpected overshoot brightening: {chunk:?}");
                assert_eq!(chunk[1], 128, "unexpected overshoot brightening: {chunk:?}");
                assert_eq!(chunk[2], 128, "unexpected overshoot brightening: {chunk:?}");
            }
        }
    }

    #[test]
    fn cubic_partition_of_unity() {
        for step in 0..=10 {
            let t = f64::from(step) / 10.0;
            let sum =
                catmull_rom(t + 1.0) + catmull_rom(t) + catmull_rom(t - 1.0) + catmull_rom(t - 2.0);
            assert!((sum - 1.0).abs() <= 1e-12, "sum={sum} at t={t}");
        }
    }

    fn json_object_keys(text: &str) -> Vec<String> {
        let mut keys = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(after_quote) = trimmed.strip_prefix('"')
                && let Some((key, _)) = after_quote.split_once("\":")
            {
                keys.push(key.to_owned());
            }
        }
        keys.sort();
        keys
    }

    #[test]
    fn i18n_catalogs_have_matching_keys() {
        let expected_keys = [
            "menu.pixelate",
            "option.anisotropic",
            "option.bicubic",
            "option.bicubic_hq",
            "option.bilinear",
            "option.multisample_bilinear",
            "option.nearest",
            "param.anchor",
            "param.cell_size",
            "param.scale_down",
            "param.scale_up",
        ];
        let catalogs = [
            ("en-us", include_str!("../i18n/en-us.json")),
            ("fr-fr", include_str!("../i18n/fr-fr.json")),
            ("es-es", include_str!("../i18n/es-es.json")),
            ("de-de", include_str!("../i18n/de-de.json")),
            ("pt-br", include_str!("../i18n/pt-br.json")),
            ("it-it", include_str!("../i18n/it-it.json")),
            ("ru-ru", include_str!("../i18n/ru-ru.json")),
            ("ar-sa", include_str!("../i18n/ar-sa.json")),
            ("zh-cn", include_str!("../i18n/zh-cn.json")),
            ("ja-jp", include_str!("../i18n/ja-jp.json")),
        ];
        for (lang, text) in catalogs {
            let keys = json_object_keys(text);
            assert_eq!(
                keys.iter().map(String::as_str).collect::<Vec<_>>(),
                expected_keys,
                "catalog {lang} has mismatched keys"
            );
        }
    }
}
