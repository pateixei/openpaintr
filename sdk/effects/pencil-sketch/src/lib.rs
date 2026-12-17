//! Pencil Sketch: a blurred, inverted copy of the gray value color-dodged over
//! the gray itself (Paint.NET 5.2 references 551–560).
//!
//! Fitted to the references: the gray value, g = 0.299·R + 0.587·G + 0.114·B,
//! is blurred by a Gaussian with `σ = Tip size / 2` (border mirrored), Range
//! acts as the Brightness / Contrast adjustment does with brightness = Range
//! and contrast = −Range on the blurred gray, a small lift, 0.0089·(1 − bp),
//! matches Paint.NET's ramp, and the inverted, adjusted gray is composited
//! over the gray with the Color Dodge blend, each plane carrying its own
//! alpha: color `cb / (1 − ct)` where both are opaque, alpha `a + b − a·b`.
//! Means are 0–0.3 levels, except reference 559, at Range 20, with 1.2.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct PencilSketch;

fn finite_or(value: f32, default: f64) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        default
    }
}

/// The Gaussian's σ: `tip_size / 2`, with tip_size from 1 to 20 (default 2).
fn sigma(params: &Params) -> f64 {
    finite_or(params.f32_or("tip_size", 2.0), 2.0).clamp(1.0, 20.0) / 2.0
}

/// The Range, from −20 to 20 (default 0).
fn range(params: &Params) -> f64 {
    finite_or(params.f32_or("range", 0.0), 0.0).clamp(-20.0, 20.0)
}

fn halo(sigma: f64) -> u32 {
    math::ceil(3.0 * sigma) as u32
}

/// Normalized Gaussian weights from `−halo` to `halo`.
fn kernel(sigma: f64) -> Vec<f64> {
    let h = halo(sigma) as i32;
    let weights: Vec<f64> = (-h..=h)
        .map(|i| {
            let x = f64::from(i);
            math::exp(-(x * x) / (2.0 * sigma * sigma))
        })
        .collect();
    let sum: f64 = weights.iter().sum();
    weights.iter().map(|w| w / sum).collect()
}

/// Paint.NET's Brightness / Contrast on one gray level, with a fractional
/// brightness and contrast: brightness = `range`, contrast = −`range`.
fn brightness_contrast_f(gray: f64, range: f64) -> f64 {
    let l = gray;
    let contrast = -range;
    if contrast >= 100.0 {
        return if math::round(l) + range < 128.0 {
            0.0
        } else {
            255.0
        };
    }
    let stretched = if contrast > 0.0 {
        (l + range - 127.5) * (100.0 / (100.0 - contrast)) + 127.5
    } else {
        (l - 127.5) * ((contrast + 100.0) / 100.0) + 127.5 + range
    };
    let shift = math::ceil(stretched - l - 0.5);
    (l + shift).clamp(0.0, 255.0)
}

/// One output pixel from the source gray `g`, its alpha `a`, the blurred gray
/// `bl`, the blurred alpha `at`, and the Range: Range on the blurred gray,
/// a lift, the inversion, and the Color Dodge composite, straight and
/// rounded to 8 bits.
fn sketch_pixel(g: f64, a: f64, bl: f64, at: f64, range: f64) -> [u8; 4] {
    // `l` stays fractional: Paint.NET computes the blurred gray in floating
    // point, and rounding it to a whole level here adds ±1-level noise that
    // the Color Dodge division amplifies (references 551–556).
    let l = bl * 255.0;
    let bp = brightness_contrast_f(l, range) / 255.0;
    let bp = bp + 0.0089 * (1.0 - bp);
    let ct = 1.0 - bp;
    let dodge = if ct >= 1.0 {
        1.0
    } else {
        (g / (1.0 - ct)).min(1.0)
    };
    let ao = at + a - at * a;
    let co = at * (1.0 - a) * ct + a * (1.0 - at) * g + at * a * dodge;
    let color = if ao > 0.0 { co / ao } else { 0.0 };
    let v = math::round(color * 255.0).clamp(0.0, 255.0) as u8;
    [v, v, v, math::round(ao * 255.0).clamp(0.0, 255.0) as u8]
}

