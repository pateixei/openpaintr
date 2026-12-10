//! Ordered Dither: straight-sRGB per-channel ordered dithering anchored to
//! document coordinates `(0, 0)`, fitted to Paint.NET 5.2 references
//! (tests 319-333).
//!
//! Verified against Paint.NET 5.2: Bayer 2x2/4x4/8x8/16x16, Spiral 4x4/8x8,
//! and Dual Spiral 4x4 (0 differing pixels across all 15 reference cases).
//! Implemented without a reference: Dual Spiral 8x8, Blue Noise 16x16/32x32/
//! 64x64 (Ulichney 1993 void-and-cluster seeded from `effective_seed`), and
//! White Noise 8x8/16x16/32x32/64x64 (stateless SplitMix64 hash of
//! `effective_seed` and periodic document coordinates).

use std::sync::Mutex;

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct OrderedDither;

const INV_2_53: f64 = 1.0 / ((1_u64 << 53) as f64);

#[cfg(test)]
const MATRIX_OPTIONS: [&str; 15] = [
    "option.bayer_2x2",
    "option.bayer_4x4",
    "option.bayer_8x8",
    "option.bayer_16x16",
    "option.spiral_4x4",
    "option.spiral_8x8",
    "option.dual_spiral_4x4",
    "option.dual_spiral_8x8",
    "option.blue_noise_16x16",
    "option.blue_noise_32x32",
    "option.blue_noise_64x64",
    "option.white_noise_8x8",
    "option.white_noise_16x16",
    "option.white_noise_32x32",
    "option.white_noise_64x64",
];

const SPIRAL_4X4: [u16; 16] = [15, 4, 8, 12, 11, 0, 1, 5, 7, 3, 2, 9, 14, 10, 6, 13];

const SPIRAL_8X8: [u16; 64] = [
    61, 57, 45, 33, 28, 40, 52, 60, 53, 49, 27, 20, 16, 24, 48, 56, 41, 37, 15, 4, 8, 12, 36, 44,
    31, 19, 11, 0, 1, 5, 21, 32, 34, 23, 7, 3, 2, 9, 17, 29, 46, 38, 14, 10, 6, 13, 39, 43, 58, 50,
    26, 18, 22, 25, 51, 55, 62, 54, 42, 30, 35, 47, 59, 63,
];

const DUAL_SPIRAL_4X4: [u16; 16] = [0, 1, 5, 6, 3, 2, 4, 7, 5, 6, 0, 1, 4, 7, 3, 2];

fn matrix_index(params: &Params) -> u32 {
    params.choice_or("matrix", 2).min(14)
}

fn levels(params: &Params) -> i32 {
    params.i32_or("levels", 4).clamp(2, 32)
}

