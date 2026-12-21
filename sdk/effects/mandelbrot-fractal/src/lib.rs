//! Mandelbrot Fractal: the Mandelbrot set viewed at a zoom of
//! `1 + 20·Zoom` around (−0.7, −0.29). The document point `(u', v')`,
//! rotated by Angle around the centre, maps to `c = (u'/Z − 0.7) +
//! i·(v'/Z − 0.29)` with `Z = 1 + 20·Zoom`. The smooth iteration count
//! `m = n − ln|z|²/ln 10⁵` gives the bands `c − 768`, `c − 512`, `c − 256`
//! and the alpha `c = 64 + Factor·m`, all clamped to 0..255; Invert colors
//! flips the three bands per sample. Each pixel supersamples `Quality²`
//! samples at the pixel centre and takes their floored mean.
//!
//! Paint.NET 5.2 references 593–616 and 1113–1117 match about 50–72% of
//! pixels exactly; the rest are chaotic pixels on the set's boundary.
//!
//! Blending is in linear light. Multiply, Screen, Overlay, Difference,
//! Additive and Xor (Composite) are checked against references 587–592 and
//! 611–616. The other modes follow the W3C and Direct2D definitions,
//! unverified.

use openpdnr_plugin_sdk::blend;

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct MandelbrotFractal;

/// The clamped parameters of one render.
#[derive(Clone, Copy)]
struct Settings {
    factor: f64,
    zoom: f64,
    angle: f64,
    quality: i32,
    invert: bool,
}

fn finite_or(value: f32, default: f64) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        default
    }
}

/// The `factor` parameter, 1 to 10 (default 1).
fn factor(params: &Params) -> f64 {
    finite_or(params.f32_or("factor", 1.0), 1.0).clamp(1.0, 10.0)
}

/// The `zoom` parameter, 0 to 100 (default 10).
fn zoom(params: &Params) -> f64 {
    finite_or(params.f32_or("zoom", 10.0), 10.0).clamp(0.0, 100.0)
}

/// The `angle` parameter in degrees, −180 to 180 (default 0).
fn angle(params: &Params) -> f64 {
    finite_or(params.f32_or("angle", 0.0), 0.0).clamp(-180.0, 180.0)
}

/// The `quality` parameter, 1 to 8 samples per pixel side (default 1).
fn quality(params: &Params) -> i32 {
    params.i32_or("quality", 1).clamp(1, 8)
}

/// The `blend_mode` choice index (default 2, Overwrite).
fn blend_mode(params: &Params) -> u32 {
    params.choice_or("blend_mode", 2)
}

/// The settings of one render, from the parameters.
fn settings(params: &Params) -> Settings {
    Settings {
        factor: factor(params),
        zoom: zoom(params),
        angle: angle(params),
        quality: quality(params),
        invert: params.bool_or("invert_colors", false),
    }
}

/// A value clamped to 0..255.
fn clamp255(value: f64) -> f64 {
    value.clamp(0.0, 255.0)
}

/// One fractal sample at the document point `(px, py)`, as straight RGBA in
/// 0..255: the smooth count `m` gives `c = 64 + Factor·m`, and the channels
/// are the bands `c − 768`, `c − 512`, `c − 256` and `c`, clamped. Invert
/// colors flips the three bands, not the alpha.
fn sample(s: &Settings, px: f64, py: f64, w: f64, h: f64) -> [f64; 4] {
    let u = (2.0 * px - w) / h;
    let v = (2.0 * py - h) / h;
    // Rotate the sample around the document's centre by the angle.
    let r = math::hypot(u, v);
    let theta = math::atan2(v, u) + s.angle * core::f64::consts::PI / 180.0;
    let up = r * math::cos(theta);
    let vp = r * math::sin(theta);
    // The view: zoom 1 + 20·Zoom around (−0.7, −0.29).
    let z = 1.0 + 20.0 * s.zoom;
    let cr = up / z - 0.7;
    let ci = vp / z - 0.29;
    let mut x = 0.0;
    let mut y = 0.0;
    let mut n = 0;
    while n < 1024 && x * x + y * y < 100000.0 {
        let next_x = x * x - y * y + cr;
        let next_y = 2.0 * x * y + ci;
        x = next_x;
        y = next_y;
        n += 1;
    }
    let m = f64::from(n) - math::log((x * x + y * y).max(1e-300)) / math::log(100000.0);
    let c = 64.0 + s.factor * m;
    let mut out = [
        clamp255(c - 768.0),
        clamp255(c - 512.0),
        clamp255(c - 256.0),
        clamp255(c),
    ];
    if s.invert {
        out[0] = 255.0 - out[0];
        out[1] = 255.0 - out[1];
        out[2] = 255.0 - out[2];
    }
    out
}

/// The fractal pixel F at the document position `(gx, gy)` of a `w × h`
/// document: the mean of `Quality²` samples at the offsets
/// `((a + 0.5)/q, (b + 0.5)/q)`, floored and clamped per channel.
fn fractal_pixel(s: &Settings, gx: i64, gy: i64, w: f64, h: f64) -> [u8; 4] {
    let q = s.quality;
    let mut acc = [0.0_f64; 4];
    let mut a = 0;
    while a < q {
        let mut b = 0;
        while b < q {
            let ox = (f64::from(a) + 0.5) / f64::from(q);
            let oy = (f64::from(b) + 0.5) / f64::from(q);
            let value = sample(s, gx as f64 + ox, gy as f64 + oy, w, h);
            for (total, channel) in acc.iter_mut().zip(value) {
                *total += channel;
            }
            b += 1;
        }
        a += 1;
    }
    let count = f64::from(q) * f64::from(q);
    let mut out = [0_u8; 4];
    for (channel, total) in out.iter_mut().zip(acc) {
        *channel = (total / count).floor().clamp(0.0, 255.0) as u8;
    }
    out
}

