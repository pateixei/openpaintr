//! Sharpen: luminance unsharp mask with a 5-tap separable Gaussian kernel
//! and soft ramp threshold, matching Paint.NET 5.2 / Direct2D Sharpen.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct Sharpen;

const KERNEL_HALF: usize = 2;
const SHARPEN_SIGMA: f64 = 0.6645;
const LUMA_R: f64 = 0.299;
const LUMA_G: f64 = 0.587;
const LUMA_B: f64 = 0.114;

/// The `amount` parameter, clamped to `[0.0, 10.0]`.
fn amount(params: &Params) -> f64 {
    let raw = params.f32_or("amount", 2.0);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 10.0))
    } else {
        2.0
    }
}

/// The `threshold` parameter, clamped to `[0.0, 1.0]`.
fn threshold(params: &Params) -> f64 {
    let raw = params.f32_or("threshold", 0.0);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 1.0))
    } else {
        0.0
    }
}

/// Normalized 5-tap 1D Gaussian weights for `-2..=2` at `SHARPEN_SIGMA`.
fn gaussian_kernel_5() -> [f64; 5] {
    let two_sigma_sq = 2.0 * SHARPEN_SIGMA * SHARPEN_SIGMA;
    let mut weights = [0.0_f64; 5];
    let mut sum = 0.0;
    for (idx, offset) in (-2_i32..=2).enumerate() {
        let d = f64::from(offset);
        let w = math::exp(-(d * d) / two_sigma_sq);
        weights[idx] = w;
        sum += w;
    }
    for w in &mut weights {
        *w /= sum;
    }
    weights
}

/// Normalized sRGB Rec.601 luminance in `0.0..=1.0`, zero when `a == 0`.
fn pixel_luma(rgba: [u8; 4]) -> f64 {
    let [r, g, b, a] = rgba;
    if a == 0 {
        0.0
    } else {
        (LUMA_R * f64::from(r) + LUMA_G * f64::from(g) + LUMA_B * f64::from(b)) / 255.0
    }
}

impl EffectPlugin for Sharpen {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        let halo = if amount(params) <= 0.0 {
            0
        } else {
            KERNEL_HALF as u32
        };
        Ok(RenderPlan::cpu_tiles(
            halo,
            BorderMode::Clamp,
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
        let amount = amount(params);
        let threshold = threshold(params);

        let out_w = dst.width() as usize;
        let out_h = dst.height() as usize;

        if amount <= 0.0 {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    dst.set_rgba8(x, y, src.rgba8(x as i32, y as i32));
                }
            }
            return Ok(());
        }

        let weights = gaussian_kernel_5();
        let h_i32 = KERNEL_HALF as i32;
        let in_w = out_w + 2 * KERNEL_HALF;
        let in_h = out_h + 2 * KERNEL_HALF;

        // Horizontal blur of normalized Rec.601 luminance over all input rows.
        let mut row_luma = vec![0.0_f64; in_w];
        let mut horiz = vec![0.0_f64; out_w * in_h];
        for row_idx in 0..in_h {
            let sy = row_idx as i32 - h_i32;
            for (col_idx, slot) in row_luma.iter_mut().enumerate() {
                let sx = col_idx as i32 - h_i32;
                *slot = pixel_luma(src.rgba8(sx, sy));
            }
            let horiz_row = &mut horiz[row_idx * out_w..(row_idx + 1) * out_w];
            for (x, out_val) in horiz_row.iter_mut().enumerate() {
                let mut acc = 0.0_f64;
                for (k, &w) in weights.iter().enumerate() {
                    acc += row_luma[x + k] * w;
                }
                *out_val = acc;
            }
        }

        // Vertical blur and luminance high-pass sharpen with soft ramp threshold.
        for y in 0..out_h {
            for x in 0..out_w {
                let px = src.rgba8(x as i32, y as i32);
                let [r, g, b, a] = px;
                if a == 0 {
                    dst.set_rgba8(x as u32, y as u32, [0, 0, 0, 0]);
                    continue;
                }
                let mut blurred = 0.0_f64;
                for (k, &w) in weights.iter().enumerate() {
                    blurred += horiz[(y + k) * out_w + x] * w;
                }
                let hp = pixel_luma(px) - blurred;
                let gain = if threshold > 0.0 {
                    (math::fabs(hp) / threshold).min(1.0)
                } else {
                    1.0
                };
                let delta = amount * hp * gain * 255.0;
                let out_r = math::round((f64::from(r) + delta).clamp(0.0, 255.0)) as u8;
                let out_g = math::round((f64::from(g) + delta).clamp(0.0, 255.0)) as u8;
                let out_b = math::round((f64::from(b) + delta).clamp(0.0, 255.0)) as u8;
                dst.set_rgba8(x as u32, y as u32, [out_r, out_g, out_b, a]);
            }
        }

        Ok(())
    }
}

export_effect!(Sharpen);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("sharpen", true)
            .float("amount", "param.amount", 0.0, 10.0, 2.0)
            .float("threshold", "param.threshold", 0.0, 1.0, 0.0)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn kernel_properties() {
        let weights = gaussian_kernel_5();
        assert_eq!(weights.len(), 5);
        let sum: f64 = weights.iter().sum();
        assert!((sum - 1.0).abs() <= 1e-12, "kernel sum {sum} != 1.0");
        for i in 0..weights.len() {
            assert!(weights[i] > 0.0);
            assert_eq!(weights[i], weights[weights.len() - 1 - i]);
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
        let expected_keys = ["menu.sharpen", "param.amount", "param.threshold"];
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
