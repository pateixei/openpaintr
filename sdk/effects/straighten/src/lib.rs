//! Straighten: counter-clockwise rotation about the image center, zoomed to
//! fill the canvas (`|cos θ| + max(W/H, H/W) * |sin θ|`) so no empty corners
//! appear, using linear-light premultiplied Catmull-Rom (`a = -0.5`) bicubic
//! sampling with transparent border and unclamped alpha un-premultiplication.
//!
//! Verified against Paint.NET 5.2 references (tests 127, 128, 130, 131, 133,
//! 134) for `Bicubic` sampling. `Bilinear` and `Nearest Neighbor` sampling
//! modes have no Paint.NET reference fixture yet and are unverified.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, SourceRect,
    TileMut, TileRegion, TileView, Value, export_effect, math,
};

#[derive(Default)]
pub struct Straighten;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sampling {
    /// Verified against tests 127, 128, 130, 131, 133, 134.
    Bicubic,
    /// Unverified: 2x2 bilinear interpolation in linear-light premultiplied alpha.
    Bilinear,
    /// Unverified: nearest source pixel lookup.
    NearestNeighbor,
}

fn clamp_angle(raw: f32) -> f32 {
    if raw.is_finite() {
        raw.clamp(-45.0, 45.0)
    } else {
        0.0
    }
}

fn angle(params: &Params) -> f64 {
    f64::from(clamp_angle(params.f32_or("angle", 0.0)))
}