fn strength(params: &Params) -> i32 {
    params.i32_or("strength", 100).clamp(0, 100)
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn effective_seed(ctx: &OperationContext, params: &Params) -> u64 {
    let param_seed = params.seed_or("seed", 0);
    splitmix64(splitmix64(ctx.seed) ^ splitmix64(param_seed.wrapping_add(0x517c_c1b7_2722_0a95)))
}

/// IEEE 754 round-to-nearest-even via `openpdnr_plugin_sdk::math::floor`.
fn round_ties_even(x: f64) -> f64 {
    let lo = math::floor(x);
    let frac = x - lo;
    if frac < 0.5 {
        lo
    } else if frac > 0.5 {
        lo + 1.0
    } else if (lo as i64) % 2 == 0 {
        lo
    } else {
        lo + 1.0
    }
}

fn bayer_matrix(n: usize) -> Vec<u16> {
    if n == 2 {
        return vec![0, 2, 3, 1];
    }
    let half = n / 2;
    let prev = bayer_matrix(half);
    let mut out = vec![0_u16; n * n];
    for y in 0..half {
        for x in 0..half {
            let v = prev[y * half + x] * 4;
            out[y * n + x] = v;
            out[y * n + (x + half)] = v + 2;
            out[(y + half) * n + x] = v + 3;
            out[(y + half) * n + (x + half)] = v + 1;
        }
    }
    out
}

fn dual_spiral_8x8() -> Vec<u16> {
    let mut out = vec![0_u16; 64];
    for y in 0..8 {
        for x in 0..8 {
            let v = SPIRAL_4X4[(y % 4) * 4 + (x % 4)];
            let offset = if (x < 4) == (y < 4) { 0 } else { 16 };
            out[y * 8 + x] = v + offset;
        }
    }
    out
}

fn toggle_energy(
    idx: usize,
    add: bool,
    bits: &mut [bool],
    energy: &mut [f64],
    n: usize,
    kernel: &[f64],
) {
    bits[idx] = add;
    let sign = if add { 1.0 } else { -1.0 };
    let px = idx % n;
    let py = idx / n;
    const R: isize = 6;
    const W: usize = 13;
    for ky in -R..=R {
        let ny = ((py as isize + n as isize + ky) as usize) % n;
        let k_row = ((ky + R) as usize) * W;
        let e_row = ny * n;
        for kx in -R..=R {
            let nx = ((px as isize + n as isize + kx) as usize) % n;
            energy[e_row + nx] += sign * kernel[k_row + (kx + R) as usize];
        }
    }
}

/// Ulichney (1993) toroidal Void-and-Cluster blue-noise threshold matrix.
/// The last blue-noise matrix built by this instance, keyed by size and seed.
/// Hosts keep one instance per worker across tiles, so a render builds each
/// matrix once per worker instead of once per tile. The matrix is a pure
/// function of the key, so the cache cannot change the output.
static BLUE_NOISE_CACHE: Mutex<Option<(usize, u64, Vec<u16>)>> = Mutex::new(None);

fn cached_blue_noise(n: usize, seed: u64) -> Vec<u16> {
    let mut cache = BLUE_NOISE_CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, _, ranks)) = cache.as_ref().filter(|(cn, cs, _)| *cn == n && *cs == seed) {
        return ranks.clone();
    }
    let ranks = blue_noise_matrix(n, seed);
    *cache = Some((n, seed, ranks.clone()));
    ranks
}

fn blue_noise_matrix(n: usize, seed: u64) -> Vec<u16> {
    let len = n * n;
    let sigma = 1.5_f64;
    let two_sigma_sq = 2.0 * sigma * sigma;
    let mut kernel = vec![0.0_f64; 13 * 13];
    for ky in -6_isize..=6 {
        for kx in -6_isize..=6 {
            let d2 = (kx * kx + ky * ky) as f64;
            kernel[((ky + 6) as usize) * 13 + ((kx + 6) as usize)] = math::exp(-d2 / two_sigma_sq);
        }
    }

    let init_ones = (len / 10).max(1);
    let mut perm: Vec<usize> = (0..len).collect();
    let mut rng_state = splitmix64(seed ^ (n as u64));
    for i in 0..init_ones {
        rng_state = splitmix64(rng_state);
        let j = i + (rng_state as usize) % (len - i);
        perm.swap(i, j);
    }

    let mut bits = vec![false; len];
    let mut energy = vec![0.0_f64; len];
    for &idx in &perm[..init_ones] {
        toggle_energy(idx, true, &mut bits, &mut energy, n, &kernel);
    }

    // Phase 0: initial binary pattern relaxation.
    for _ in 0..(4 * init_ones) {
        let mut best_one = 0;
        let mut best_one_e = f64::NEG_INFINITY;
        for (i, (&b, &e)) in bits.iter().zip(&energy).enumerate() {
            if b && e > best_one_e {
                best_one_e = e;
                best_one = i;
            }
        }
        toggle_energy(best_one, false, &mut bits, &mut energy, n, &kernel);

        let mut best_zero = 0;
        let mut best_zero_e = f64::INFINITY;
        for (i, (&b, &e)) in bits.iter().zip(&energy).enumerate() {
            if !b && e < best_zero_e {
                best_zero_e = e;
                best_zero = i;
            }
        }
        if best_zero == best_one {
            toggle_energy(best_one, true, &mut bits, &mut energy, n, &kernel);
            break;
        }
        toggle_energy(best_zero, true, &mut bits, &mut energy, n, &kernel);
    }

    let mut matrix = vec![0_u16; len];

    // Phase 1: rank 0..init_ones by removing tightest clusters.
    let mut p1_bits = bits.clone();
    let mut p1_energy = energy.clone();
    for rank in (0..init_ones).rev() {
        let mut best_one = 0;
        let mut best_one_e = f64::NEG_INFINITY;
        for (i, (&b, &e)) in p1_bits.iter().zip(&p1_energy).enumerate() {
            if b && e > best_one_e {
                best_one_e = e;
                best_one = i;
            }
        }
        toggle_energy(best_one, false, &mut p1_bits, &mut p1_energy, n, &kernel);
        matrix[best_one] = rank as u16;
    }

    // Phase 2: rank init_ones..half by filling largest voids.
    let half = len / 2;
    for rank in init_ones..half {
        let mut best_zero = 0;
        let mut best_zero_e = f64::INFINITY;
        for (i, (&b, &e)) in bits.iter().zip(&energy).enumerate() {
            if !b && e < best_zero_e {
                best_zero_e = e;
                best_zero = i;
            }
        }
        toggle_energy(best_zero, true, &mut bits, &mut energy, n, &kernel);
        matrix[best_zero] = rank as u16;
    }

    // Phase 3: invert remaining 0s and rank half..len by removing tightest zero clusters.
    let mut inv_bits = vec![false; len];
    let mut inv_energy = vec![0.0_f64; len];
    for (i, &b) in bits.iter().enumerate() {
        if !b {
            toggle_energy(i, true, &mut inv_bits, &mut inv_energy, n, &kernel);
        }
    }
    for rank in half..len {
        let mut best_inv = 0;
        let mut best_inv_e = f64::NEG_INFINITY;
        for (i, (&b, &e)) in inv_bits.iter().zip(&inv_energy).enumerate() {
            if b && e > best_inv_e {
                best_inv_e = e;
                best_inv = i;
            }
        }
        toggle_energy(best_inv, false, &mut inv_bits, &mut inv_energy, n, &kernel);
        matrix[best_inv] = rank as u16;
    }

    matrix
}

