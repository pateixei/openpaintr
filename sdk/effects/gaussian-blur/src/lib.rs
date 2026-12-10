//! Gaussian Blur: separable linear-light Gaussian blur with premultiplied alpha
//! and Gamma Boost.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct GaussianBlur;

/// The `radius` parameter, clamped to `[0.0, 300.0]`.
fn radius(params: &Params) -> f64 {
    let raw = params.f32_or("radius", 2.0);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 300.0))
    } else {
        2.0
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

/// The `quality` parameter, clamped to `1..=4`.
fn quality(params: &Params) -> i32 {
    params.i32_or("quality", 3).clamp(1, 4)
}

/// Half-width of the 1D kernel: `0` when `radius == 0.0` for any quality;
/// for Quality 4, `ceil(radius)`; for Quality 1, 2, and 3, the largest odd
/// integer not above `ceil(radius)` (so radius 0.5 -> 1, 2 -> 1, 2.5 -> 3,
/// 4 -> 3, 5 -> 5, 6 -> 5).
///
/// Fitted to the Paint.NET 5.2 references (tests 1–23 and 201–272). Quality 1
/// and 2 share the Quality 3 kernel; their faster paths are reproduced by
/// [`decimated`] where the references show them.
fn half_width(radius: f64, quality: i32) -> u32 {
    if radius <= 0.0 {
        return 0;
    }
    let ceil_r = math::ceil(radius) as u32;
    if quality == 4 {
        ceil_r
    } else if ceil_r.is_multiple_of(2) {
        ceil_r - 1
    } else {
        ceil_r
    }
}

/// Whether Paint.NET evaluates each pass only at even document coordinates and
/// fills the odd ones by linear interpolation. Measured on the Paint.NET 5.2
/// references: from radius 5 at Quality 1 and 2, from radius 7 at Quality 3,
/// never at Quality 4.
fn decimated(radius: f64, quality: i32) -> bool {
    match quality {
        1 | 2 => radius >= 5.0,
        3 => radius >= 7.0,
        _ => false,
    }
}

/// The value at document coordinate `pos` of a pass evaluated only at even
/// coordinates: even positions as computed, odd ones the mean of their even
/// neighbors; past the last even coordinate the last one is repeated.
fn interpolate(at: impl Fn(i64) -> [f64; 4], pos: i64, len: u32) -> [f64; 4] {
    if pos % 2 == 0 {
        return at(pos);
    }
    let last_even = (i64::from(len) - 1) & !1;
    let lo = pos - 1;
    let hi = (pos + 1).min(last_even);
    if hi <= lo {
        return at(lo);
    }
    let (a, b) = (at(lo), at(hi));
    [
        (a[0] + b[0]) * 0.5,
        (a[1] + b[1]) * 0.5,
        (a[2] + b[2]) * 0.5,
        (a[3] + b[3]) * 0.5,
    ]
}

/// Normalized 1D Gaussian kernel weights for `-h..=h`.
///
/// Uses `sigma = radius / 3` for Quality 1–3 and
/// `sigma^2 = (radius / 3)^2 + 1/6` for Quality 4.
fn gaussian_kernel(radius: f64, quality: i32) -> Vec<f64> {
    let h = half_width(radius, quality) as i32;
    if h == 0 {
        return vec![1.0];
    }
    let sigma = radius / 3.0;
    let sigma_sq = if quality == 4 {
        sigma * sigma + 1.0 / 6.0
    } else {
        sigma * sigma
    };
    let two_sigma_sq = 2.0 * sigma_sq;
    let mut weights = Vec::with_capacity((2 * h + 1) as usize);
    let mut sum = 0.0;
    for i in -h..=h {
        let d = f64::from(i);
        let w = math::exp(-(d * d) / two_sigma_sq);
        weights.push(w);
        sum += w;
    }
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

impl EffectPlugin for GaussianBlur {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        let (radius, quality) = (radius(params), quality(params));
        // The odd coordinates read one more pixel on each side.
        let halo = half_width(radius, quality) + u32::from(decimated(radius, quality));
        Ok(RenderPlan::cpu_tiles(
            halo,
            BorderMode::Mirror,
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
        let radius = radius(params);
        let gamma_boost = gamma_boost(params);
        let quality = quality(params);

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

        let h = half_width(radius, quality) as usize;
        // `e` extra columns and rows on each side feed the interpolation.
        let e = usize::from(decimated(radius, quality));
        let h_i32 = (h + e) as i32;
        let e_i64 = e as i64;
        let weights = gaussian_kernel(radius, quality);
        let lut = srgb_to_linear_table(gamma_boost);

        let in_w = out_w + 2 * (h + e);
        let in_h = out_h + 2 * (h + e);
        let ext_w = out_w + 2 * e;

        // Horizontal pass over all input rows, including top and bottom halo rows.
        let mut row_buf = vec![[0.0_f64; 4]; in_w];
        let mut conv_row = vec![[0.0_f64; 4]; ext_w];
        let mut horiz = vec![[0.0_f64; 4]; out_w * (out_h + 2 * h + 2 * e)];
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
            for (x, out_px) in conv_row.iter_mut().enumerate() {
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
            let horiz_row = &mut horiz[row_idx * out_w..(row_idx + 1) * out_w];
            let origin_x = i64::from(dst.origin_x());
            for (x, out_px) in horiz_row.iter_mut().enumerate() {
                *out_px = if e == 0 {
                    conv_row[x]
                } else {
                    // conv_row[i] holds document column origin_x + i - e.
                    interpolate(
                        |doc_x| conv_row[(doc_x - origin_x + e_i64) as usize],
                        origin_x + x as i64,
                        ctx.doc_width,
                    )
                };
            }
        }

        // Vertical pass producing the output tile pixels.
        let inv_gamma = if gamma_boost != 0.0 {
            1.0 / (1.0 + gamma_boost)
        } else {
            1.0
        };
        let origin_y = i64::from(dst.origin_y());
        // The vertical pass at extended row `r` (document row origin_y + r - e).
        let vertical = |r: usize, x: usize| {
            let mut acc = [0.0_f64; 4];
            for (k, &w) in weights.iter().enumerate() {
                let p = horiz[(r + k) * out_w + x];
                acc[0] += p[0] * w;
                acc[1] += p[1] * w;
                acc[2] += p[2] * w;
                acc[3] += p[3] * w;
            }
            acc
        };
        for y in 0..out_h {
            for x in 0..out_w {
                let acc = if e == 0 {
                    vertical(y, x)
                } else {
                    interpolate(
                        |doc_y| vertical((doc_y - origin_y + e_i64) as usize, x),
                        origin_y + y as i64,
                        ctx.doc_height,
                    )
                };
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

export_effect!(GaussianBlur);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("gaussian-blur", true)
            .float("radius", "param.radius", 0.0, 300.0, 2.0)
            .float("gamma_boost", "param.gamma_boost", -0.99, 2.0, 0.0)
            .int("quality", "param.quality", 1, 4, 3)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn half_width_rules() {
        let cases = [
            (0.5, 1, 1),
            (1.0, 1, 1),
            (1.5, 1, 2),
            (2.0, 1, 2),
            (2.5, 3, 3),
            (4.0, 3, 4),
            (5.0, 5, 5),
            (6.0, 5, 6),
            (10.0, 9, 10),
            (30.0, 29, 30),
        ];
        for (r, expected_q3, expected_q4) in cases {
            for q in [1, 2, 3] {
                assert_eq!(
                    half_width(r, q),
                    expected_q3,
                    "half_width({r}, {q}) expected {expected_q3}"
                );
            }
            assert_eq!(
                half_width(r, 4),
                expected_q4,
                "half_width({r}, 4) expected {expected_q4}"
            );
        }
        for q in 1..=4 {
            assert_eq!(half_width(0.0, q), 0, "half_width(0.0, {q}) expected 0");
            assert_eq!(gaussian_kernel(0.0, q), vec![1.0]);
        }
    }

    #[test]
    fn kernel_properties() {
        for r in [0.5, 1.0, 1.5, 2.0, 2.5, 4.0, 5.0, 6.0, 10.0, 30.0] {
            for q in [3, 4] {
                let weights = gaussian_kernel(r, q);
                let h = half_width(r, q) as usize;
                assert_eq!(
                    weights.len(),
                    2 * h + 1,
                    "kernel width for radius {r}, quality {q}"
                );
                let sum: f64 = weights.iter().sum();
                assert!(
                    (sum - 1.0).abs() <= 1e-12,
                    "kernel sum {sum} differs from 1.0 for radius {r}, quality {q}"
                );
                for i in 0..weights.len() {
                    assert_eq!(
                        weights[i],
                        weights[weights.len() - 1 - i],
                        "kernel asymmetry at index {i} for radius {r}, quality {q}"
                    );
                }
            }
        }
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
        let expected_keys = [
            "menu.gaussian_blur",
            "param.gamma_boost",
            "param.quality",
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
            let keys = json_object_keys(text);
            assert_eq!(
                keys.iter().map(String::as_str).collect::<Vec<_>>(),
                expected_keys,
                "catalog {lang} has mismatched keys"
            );
        }
    }
}
