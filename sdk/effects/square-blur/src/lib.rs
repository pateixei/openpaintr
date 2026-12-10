//! Square Blur: separable linear-light box blur with premultiplied alpha
//! and Gamma Boost.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct SquareBlur;

/// The `radius` parameter, clamped to `[0.0, 300.0]`.
fn radius(params: &Params) -> f64 {
    let raw = params.f32_or("radius", 6.0);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 300.0))
    } else {
        6.0
    }
}

/// The `gamma_boost` parameter, clamped to `[-0.99, 2.0]`.
fn gamma_boost(params: &Params) -> f64 {
    let raw = params.f32_or("gamma_boost", 0.0);
    if raw.is_finite() {
        f64::from(raw.clamp(-0.99, 2.0))
    } else {
        0.0
    }
}

/// Half-width of the 1D box kernel: `0` when `radius <= 0.0`, otherwise `ceil(radius)`.
fn half_width(radius: f64) -> u32 {
    if radius <= 0.0 {
        0
    } else {
        math::ceil(radius) as u32
    }
}

/// Normalized 1D box kernel weights for `-h..=h`.
///
/// Interior taps carry weight `1.0`. When `radius` has a fractional part,
/// the two outermost taps `-h` and `+h` carry weight `radius - floor(radius)`.
/// All taps are normalized by their sum (`2.0 * radius + 1.0`).
fn box_kernel(radius: f64) -> Vec<f64> {
    let h = half_width(radius) as usize;
    if h == 0 {
        return vec![1.0];
    }
    let frac = radius - math::floor(radius);
    let edge_weight = if frac > 0.0 { frac } else { 1.0 };
    let mut weights = vec![1.0; 2 * h + 1];
    weights[0] = edge_weight;
    weights[2 * h] = edge_weight;
    let sum: f64 = weights.iter().sum();
    for w in &mut weights {
        *w /= sum;
    }
    weights
}

/// Builds the 256-entry sRGB-to-linear lookup table, applying `gamma_boost`
/// before premultiplication when non-zero.
fn srgb_to_linear_table(gamma_boost: f64) -> [f64; 256] {
    let mut table = [0.0; 256];
    let gamma_exp = 1.0 + gamma_boost;
    for (i, slot) in table.iter_mut().enumerate() {
        let c = (i as f64) / 255.0;
        let linear = if c <= 0.04045 {
            c / 12.92
        } else {
            math::pow((c + 0.055) / 1.055, 2.4)
        };
        *slot = if gamma_boost != 0.0 {
            math::pow(linear, gamma_exp)
        } else {
            linear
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

impl EffectPlugin for SquareBlur {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        let halo = half_width(radius(params));
        Ok(RenderPlan::cpu_tiles(
            halo,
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
        let radius = radius(params);
        let gamma_boost = gamma_boost(params);

        let out_w = dst.width() as usize;
        let out_h = dst.height() as usize;

        if radius <= 0.0 {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    dst.set_rgba8(x, y, src.rgba8(x as i32, y as i32));
                }
            }
            return Ok(());
        }

        let h = half_width(radius) as usize;
        let h_i32 = h as i32;
        let weights = box_kernel(radius);
        let lut = srgb_to_linear_table(gamma_boost);

        let in_w = out_w + 2 * h;
        let in_h = out_h + 2 * h;

        // Horizontal pass over all input rows, including top and bottom halo rows.
        let mut row_buf = vec![[0.0_f64; 4]; in_w];
        let mut horiz = vec![[0.0_f64; 4]; out_w * in_h];
        for row_idx in 0..in_h {
            let sy = row_idx as i32 - h_i32;
            for (col_idx, slot) in row_buf.iter_mut().enumerate() {
                let sx = col_idx as i32 - h_i32;
                let [r, g, b, a] = src.rgba8(sx, sy);
                let af = f64::from(a) / 255.0;
                *slot = [
                    lut[usize::from(r)] * af,
                    lut[usize::from(g)] * af,
                    lut[usize::from(b)] * af,
                    af,
                ];
            }
            let horiz_row = &mut horiz[row_idx * out_w..(row_idx + 1) * out_w];
            for (x, out_px) in horiz_row.iter_mut().enumerate() {
                let mut acc = [0.0_f64; 4];
                for (k, &w) in weights.iter().enumerate() {
                    let p = row_buf[x + k];
                    acc[0] += p[0] * w;
                    acc[1] += p[1] * w;
                    acc[2] += p[2] * w;
                    acc[3] += p[3] * w;
                }
                *out_px = acc;
            }
        }

        // Vertical pass producing the output tile pixels.
        let inv_gamma = if gamma_boost != 0.0 {
            1.0 / (1.0 + gamma_boost)
        } else {
            1.0
        };
        for y in 0..out_h {
            for x in 0..out_w {
                let mut acc = [0.0_f64; 4];
                for (k, &w) in weights.iter().enumerate() {
                    let p = horiz[(y + k) * out_w + x];
                    acc[0] += p[0] * w;
                    acc[1] += p[1] * w;
                    acc[2] += p[2] * w;
                    acc[3] += p[3] * w;
                }
                let a = acc[3];
                let rgb = if a > 0.0 {
                    let mut out = [0_u8; 3];
                    for c in 0..3 {
                        let mut v = (acc[c] / a).clamp(0.0, 1.0);
                        if gamma_boost != 0.0 {
                            v = math::pow(v, inv_gamma);
                        }
                        out[c] = linear_to_srgb_u8(v);
                    }
                    out
                } else {
                    [0, 0, 0]
                };
                let out_a = math::round((a * 255.0).clamp(0.0, 255.0)) as u8;
                dst.set_rgba8(x as u32, y as u32, [rgb[0], rgb[1], rgb[2], out_a]);
            }
        }

        Ok(())
    }
}

export_effect!(SquareBlur);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("square-blur", true)
            .float("radius", "param.radius", 0.0, 300.0, 6.0)
            .float("gamma_boost", "param.gamma_boost", -0.99, 2.0, 0.0)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn half_width_and_kernel_properties() {
        assert_eq!(half_width(0.0), 0);
        assert_eq!(box_kernel(0.0), vec![1.0]);

        for r in [0.5, 1.0, 2.5, 6.0, 30.0] {
            let h = half_width(r) as usize;
            let weights = box_kernel(r);
            assert_eq!(weights.len(), 2 * h + 1, "kernel width for radius {r}");
            let sum: f64 = weights.iter().sum();
            assert!(
                (sum - 1.0).abs() <= 1e-12,
                "kernel sum {sum} differs from 1.0 for radius {r}"
            );
            for i in 0..weights.len() {
                assert_eq!(
                    weights[i],
                    weights[weights.len() - 1 - i],
                    "kernel asymmetry at index {i} for radius {r}"
                );
            }
        }

        let w25 = box_kernel(2.5);
        assert_eq!(w25.len(), 7);
        assert!((w25[0] - 0.5 / 6.0).abs() <= 1e-12);
        assert!((w25[1] - 1.0 / 6.0).abs() <= 1e-12);
        assert!((w25[6] - 0.5 / 6.0).abs() <= 1e-12);
    }

    #[test]
    fn srgb_round_trip() {
        let lut = srgb_to_linear_table(0.0);
        for byte in 0..=255_u8 {
            let round_tripped = linear_to_srgb_u8(lut[usize::from(byte)]);
            assert_eq!(round_tripped, byte, "sRGB round trip failed at {byte}");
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
        let expected_keys = ["menu.square_blur", "param.gamma_boost", "param.radius"];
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