impl EffectPlugin for MandelbrotFractal {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            0,
            BorderMode::Clamp,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn render_tile(
        &self,
        ctx: &OperationContext,
        params: &Params,
        _reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        let s = settings(params);
        let mode = blend_mode(params);
        let w = f64::from(ctx.doc_width);
        let h = f64::from(ctx.doc_height);
        for y in 0..dst.height() {
            let gy = i64::from(dst.origin_y()) + i64::from(y);
            for x in 0..dst.width() {
                let gx = i64::from(dst.origin_x()) + i64::from(x);
                let f = fractal_pixel(&s, gx, gy, w, h);
                let out = blend::blend(mode, src.rgba8(x as i32, y as i32), f, gx, gy);
                dst.set_rgba8(x, y, out);
            }
        }
        Ok(())
    }
}

export_effect!(MandelbrotFractal);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    const BLEND_OPTIONS: [&str; 46] = [
        "option.blend_over",
        "option.blend_under",
        "option.blend_overwrite",
        "option.blend_multiply",
        "option.blend_screen",
        "option.blend_darken",
        "option.blend_lighten",
        "option.blend_dissolve",
        "option.blend_color_burn",
        "option.blend_linear_burn",
        "option.blend_darker_color",
        "option.blend_lighter_color",
        "option.blend_color_dodge",
        "option.blend_linear_dodge",
        "option.blend_overlay",
        "option.blend_soft_light",
        "option.blend_hard_light",
        "option.blend_vivid_light",
        "option.blend_linear_light",
        "option.blend_pin_light",
        "option.blend_hard_mix",
        "option.blend_difference",
        "option.blend_exclusion",
        "option.blend_hue",
        "option.blend_saturation",
        "option.blend_color",
        "option.blend_luminosity",
        "option.blend_subtract",
        "option.blend_division",
        "option.blend_additive",
        "option.blend_reflect",
        "option.blend_glow",
        "option.blend_negation",
        "option.blend_min",
        "option.blend_max",
        "option.blend_in",
        "option.blend_destination_in",
        "option.blend_out",
        "option.blend_destination_out",
        "option.blend_atop",
        "option.blend_destination_atop",
        "option.blend_plus",
        "option.blend_mask_invert",
        "option.blend_xor_8",
        "option.blend_xor_16",
        "option.blend_xor_composite",
    ];

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("mandelbrot-fractal", true)
            .float("factor", "param.factor", 1.0, 10.0, 1.0)
            .float("zoom", "param.zoom", 0.0, 100.0, 10.0)
            .angle("angle", "param.angle", 0.0)
            .int("quality", "param.quality", 1, 8, 1)
            .checkbox("invert_colors", "param.invert_colors", false)
            .choice("blend_mode", "param.blend_mode", 2, &BLEND_OPTIONS)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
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
            "menu.mandelbrot_fractal",
            "option.blend_additive",
            "option.blend_atop",
            "option.blend_color",
            "option.blend_color_burn",
            "option.blend_color_dodge",
            "option.blend_darken",
            "option.blend_darker_color",
            "option.blend_destination_atop",
            "option.blend_destination_in",
            "option.blend_destination_out",
            "option.blend_difference",
            "option.blend_dissolve",
            "option.blend_division",
            "option.blend_exclusion",
            "option.blend_glow",
            "option.blend_hard_light",
            "option.blend_hard_mix",
            "option.blend_hue",
            "option.blend_in",
            "option.blend_lighten",
            "option.blend_lighter_color",
            "option.blend_linear_burn",
            "option.blend_linear_dodge",
            "option.blend_linear_light",
            "option.blend_luminosity",
            "option.blend_mask_invert",
            "option.blend_max",
            "option.blend_min",
            "option.blend_multiply",
            "option.blend_negation",
            "option.blend_out",
            "option.blend_over",
            "option.blend_overlay",
            "option.blend_overwrite",
            "option.blend_pin_light",
            "option.blend_plus",
            "option.blend_reflect",
            "option.blend_saturation",
            "option.blend_screen",
            "option.blend_soft_light",
            "option.blend_subtract",
            "option.blend_under",
            "option.blend_vivid_light",
            "option.blend_xor_16",
            "option.blend_xor_8",
            "option.blend_xor_composite",
            "param.angle",
            "param.blend_mode",
            "param.factor",
            "param.invert_colors",
            "param.quality",
            "param.zoom",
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

    #[test]
    fn mandelbrot_far_pixel_is_dark_and_translucent() {
        // Paint.NET 5.2 reference 593: at the defaults (Factor 1, Zoom 10)
        // the pixel (0, 4) of the 256 × 256 view is dark and translucent,
        // and the formula reproduces it exactly.
        let s = Settings {
            factor: 1.0,
            zoom: 10.0,
            angle: 0.0,
            quality: 1,
            invert: false,
        };
        assert_eq!(fractal_pixel(&s, 0, 4, 256.0, 256.0), [0, 0, 0, 129]);
    }

    #[test]
    fn quality_one_samples_the_pixel_center() {
        // With Quality 1 the single sample is the pixel centre, offset
        // (0.5, 0.5), and the pixel is its floored value.
        let s = Settings {
            factor: 2.0,
            zoom: 25.0,
            angle: 30.0,
            quality: 1,
            invert: false,
        };
        let (w, h) = (300.0, 200.0);
        let got = fractal_pixel(&s, 37, 91, w, h);
        let expected = sample(&s, 37.5, 91.5, w, h).map(|c| c.floor().clamp(0.0, 255.0) as u8);
        assert_eq!(got, expected);
    }
}