fn sampling(params: &Params) -> Sampling {
    match params.choice_or("sampling", 0) {
        1 => Sampling::Bilinear,
        2 => Sampling::NearestNeighbor,
        _ => Sampling::Bicubic,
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

struct Transform {
    cx: f64,
    cy: f64,
    cos: f64,
    sin: f64,
    inv_scale: f64,
}

impl Transform {
    fn new(doc_w: u32, doc_h: u32, angle_deg: f64) -> Self {
        let w = f64::from(doc_w);
        let h = f64::from(doc_h);
        let theta = angle_deg * core::f64::consts::PI / 180.0;
        let cos = math::cos(theta);
        let sin = math::sin(theta);
        let aspect = (w / h).max(h / w);
        let scale = math::fabs(cos) + math::fabs(sin) * aspect;
        Self {
            cx: w * 0.5,
            cy: h * 0.5,
            cos,
            sin,
            inv_scale: 1.0 / scale,
        }
    }

    /// Maps output pixel center `(doc_x + 0.5, doc_y + 0.5)` to source space `(fx, fy)`.
    fn map(&self, doc_x: u32, doc_y: u32) -> (f64, f64) {
        let dx = (f64::from(doc_x) + 0.5 - self.cx) * self.inv_scale;
        let dy = (f64::from(doc_y) + 0.5 - self.cy) * self.inv_scale;
        (
            self.cx + dx * self.cos - dy * self.sin,
            self.cy + dx * self.sin + dy * self.cos,
        )
    }
}

/// Computes the clamped document source bounds `(sx_min, sx_max, sy_min, sy_max)`
/// needed to render `out_x..out_x + out_w` x `out_y..out_y + out_h`, or `None`
/// if no document pixel lies inside the footprint.
fn source_bounds(
    tf: &Transform,
    out_origin: (u32, u32),
    out_size: (u32, u32),
    doc_size: (u32, u32),
    mode: Sampling,
) -> Option<(i32, i32, i32, i32)> {
    let (out_x, out_y) = out_origin;
    let (out_w, out_h) = out_size;
    let (doc_w, doc_h) = doc_size;
    if out_w == 0 || out_h == 0 || doc_w == 0 || doc_h == 0 {
        return None;
    }
    let x1 = out_x + out_w - 1;
    let y1 = out_y + out_h - 1;
    let corners = [
        tf.map(out_x, out_y),
        tf.map(x1, out_y),
        tf.map(out_x, y1),
        tf.map(x1, y1),
    ];
    let mut fx_min = corners[0].0;
    let mut fx_max = corners[0].0;
    let mut fy_min = corners[0].1;
    let mut fy_max = corners[0].1;
    for &(fx, fy) in &corners[1..] {
        fx_min = fx_min.min(fx);
        fx_max = fx_max.max(fx);
        fy_min = fy_min.min(fy);
        fy_max = fy_max.max(fy);
    }

    // Include 1px margin for floating-point corner vs interior differences.
    let (raw_x_min, raw_x_max, raw_y_min, raw_y_max) = match mode {
        Sampling::Bicubic => (
            math::floor(fx_min - 0.5) as i32 - 2,
            math::floor(fx_max - 0.5) as i32 + 3,
            math::floor(fy_min - 0.5) as i32 - 2,
            math::floor(fy_max - 0.5) as i32 + 3,
        ),
        Sampling::Bilinear => (
            math::floor(fx_min - 0.5) as i32 - 1,
            math::floor(fx_max - 0.5) as i32 + 2,
            math::floor(fy_min - 0.5) as i32 - 1,
            math::floor(fy_max - 0.5) as i32 + 2,
        ),
        Sampling::NearestNeighbor => (
            math::floor(fx_min) as i32 - 1,
            math::floor(fx_max) as i32 + 1,
            math::floor(fy_min) as i32 - 1,
            math::floor(fy_max) as i32 + 1,
        ),
    };

    let sx_min = raw_x_min.max(0);
    let sx_max = raw_x_max.min(doc_w as i32 - 1);
    let sy_min = raw_y_min.max(0);
    let sy_max = raw_y_max.min(doc_h as i32 - 1);
    if sx_min > sx_max || sy_min > sy_max {
        None
    } else {
        Some((sx_min, sx_max, sy_min, sy_max))
    }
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

    fn get_transparent(&self, sx: i32, sy: i32) -> [f64; 4] {
        let lx = sx - self.x0;
        let ly = sy - self.y0;
        if lx < 0 || ly < 0 || lx >= self.w as i32 || ly >= self.h as i32 {
            [0.0; 4]
        } else {
            self.pixels[ly as usize * self.w + lx as usize]
        }
    }

    fn sample_bilinear(&self, fx: f64, fy: f64) -> [f64; 4] {
        let ux = fx - 0.5;
        let uy = fy - 0.5;
        let ix = math::floor(ux) as i32;
        let iy = math::floor(uy) as i32;
        let tx = ux - f64::from(ix);
        let ty = uy - f64::from(iy);

        let p00 = self.get_transparent(ix, iy);
        let p10 = self.get_transparent(ix + 1, iy);
        let p01 = self.get_transparent(ix, iy + 1);
        let p11 = self.get_transparent(ix + 1, iy + 1);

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
                let p = self.get_transparent(ix + dx as i32 - 1, sy);
                acc[0] += p[0] * w;
                acc[1] += p[1] * w;
                acc[2] += p[2] * w;
                acc[3] += p[3] * w;
            }
        }
        acc
    }
}

