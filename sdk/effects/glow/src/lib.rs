//! Glow: a blurred, brightened copy screened over the image (Paint.NET 5.2
//! references 525–537).
//!
//! Fitted to the references, as in Paint.NET 3.36's Glow: the image is blurred
//! by a Gaussian with `σ = Radius / 2` in premultiplied sRGB (border mirrored),
//! the blur takes Brightness and Contrast as the Brightness / Contrast
//! adjustment does, and the result is composited over the original with the
//! Screen blend: color `1 − (1 − a)(1 − b)` where both are opaque, alpha
//! `a + b − a·b`. Means are at most 0.77 levels, except 1.82 (528) and 1.14
//! at Radius 20 (530).

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct Glow;

fn finite_or(value: f32, default: f64) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        default
    }
}

/// The Gaussian's σ: `Radius / 2`, with Radius from 1 to 20 (default 6).
fn sigma(params: &Params) -> f64 {
    finite_or(params.f32_or("radius", 6.0), 6.0).clamp(1.0, 20.0) / 2.0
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

/// Paint.NET's Brightness / Contrast on one straight color: one shift for the
/// three channels from the Rec. 601 luma, ties rounded down.
fn brightness_contrast(rgb: [f64; 3], brightness: i32, contrast: i32) -> [f64; 3] {
    let l = 0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2];
    if contrast >= 100 {
        let v = if math::round(l) as i32 + brightness < 128 {
            0.0
        } else {
            255.0
        };
        return [v; 3];
    }
    let b = f64::from(brightness);
    let stretched = if contrast > 0 {
        (l + b - 127.5) * (100.0 / f64::from(100 - contrast)) + 127.5
    } else {
        (l - 127.5) * (f64::from(contrast + 100) / 100.0) + 127.5 + b
    };
    let shift = math::ceil(stretched - l - 0.5);
    rgb.map(|c| (c + shift).clamp(0.0, 255.0))
}

impl EffectPlugin for Glow {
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
        let brightness = params.i32_or("brightness", 10).clamp(-100, 100);
        let contrast = params.i32_or("contrast", 10).clamp(-100, 100);
        let (out_w, out_h) = (dst.width() as i32, dst.height() as i32);
        // Horizontal pass over the rows the vertical pass needs, premultiplied.
        let rows = (out_h + 2 * h) as usize;
        let mut horizontal = vec![[0.0_f64; 4]; rows * out_w as usize];
        for (ri, y) in (-h..out_h + h).enumerate() {
            for x in 0..out_w {
                let mut acc = [0.0; 4];
                for (k, w) in weights.iter().enumerate() {
                    let [r, g, b, a] = src.rgba8(x + k as i32 - h, y);
                    let alpha = f64::from(a) / 255.0;
                    acc[0] += w * f64::from(r) * alpha;
                    acc[1] += w * f64::from(g) * alpha;
                    acc[2] += w * f64::from(b) * alpha;
                    acc[3] += w * alpha;
                }
                horizontal[ri * out_w as usize + x as usize] = acc;
            }
        }
        for y in 0..out_h {
            for x in 0..out_w {
                let mut acc = [0.0; 4];
                for (k, w) in weights.iter().enumerate() {
                    let px = horizontal[(y as usize + k) * out_w as usize + x as usize];
                    for c in 0..4 {
                        acc[c] += w * px[c];
                    }
                }
                // The blur, straight and rounded to 8 bits, then adjusted.
                let top_alpha = math::round(acc[3] * 255.0).clamp(0.0, 255.0) / 255.0;
                let top = if acc[3] > 0.0 {
                    let straight =
                        [0, 1, 2].map(|c| math::round(acc[c] / acc[3]).clamp(0.0, 255.0));
                    brightness_contrast(straight, brightness, contrast)
                } else {
                    [0.0; 3]
                };
                let [r, g, b, a] = src.rgba8(x, y);
                let bottom = [f64::from(r), f64::from(g), f64::from(b)];
                let bottom_alpha = f64::from(a) / 255.0;
                let alpha = bottom_alpha + top_alpha - bottom_alpha * top_alpha;
                let out = if alpha <= 0.0 {
                    [0, 0, 0, 0]
                } else {
                    let channel = |c: usize| {
                        let (lo, hi) = (bottom[c] / 255.0, top[c] / 255.0);
                        let screen = 1.0 - (1.0 - lo) * (1.0 - hi);
                        let y = bottom_alpha * (1.0 - top_alpha) * lo
                            + top_alpha * (1.0 - bottom_alpha) * hi
                            + bottom_alpha * top_alpha * screen;
                        math::round(y / alpha * 255.0).clamp(0.0, 255.0) as u8
                    };
                    [
                        channel(0),
                        channel(1),
                        channel(2),
                        math::round(alpha * 255.0).clamp(0.0, 255.0) as u8,
                    ]
                };
                dst.set_rgba8(x as u32, y as u32, out);
            }
        }
        Ok(())
    }
}

export_effect!(Glow);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("glow", true)
            .float("radius", "param.radius", 1.0, 20.0, 6.0)
            .int("brightness", "param.brightness", -100, 100, 10)
            .int("contrast", "param.contrast", -100, 100, 10)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn neutral_adjustment_keeps_the_color() {
        assert_eq!(
            brightness_contrast([10.0, 128.0, 250.0], 0, 0),
            [10.0, 128.0, 250.0]
        );
        assert_eq!(brightness_contrast([200.0; 3], 0, 100), [255.0; 3]);
        let k = kernel(3.0);
        assert!((k.iter().sum::<f64>() - 1.0).abs() < 1e-12);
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
        let expected_keys = [
            "menu.glow",
            "param.brightness",
            "param.contrast",
            "param.radius",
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
            assert_eq!(
                json_object_keys(text),
                expected_keys,
                "catalog {lang} has mismatched keys"
            );
        }
    }
}
