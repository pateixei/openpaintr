//! Frosted Glass: each pixel averages `Smoothness` source pixels scattered at
//! a random angle and a radius between the minimum and the maximum scatter
//! radius, skewed outward by Diffusion. The scatter is stateless and derived
//! from the document coordinates, so tiled rendering matches one whole-image
//! tile.
//!
//! The samples are averaged in premultiplied linear light (IEC 61966-2-1),
//! each color channel weighted by its own alpha, so a transparent sample
//! contributes no color of its own. The output alpha is the mean of the
//! sample alphas.
//!
//! Paint.NET draws a new seed each time its dialog opens, so this package
//! matches Paint.NET 5.2's statistics rather than its pixels: on references
//! 1027–1034 the mean and standard deviation of the change to the input, and
//! the mean alpha change, are within 25% of Paint.NET's.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct FrostedGlass;

const INV_2_53: f64 = 1.0 / ((1_u64 << 53) as f64);

/// The `max_radius` parameter as `f64`, clamped to `0.0..=500.0`.
fn max_radius(params: &Params) -> f64 {
    let raw = params.f32_or("max_radius", 3.0);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 500.0))
    } else {
        3.0
    }
}

/// The `min_radius` parameter as `f64`, clamped to `0.0..=500.0`.
fn min_radius(params: &Params) -> f64 {
    let raw = params.f32_or("min_radius", 0.0);
    if raw.is_finite() {
        f64::from(raw.clamp(0.0, 500.0))
    } else {
        0.0
    }
}

/// The `diffusion` parameter, clamped to `0.01..=3.0`.
fn diffusion(params: &Params) -> f64 {
    let raw = params.f32_or("diffusion", 1.0);
    if raw.is_finite() {
        f64::from(raw.clamp(0.01, 3.0))
    } else {
        1.0
    }
}

/// The `smoothness` parameter, clamped to `1..=8`.
fn smoothness(params: &Params) -> i32 {
    params.i32_or("smoothness", 2).clamp(1, 8)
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

/// Clamps both radii to `0.0..=500.0` and orders them, so swapped
/// `max_radius`/`min_radius` values still work. Returns `(lo, hi)`.
fn clamped_radii(max_radius: f64, min_radius: f64) -> (f64, f64) {
    let hi = max_radius
        .clamp(0.0, 500.0)
        .max(min_radius.clamp(0.0, 500.0));
    let lo = max_radius
        .clamp(0.0, 500.0)
        .min(min_radius.clamp(0.0, 500.0));
    (lo, hi)
}

/// The `k`-th uniform in `[0, 1)` drawn from the per-pixel key, as Add Noise
/// draws its uniforms.
fn draw_uniform(key: u64, k: u64) -> f64 {
    ((splitmix64(key.wrapping_add(k)) >> 11) as f64) * INV_2_53
}

/// The `n` scatter offsets for one pixel: for each sample, a radius
/// `lo + (hi - lo)·u^(1/diffusion)` and an angle `2π·t` drawn from the key,
/// rounded to a whole-pixel offset. `n` is clamped to `1..=8` and
/// `diffusion` to `0.01..=3.0`.
fn scatter_offsets(key: u64, lo: f64, hi: f64, diffusion: f64, n: i32) -> Vec<(i32, i32)> {
    let diffusion = diffusion.clamp(0.01, 3.0);
    let n = n.clamp(1, 8);
    let mut offsets = Vec::with_capacity(n as usize);
    let mut k = 1_u64;
    for _ in 0..n {
        let u = draw_uniform(key, k);
        k += 1;
        let t = draw_uniform(key, k);
        k += 1;
        let r = lo + (hi - lo) * math::pow(u, 1.0 / diffusion);
        let theta = core::f64::consts::TAU * t;
        offsets.push((
            math::round(r * math::cos(theta)) as i32,
            math::round(r * math::sin(theta)) as i32,
        ));
    }
    offsets
}

/// The sRGB-to-linear table for the 256 8-bit channel values.
fn srgb_to_linear_lut() -> [f64; 256] {
    core::array::from_fn(|i| {
        let v = i as f64 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            math::pow((v + 0.055) / 1.055, 2.4)
        }
    })
}

/// A linear light value as an sRGB 8-bit channel, clamped to `0.0..=1.0`.
fn linear_to_srgb_u8(linear: f64) -> u8 {
    let v = linear.clamp(0.0, 1.0);
    let s = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * math::pow(v, 1.0 / 2.4) - 0.055
    };
    math::round(s * 255.0).clamp(0.0, 255.0) as u8
}

/// Averages RGBA8 samples in premultiplied linear light. The output alpha is
/// the rounded mean of the sample alphas, and when it is 0 the result is
/// `[0, 0, 0, 0]`. Otherwise each color channel is `Σ lut[c] · a / Σ a` over
/// the samples, with `lut` the [`srgb_to_linear_lut`] table, converted back to
/// sRGB with [`linear_to_srgb_u8`].
fn average_samples(samples: &[[u8; 4]], lut: &[f64; 256]) -> [u8; 4] {
    let mut alpha_sum = 0.0f64;
    let mut weighted = [0.0f64; 3];
    for [r, g, b, a] in samples.iter().copied() {
        let alpha = f64::from(a) / 255.0;
        alpha_sum += alpha;
        weighted[0] += lut[usize::from(r)] * alpha;
        weighted[1] += lut[usize::from(g)] * alpha;
        weighted[2] += lut[usize::from(b)] * alpha;
    }
    let mean_alpha = math::round(alpha_sum / samples.len() as f64 * 255.0);
    let alpha = mean_alpha.clamp(0.0, 255.0) as u8;
    if alpha == 0 || alpha_sum <= 0.0 {
        return [0, 0, 0, 0];
    }
    let channel = |sum: f64| linear_to_srgb_u8(sum / alpha_sum);
    [
        channel(weighted[0]),
        channel(weighted[1]),
        channel(weighted[2]),
        alpha,
    ]
}