impl EffectPlugin for PencilSketch {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            halo(sigma(params)),
            BorderMode::Mirror,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn render_tile(
        &self,
        _ctx: &OperationContext,
        params: &Params,
        _reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        let sigma = sigma(params);
        let h = halo(sigma) as i32;
        let weights = kernel(sigma);
        let range = range(params);
        let (out_w, out_h) = (dst.width() as i32, dst.height() as i32);
        // Horizontal pass over the rows the vertical pass needs, on the
        // planes P = g·a and A = a.
        let rows = (out_h + 2 * h) as usize;
        let mut horizontal = vec![[0.0_f64; 2]; rows * out_w as usize];
        for (ri, y) in (-h..out_h + h).enumerate() {
            for x in 0..out_w {
                let mut acc = [0.0; 2];
                for (k, w) in weights.iter().enumerate() {
                    let [r, g, b, a] = src.rgba8(x + k as i32 - h, y);
                    let alpha = f64::from(a) / 255.0;
                    let gray = (0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b))
                        / 255.0;
                    acc[0] += w * gray * alpha;
                    acc[1] += w * alpha;
                }
                horizontal[ri * out_w as usize + x as usize] = acc;
            }
        }
        for y in 0..out_h {
            for x in 0..out_w {
                let mut acc = [0.0; 2];
                for (k, w) in weights.iter().enumerate() {
                    let px = horizontal[(y as usize + k) * out_w as usize + x as usize];
                    for c in 0..2 {
                        acc[c] += w * px[c];
                    }
                }
                let at = acc[1];
                let bl = if at > 0.0 { acc[0] / at } else { 0.0 };
                let [r, g, b, a] = src.rgba8(x, y);
                let gray =
                    (0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b)) / 255.0;
                let alpha = f64::from(a) / 255.0;
                dst.set_rgba8(x as u32, y as u32, sketch_pixel(gray, alpha, bl, at, range));
            }
        }
        Ok(())
    }
}

export_effect!(PencilSketch);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("pencil-sketch", true)
            .float("tip_size", "param.tip_size", 1.0, 20.0, 2.0)
            .float("range", "param.range", -20.0, 20.0, 0.0)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn flat_area_turns_nearly_white() {
        let g = 128.0 / 255.0;
        let out = sketch_pixel(g, 1.0, g, 1.0, 0.0);
        let expected = 255.0 * g / (g + 0.0089 * (1.0 - g));
        assert!(
            (f64::from(out[0]) - math::round(expected)).abs() <= 1.0,
            "expected about {expected}, got {}",
            out[0]
        );
        assert_eq!(out[3], 255);
    }

    #[test]
    fn black_stays_black() {
        assert_eq!(sketch_pixel(0.0, 1.0, 0.0, 1.0, 0.0), [0, 0, 0, 255]);
    }

    #[test]
    fn transparent_pixel_stays_transparent() {
        assert_eq!(sketch_pixel(0.5, 0.0, 0.5, 0.0, 0.0), [0, 0, 0, 0]);
    }

    #[test]
    fn range_is_identity_at_zero() {
        for l in [0.0, 1.0, 64.0, 127.5, 128.0, 200.0, 254.0, 255.0] {
            assert_eq!(brightness_contrast_f(l, 0.0), l);
        }
    }

    fn json_object_keys(text: &str) -> Vec<String> {
        let mut keys: Vec<String> = text
            .lines()
            .filter_map(|line| {
                let after_quote = line.trim().strip_prefix('"')?;
                let (key, _) = after_quote.split_once("\":")?;
                Some(key.to_owned())
            })
            .collect();
        keys.sort();
        keys
    }

    #[test]
    fn i18n_catalogs_have_matching_keys() {
        let expected_keys = ["menu.pencil_sketch", "param.range", "param.tip_size"];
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
            assert_eq!(
                json_object_keys(text),
                expected_keys,
                "catalog {lang} has mismatched keys"
            );
        }
    }
}