enum ThresholdSource {
    Matrix {
        n: usize,
        denom: f64,
        ranks: Vec<u16>,
    },
    WhiteNoise {
        n: u32,
        seed: u64,
    },
}

impl ThresholdSource {
    fn from_params(ctx: &OperationContext, params: &Params) -> Self {
        match matrix_index(params) {
            0 => Self::Matrix {
                n: 2,
                denom: 4.0,
                ranks: bayer_matrix(2),
            },
            1 => Self::Matrix {
                n: 4,
                denom: 16.0,
                ranks: bayer_matrix(4),
            },
            2 => Self::Matrix {
                n: 8,
                denom: 64.0,
                ranks: bayer_matrix(8),
            },
            3 => Self::Matrix {
                n: 16,
                denom: 256.0,
                ranks: bayer_matrix(16),
            },
            4 => Self::Matrix {
                n: 4,
                denom: 16.0,
                ranks: SPIRAL_4X4.to_vec(),
            },
            5 => Self::Matrix {
                n: 8,
                denom: 64.0,
                ranks: SPIRAL_8X8.to_vec(),
            },
            6 => Self::Matrix {
                n: 4,
                denom: 8.0,
                ranks: DUAL_SPIRAL_4X4.to_vec(),
            },
            7 => Self::Matrix {
                n: 8,
                denom: 32.0,
                ranks: dual_spiral_8x8(),
            },
            8 => Self::Matrix {
                n: 16,
                denom: 256.0,
                ranks: cached_blue_noise(16, effective_seed(ctx, params)),
            },
            9 => Self::Matrix {
                n: 32,
                denom: 1024.0,
                ranks: cached_blue_noise(32, effective_seed(ctx, params)),
            },
            10 => Self::Matrix {
                n: 64,
                denom: 4096.0,
                ranks: cached_blue_noise(64, effective_seed(ctx, params)),
            },
            11 => Self::WhiteNoise {
                n: 8,
                seed: effective_seed(ctx, params),
            },
            12 => Self::WhiteNoise {
                n: 16,
                seed: effective_seed(ctx, params),
            },
            13 => Self::WhiteNoise {
                n: 32,
                seed: effective_seed(ctx, params),
            },
            _ => Self::WhiteNoise {
                n: 64,
                seed: effective_seed(ctx, params),
            },
        }
    }

