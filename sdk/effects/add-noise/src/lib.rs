//! Add Noise: stateless deterministic Gaussian RGB noise with BT.601
//! luminance-saturation mixing and per-pixel coverage, fitted to Paint.NET 5.2
//! statistical references.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct AddNoise;

const INV_2_53: f64 = 1.0 / ((1_u64 << 53) as f64);
const LUMA_R: f64 = 0.299;
const LUMA_G: f64 = 0.587;
const LUMA_B: f64 = 0.114;

/// The `intensity` parameter, clamped to `0..=100`.
fn intensity(params: &Params) -> i32 {
    params.i32_or("intensity", 64).clamp(0, 100)
}

/// The `color_saturation` parameter, clamped to `0..=400`.
fn color_saturation(params: &Params) -> i32 {
    params.i32_or("color_saturation", 100).clamp(0, 400)
}

/// The `coverage` parameter, clamped to `0.0..=100.0`.
fn coverage(params: &Params) -> f64 {
    let raw = params.f32_or("coverage", 100.0);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 100.0))
    } else {
        100.0
    }
}

/// SplitMix64 bit-mixing function for stateless per-pixel PRNG draws.
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// Combines the host context seed and the parameter seed without XOR
/// self-cancellation when both hold the same value.
fn effective_seed(ctx: &OperationContext, params: &Params) -> u64 {
    let param_seed = params.seed_or("seed", 0);
    splitmix64(splitmix64(ctx.seed) ^ splitmix64(param_seed.wrapping_add(0x517c_c1b7_2722_0a95)))
}

/// Stateless per-pixel key derived from the effective seed and document `(x, y)`.
fn pixel_key(seed: u64, gx: u32, gy: u32) -> u64 {
    splitmix64(
        seed.wrapping_add(u64::from(gx).wrapping_mul(0x9e37_79b9_7f4a_7c15))
            .wrapping_add(u64::from(gy).wrapping_mul(0xbf58_476d_1ce4_e5b9)),
    )
}

/// Generates a pair of independent standard normal variates via Box-Muller
/// using `openpdnr_plugin_sdk::math` for cross-platform determinism (rule A7).
fn box_muller(h1: u64, h2: u64) -> (f64, f64) {
    let u1 = (((h1 >> 11) as f64) + 0.5) * INV_2_53;
    let u2 = ((h2 >> 11) as f64) * INV_2_53;
    let radius = math::sqrt(-2.0 * math::log(u1));
    let theta = core::f64::consts::TAU * u2;
    (radius * math::cos(theta), radius * math::sin(theta))
}

/// Generates a single standard normal variate (the cosine component of
/// [`box_muller`]) without computing an unused `sin`.
fn box_muller_cos(h1: u64, h2: u64) -> f64 {
    let u1 = (((h1 >> 11) as f64) + 0.5) * INV_2_53;
    let u2 = ((h2 >> 11) as f64) * INV_2_53;
    let radius = math::sqrt(-2.0 * math::log(u1));
    let theta = core::f64::consts::TAU * u2;
    radius * math::cos(theta)
}

impl EffectPlugin for AddNoise {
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
        let intensity = intensity(params);
        let color_saturation = color_saturation(params);
        let coverage = coverage(params);

        if intensity <= 0 || coverage <= 0.0 {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    dst.set_rgba8(x, y, src.rgba8(x as i32, y as i32));
                }
            }
            return Ok(());
        }

        let seed = effective_seed(ctx, params);
        let sigma = (f64::from(intensity) * f64::from(intensity)) / 64.0;
        let sat = f64::from(color_saturation) / 100.0;
        let cov_frac = coverage / 100.0;

        for y in 0..dst.height() {
            let gy = dst.origin_y() + y;
            for x in 0..dst.width() {
                let gx = dst.origin_x() + x;
                let [r, g, b, a] = src.rgba8(x as i32, y as i32);

                let key = pixel_key(seed, gx, gy);
                if cov_frac < 1.0 {
                    let u_cov = ((splitmix64(key) >> 11) as f64) * INV_2_53;
                    if u_cov >= cov_frac {
                        dst.set_rgba8(x, y, [r, g, b, a]);
                        continue;
                    }
                }

                let (z0, z1) = box_muller(
                    splitmix64(key.wrapping_add(1)),
                    splitmix64(key.wrapping_add(2)),
                );
                let z2 = box_muller_cos(
                    splitmix64(key.wrapping_add(3)),
                    splitmix64(key.wrapping_add(4)),
                );

                let nr = z0 * sigma;
                let ng = z1 * sigma;
                let nb = z2 * sigma;
                let luma = LUMA_R * nr + LUMA_G * ng + LUMA_B * nb;

                let dr = math::round(luma + sat * (nr - luma)) as i32;
                let dg = math::round(luma + sat * (ng - luma)) as i32;
                let db = math::round(luma + sat * (nb - luma)) as i32;

                dst.set_rgba8(
                    x,
                    y,
                    [
                        (i32::from(r) + dr).clamp(0, 255) as u8,
                        (i32::from(g) + dg).clamp(0, 255) as u8,
                        (i32::from(b) + db).clamp(0, 255) as u8,
                        a,
                    ],
                );
            }
        }

        Ok(())
    }
}

export_effect!(AddNoise);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("add-noise", true)
            .int("intensity", "param.intensity", 0, 100, 64)
            .int("color_saturation", "param.color_saturation", 0, 400, 100)
            .float("coverage", "param.coverage", 0.0, 100.0, 100.0)
            .seed("seed", "param.randomize", 0)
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
            "menu.add_noise",
            "param.color_saturation",
            "param.coverage",
            "param.intensity",
            "param.randomize",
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
    fn seed_mixing_avoids_self_cancellation_and_row_permutation() {
        let make_ctx = |seed: u64| OperationContext {
            doc_width: 256,
            doc_height: 256,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed,
            dpi_x: 96.0,
            dpi_y: 96.0,
        };
        let make_params = |seed: u64| {
            let mut params = Params::new();
            params.set("seed", openpdnr_plugin_sdk::Value::Seed(seed));
            params
        };

        let s00 = effective_seed(&make_ctx(0), &make_params(0));
        let s11 = effective_seed(&make_ctx(1), &make_params(1));
        let s42_42 = effective_seed(&make_ctx(42), &make_params(42));
        let s0_42 = effective_seed(&make_ctx(0), &make_params(42));
        let s42_0 = effective_seed(&make_ctx(42), &make_params(0));

        assert_ne!(s00, s11);
        assert_ne!(s00, s42_42);
        assert_ne!(s11, s42_42);
        assert_ne!(s0_42, s42_0);
        assert_ne!(pixel_key(s00, 10, 0), pixel_key(s00, 10, 1));

        for h1 in [0_u64, u64::MAX] {
            for h2 in [0_u64, u64::MAX] {
                let (z0, z1) = box_muller(h1, h2);
                assert!(z0.is_finite() && z1.is_finite());
            }
        }
    }
}