impl EffectPlugin for Straighten {
    fn validate_params(
        &self,
        _ctx: &OperationContext,
        mut params: Params,
    ) -> Result<Params, String> {
        if let Some(Value::Float32(raw)) = params.get("angle").cloned() {
            params.set("angle", Value::Float32(clamp_angle(raw)));
        }
        Ok(params)
    }

    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            0,
            BorderMode::Transparent,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn source_regions(
        &self,
        ctx: &OperationContext,
        params: &Params,
        region: &TileRegion,
    ) -> Result<Vec<SourceRect>, String> {
        let ang = angle(params);
        if ang == 0.0 || region.width == 0 || region.height == 0 {
            return Ok(Vec::new());
        }
        let tf = Transform::new(ctx.doc_width, ctx.doc_height, ang);
        let mode = sampling(params);
        let Some((sx_min, sx_max, sy_min, sy_max)) = source_bounds(
            &tf,
            (region.x, region.y),
            (region.width, region.height),
            (ctx.doc_width, ctx.doc_height),
            mode,
        ) else {
            return Ok(Vec::new());
        };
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
        if dst.width() == 0 || dst.height() == 0 {
            return Ok(());
        }
        let ang = angle(params);
        if ang == 0.0 {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    dst.set_rgba8(x, y, src.rgba8(x as i32, y as i32));
                }
            }
            return Ok(());
        }

        let tf = Transform::new(ctx.doc_width, ctx.doc_height, ang);
        let mode = sampling(params);

        if mode == Sampling::NearestNeighbor {
            let doc_w = ctx.doc_width as i32;
            let doc_h = ctx.doc_height as i32;
            for y in 0..dst.height() {
                let doc_y = dst.origin_y() + y;
                for x in 0..dst.width() {
                    let doc_x = dst.origin_x() + x;
                    let (fx, fy) = tf.map(doc_x, doc_y);
                    let ix = math::floor(fx) as i32;
                    let iy = math::floor(fy) as i32;
                    let px = if ix >= 0 && ix < doc_w && iy >= 0 && iy < doc_h {
                        src.source(ix, iy)
                            .ok_or_else(|| format!("missing declared source pixel ({ix}, {iy})"))?
                    } else {
                        [0, 0, 0, 0]
                    };
                    dst.set_rgba8(x, y, px);
                }
            }
            return Ok(());
        }

        let Some((sx_min, sx_max, sy_min, sy_max)) = source_bounds(
            &tf,
            (dst.origin_x(), dst.origin_y()),
            (dst.width(), dst.height()),
            (ctx.doc_width, ctx.doc_height),
            mode,
        ) else {
            return Ok(());
        };

        let lut = srgb_to_linear_table();
        let linear_src = LinearSource::from_tile_view(src, sx_min, sx_max, sy_min, sy_max, &lut)?;

        for y in 0..dst.height() {
            let doc_y = dst.origin_y() + y;
            for x in 0..dst.width() {
                let doc_x = dst.origin_x() + x;
                let (fx, fy) = tf.map(doc_x, doc_y);
                let acc = match mode {
                    Sampling::Bicubic => linear_src.sample_bicubic(fx, fy),
                    Sampling::Bilinear => linear_src.sample_bilinear(fx, fy),
                    Sampling::NearestNeighbor => unreachable!(),
                };
                let ac = acc[3].clamp(0.0, 1.0);
                let out_a = math::round(ac * 255.0) as u8;
                let rgb = if ac > 1e-12 {
                    // Un-premultiply by unclamped `acc[3]` so negative Catmull-Rom
                    // alpha lobes do not brighten edge RGB.
                    let denom = acc[3];
                    [
                        linear_to_srgb_u8(acc[0] / denom),
                        linear_to_srgb_u8(acc[1] / denom),
                        linear_to_srgb_u8(acc[2] / denom),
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

export_effect!(Straighten);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("straighten", true)
            .float("angle", "param.angle", -45.0, 45.0, 0.0)
            .choice(
                "sampling",
                "param.sampling",
                0,
                &[
                    "option.bicubic",
                    "option.bilinear",
                    "option.nearest_neighbor",
                ],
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
    fn catmull_rom_partition_of_unity() {
        for step in 0..=10 {
            let t = f64::from(step) / 10.0;
            let sum =
                catmull_rom(t + 1.0) + catmull_rom(t) + catmull_rom(t - 1.0) + catmull_rom(t - 2.0);
            assert!((sum - 1.0).abs() <= 1e-12, "sum={sum} at t={t}");
        }
    }

    #[test]
    fn fill_scale_contains_corners() {
        for (w, h) in [(128_u32, 128_u32), (600, 300), (200, 500)] {
            for deg in [-45.0, -12.5, 5.0, 45.0] {
                let tf = Transform::new(w, h, deg);
                for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
                    let (fx, fy) = tf.map(x, y);
                    assert!(
                        fx >= -1e-9 && fx <= f64::from(w) + 1e-9,
                        "fx={fx} out of [0, {w}] at ({x},{y}) deg={deg}"
                    );
                    assert!(
                        fy >= -1e-9 && fy <= f64::from(h) + 1e-9,
                        "fy={fy} out of [0, {h}] at ({x},{y}) deg={deg}"
                    );
                }
            }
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
            "menu.straighten",
            "option.bicubic",
            "option.bilinear",
            "option.nearest_neighbor",
            "param.angle",
            "param.sampling",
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