    fn threshold(&self, gx: u32, gy: u32) -> f64 {
        match self {
            Self::Matrix { n, denom, ranks } => {
                let mx = (gx as usize) % n;
                let my = (gy as usize) % n;
                let rank = ranks[my * n + mx];
                (f64::from(rank) + 0.5) / *denom - 0.5
            }
            Self::WhiteNoise { n, seed } => {
                let mx = u64::from(gx % *n);
                let my = u64::from(gy % *n);
                let h = splitmix64(
                    seed.wrapping_add(mx.wrapping_mul(0x9e37_79b9_7f4a_7c15))
                        .wrapping_add(my.wrapping_mul(0xbf58_476d_1ce4_e5b9))
                        .wrapping_add(u64::from(*n).wrapping_mul(0x94d0_49bb_1331_11eb)),
                );
                (((h >> 11) as f64) + 0.5) * INV_2_53 - 0.5
            }
        }
    }
}

impl EffectPlugin for OrderedDither {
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
        let levels = levels(params);
        let strength = strength(params);
        let lm1 = f64::from(levels - 1);
        let sf = f64::from(strength) / 100.0;
        let source = ThresholdSource::from_params(ctx, params);

        for y in 0..dst.height() {
            let gy = dst.origin_y() + y;
            for x in 0..dst.width() {
                let gx = dst.origin_x() + x;
                let [r, g, b, a] = src.rgba8(x as i32, y as i32);
                let shift = source.threshold(gx, gy) * sf;

                let qr = round_ties_even((f64::from(r) / 255.0) * lm1 + shift).clamp(0.0, lm1);
                let qg = round_ties_even((f64::from(g) / 255.0) * lm1 + shift).clamp(0.0, lm1);
                let qb = round_ties_even((f64::from(b) / 255.0) * lm1 + shift).clamp(0.0, lm1);

                let nr = round_ties_even(qr * 255.0 / lm1).clamp(0.0, 255.0) as u8;
                let ng = round_ties_even(qg * 255.0 / lm1).clamp(0.0, 255.0) as u8;
                let nb = round_ties_even(qb * 255.0 / lm1).clamp(0.0, 255.0) as u8;
                dst.set_rgba8(x, y, [nr, ng, nb, a]);
            }
        }

        Ok(())
    }
}

export_effect!(OrderedDither);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("ordered-dither", true)
            .choice("matrix", "param.matrix", 2, &MATRIX_OPTIONS)
            .int("levels", "param.levels", 2, 32, 4)
            .int("strength", "param.strength", 0, 100, 100)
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
        let mut expected_keys = vec![
            "menu.ordered_dither",
            "param.levels",
            "param.matrix",
            "param.randomize",
            "param.strength",
        ];
        expected_keys.extend(MATRIX_OPTIONS);
        expected_keys.sort();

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
    fn bayer_and_spiral_tables_are_permutations() {
        for n in [2_usize, 4, 8, 16] {
            let mut m = bayer_matrix(n);
            m.sort();
            assert_eq!(m, (0..(n * n) as u16).collect::<Vec<_>>());
        }

        let mut s4 = SPIRAL_4X4.to_vec();
        s4.sort();
        assert_eq!(s4, (0..16_u16).collect::<Vec<_>>());

        let mut s8 = SPIRAL_8X8.to_vec();
        s8.sort();
        assert_eq!(s8, (0..64_u16).collect::<Vec<_>>());
    }

    #[test]
    fn blue_noise_16x16_is_deterministic_permutation() {
        let a = blue_noise_matrix(16, 42);
        let b = blue_noise_matrix(16, 42);
        let c = blue_noise_matrix(16, 43);
        assert_eq!(cached_blue_noise(16, 42), a);
        assert_eq!(cached_blue_noise(16, 43), c);
        assert_eq!(cached_blue_noise(16, 42), a);
        assert_eq!(a, b);
        assert_ne!(a, c);
        let mut sorted = a;
        sorted.sort();
        assert_eq!(sorted, (0..256_u16).collect::<Vec<_>>());
    }

    #[test]
    fn seed_mixing_avoids_self_cancellation() {
        let make_ctx = |seed: u64| OperationContext {
            doc_width: 64,
            doc_height: 64,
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
        assert_ne!(
            effective_seed(&make_ctx(0), &make_params(0)),
            effective_seed(&make_ctx(1), &make_params(1))
        );
        assert_ne!(
            effective_seed(&make_ctx(0), &make_params(42)),
            effective_seed(&make_ctx(42), &make_params(0))
        );
    }
}