impl EffectPlugin for FrostedGlass {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        let (_lo, hi) = clamped_radii(max_radius(params), min_radius(params));
        Ok(RenderPlan::cpu_tiles(
            math::ceil(hi) as u32,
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
        let (lo, hi) = clamped_radii(max_radius(params), min_radius(params));

        if hi <= 0.0 {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    dst.set_rgba8(x, y, src.rgba8(x as i32, y as i32));
                }
            }
            return Ok(());
        }

        let seed = effective_seed(ctx, params);
        let diffusion = diffusion(params);
        let n = smoothness(params);

        let lut = srgb_to_linear_lut();
        let mut samples: Vec<[u8; 4]> = Vec::with_capacity(n as usize);
        for y in 0..dst.height() {
            let gy = dst.origin_y() + y;
            for x in 0..dst.width() {
                let gx = dst.origin_x() + x;
                let key = pixel_key(seed, gx, gy);
                samples.clear();
                for (dx, dy) in scatter_offsets(key, lo, hi, diffusion, n) {
                    samples.push(src.rgba8(x as i32 + dx, y as i32 + dy));
                }
                dst.set_rgba8(x, y, average_samples(&samples, &lut));
            }
        }

        Ok(())
    }
}

export_effect!(FrostedGlass);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("frosted-glass", true)
            .float("max_radius", "param.max_scatter_radius", 0.0, 500.0, 3.0)
            .float("min_radius", "param.min_scatter_radius", 0.0, 500.0, 0.0)
            .float("diffusion", "param.diffusion", 0.01, 3.0, 1.0)
            .int("smoothness", "param.smoothness", 1, 8, 2)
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
            "menu.frosted_glass",
            "param.diffusion",
            "param.max_scatter_radius",
            "param.min_scatter_radius",
            "param.randomize",
            "param.smoothness",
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
    fn zero_radius_is_identity() {
        let key = pixel_key(42, 10, 20);
        let offsets = scatter_offsets(key, 0.0, 0.0, 1.0, 8);
        assert_eq!(offsets.len(), 8);
        assert!(
            offsets.iter().all(|&(dx, dy)| dx == 0 && dy == 0),
            "zero radii must keep every sample on the pixel itself"
        );
        let lut = srgb_to_linear_lut();
        let pixel = [12, 200, 77, 255];
        assert_eq!(average_samples(&[pixel; 8], &lut), pixel);
        let semi = [9, 8, 7, 1];
        assert_eq!(average_samples(&[semi; 8], &lut), semi);
    }

    #[test]
    fn offsets_stay_within_the_radius() {
        for seed in 0..256_u64 {
            let offsets = scatter_offsets(pixel_key(seed, 3, 5), 0.0, 3.0, 1.0, 8);
            for (dx, dy) in offsets {
                assert!(
                    dx.abs() <= 3 && dy.abs() <= 3,
                    "offset ({dx}, {dy}) escapes the radius"
                );
                assert!(
                    dx * dx + dy * dy <= 16,
                    "offset ({dx}, {dy}) is farther than the radius allows"
                );
            }
        }
    }

    #[test]
    fn min_radius_keeps_samples_away() {
        for seed in 0..256_u64 {
            let offsets = scatter_offsets(pixel_key(seed, 7, 9), 10.0, 10.0, 1.0, 8);
            for (dx, dy) in offsets {
                assert!(
                    dx * dx + dy * dy >= 81,
                    "offset ({dx}, {dy}) violates the minimum radius"
                );
            }
        }
    }

    #[test]
    fn swapped_radii_are_accepted() {
        let (lo_a, hi_a) = clamped_radii(2.0, 6.0);
        let (lo_b, hi_b) = clamped_radii(6.0, 2.0);
        assert_eq!((lo_a, hi_a), (2.0, 6.0));
        assert_eq!((lo_a, hi_a), (lo_b, hi_b));
        let key = pixel_key(7, 3, 4);
        assert_eq!(
            scatter_offsets(key, lo_a, hi_a, 1.0, 5),
            scatter_offsets(key, lo_b, hi_b, 1.0, 5)
        );
    }

    #[test]
    fn transparent_average_is_black() {
        let lut = srgb_to_linear_lut();
        let samples = [[30, 60, 220, 0]; 4];
        assert_eq!(average_samples(&samples, &lut), [0, 0, 0, 0]);
    }

    #[test]
    fn transparent_samples_add_no_color() {
        let lut = srgb_to_linear_lut();
        let out = average_samples(&[[220, 40, 30, 255], [30, 60, 220, 0]], &lut);
        assert_eq!(out, [220, 40, 30, 128]);
    }

    #[test]
    fn same_key_same_offsets() {
        let key = pixel_key(99, 11, 13);
        let other = pixel_key(99, 11, 14);
        assert_eq!(
            scatter_offsets(key, 0.0, 3.0, 1.5, 6),
            scatter_offsets(key, 0.0, 3.0, 1.5, 6)
        );
        assert_ne!(
            scatter_offsets(key, 0.0, 3.0, 1.5, 6),
            scatter_offsets(other, 0.0, 3.0, 1.5, 6)
        );
    }
}
