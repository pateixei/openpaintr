//! Pixelate: document-anchored linear-light two-pass downscale/upscale
//! pixelation (Direct2D Scale model fitted to Paint.NET 5.2 references).
//!
//! Verified against Paint.NET 5.2 references (tests 65–81) for default
//! `anchor = (0.0, 0.0)`, `scale_down = MultisampleBilinear`, and
//! `scale_up = Nearest`. Other parameter combinations (`anchor != (0.0, 0.0)`,
//! `scale_down` modes `Anisotropic`, `BicubicHq`, `Bicubic`, `Bilinear`,
//! `Nearest`, and `scale_up` modes `Bicubic`, `Bilinear`) have no Paint.NET
//! reference fixture and are unverified.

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
    /// Unverified: continuous area/box average over the cell footprint.
    Anisotropic,
    /// Unverified: separable scaled Catmull-Rom (`a = -0.5`) over `±2 * cell_size`.
    BicubicHq,
    /// Verified against tests 65–81: 4-tap D3D11 MSAA bilinear average.
    MultisampleBilinear,
    /// Unverified: 4×4 Catmull-Rom interpolation at the cell center.
    Bicubic,
    /// Unverified: 2×2 bilinear interpolation at the cell center.
    Bilinear,
    /// Unverified: nearest source pixel to the cell center.
    Nearest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScaleUp {
    /// Unverified: 4×4 Catmull-Rom interpolation between cell centers.
    Bicubic,
    /// Unverified: 2×2 bilinear interpolation between cell centers.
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
        ScaleDown::Anisotropic => (
            math::floor(s_start_min) as i32,
            (math::ceil(s_start_max + cs) as i32 - 1).max(math::floor(s_start_min) as i32),
        ),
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
        })
    }

    /// Reads premultiplied linear-light pixel at `(sx, sy)` with edge clamping
    /// inside the fetched document bounds.
    fn get_clamped(&self, sx: i32, sy: i32) -> [f64; 4] {
        let cx = (sx - self.x0).clamp(0, self.w as i32 - 1) as usize;
        let cy = (sy - self.y0).clamp(0, self.h as i32 - 1) as usize;
        self.pixels[cy * self.w + cx]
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
                let ix0 = math::floor(xs) as i32;
                let ix1 = (math::ceil(xs + cs) as i32 - 1).max(ix0);
                let iy0 = math::floor(ys) as i32;
                let iy1 = (math::ceil(ys + cs) as i32 - 1).max(iy0);

                let mut acc = [0.0_f64; 4];
                let mut total_w = 0.0_f64;
                for sy in iy0..=iy1 {
                    let y_lo = ys.max(f64::from(sy));
                    let y_hi = (ys + cs).min(f64::from(sy + 1));
                    let wy = (y_hi - y_lo).max(0.0);
                    if wy == 0.0 {
                        continue;
                    }
                    for sx in ix0..=ix1 {
                        let x_lo = xs.max(f64::from(sx));
                        let x_hi = (xs + cs).min(f64::from(sx + 1));
                        let wx = (x_hi - x_lo).max(0.0);
                        if wx == 0.0 {
                            continue;
                        }
                        let w = wx * wy;
                        let p = self.get_clamped(sx, sy);
                        acc[0] += p[0] * w;
                        acc[1] += p[1] * w;
                        acc[2] += p[2] * w;
                        acc[3] += p[3] * w;
                        total_w += w;
                    }
                }
                if total_w > 0.0 {
                    [
                        acc[0] / total_w,
                        acc[1] / total_w,
                        acc[2] / total_w,
                        acc[3] / total_w,
                    ]
                } else {
                    self.get_clamped(ix0, iy0)
                }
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
        let linear_src = LinearSource::from_tile_view(src, sx_min, sx_max, sy_min, sy_max, &lut)?;

        let cell_w = (kx_max - kx_min + 1) as usize;
        let cell_h = (ky_max - ky_min + 1) as usize;
        let mut cells = Vec::with_capacity(cell_w * cell_h);
        for ky in ky_min..=ky_max {
            let ys = cy_center + (f64::from(ky) - cy_center) * cs;
            for kx in kx_min..=kx_max {
                let xs = cx_center + (f64::from(kx) - cx_center) * cs;
                cells.push(linear_src.eval_cell(xs, ys, cs, down));
            }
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

                let a = acc[3].clamp(0.0, 1.0);
                let out_a = math::round(a * 255.0) as u8;
                let rgb = if a > 1e-12 {
                    [
                        linear_to_srgb_u8((acc[0] / a).clamp(0.0, 1.0)),
                        linear_to_srgb_u8((acc[1] / a).clamp(0.0, 1.0)),
                        linear_to_srgb_u8((acc[2] / a).clamp(0.0, 1.0)),
                    ]
                } else {
                    [0, 0, 0]
                };
                dst.set_rgba8(x, y, [rgb[0], rgb[1], rgb[2], out_a]);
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
