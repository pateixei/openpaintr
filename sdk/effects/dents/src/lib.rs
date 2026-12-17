//! Dents: pushes the image around with two seeded Perlin fields (Paint.NET
//! 5.2 references 1017–1026).
//!
//! Paint.NET draws a new seed each time its dialog opens, so this package
//! matches Paint.NET 5.2's statistics rather than its pixels: on references
//! 1017–1026 the mean and standard deviation of the change to the input, and
//! the mean alpha change, each averaged over several seeds, are within 30% of
//! Paint.NET's. The source is displaced by two seeded Perlin fBm fields whose
//! amplitude grows with Scale, Refraction and the image's shorter side; Detail
//! sets the octaves and Turbulence their persistence. Sampling is bilinear in
//! premultiplied RGBA with `quality` × `quality` supersamples, and edges
//! clamp. The displacement stays inside the host's halo of 1024 pixels, so on
//! very large images extreme Scale and Refraction values are cut off.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct Dents;

const INV_2_53: f64 = 1.0 / ((1_u64 << 53) as f64);
/// The halo the manifest declares, and the ceiling on every plan's halo.
const MAX_HALO_PX: u32 = 1024;
/// The shorter image side is divided by this to scale the amplitude.
const REFERENCE_SIDE: f64 = 256.0;
/// Pixels of amplitude per unit of `Refraction · Scale / 1000`.
const AMPLITUDE_PER_LEVEL: f64 = 0.012;
/// How far the noise is stretched before the octaves start: field 1 is 16,
/// field 2 is 32, and each octave adds one.
const FIELD_STRIDE: u64 = 16;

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

/// A finite `f32` parameter in `range`, or `default`.
fn finite_or(params: &Params, key: &str, default: f32, min: f32, max: f32) -> f64 {
    let raw = params.f32_or(key, default);
    if raw.is_finite() {
        f64::from(raw.clamp(min, max))
    } else {
        f64::from(default)
    }
}

/// The `scale` parameter, 0–200 (default 25).
fn scale(params: &Params) -> f64 {
    finite_or(params, "scale", 25.0, 0.0, 200.0)
}

/// The `refraction` parameter, 0–200 (default 50).
fn refraction(params: &Params) -> f64 {
    finite_or(params, "refraction", 50.0, 0.0, 200.0)
}

/// The `detail` parameter, 0–100 (default 10).
fn detail(params: &Params) -> f64 {
    finite_or(params, "detail", 10.0, 0.0, 100.0)
}

/// The `turbulence` parameter, 0–100 (default 10).
fn turbulence(params: &Params) -> f64 {
    finite_or(params, "turbulence", 10.0, 0.0, 100.0)
}

/// The `angle` parameter in degrees, −180 to 180 (default 0).
fn angle(params: &Params) -> f64 {
    finite_or(params, "angle", 0.0, -180.0, 180.0)
}

/// The `quality` parameter, 1–8 supersamples per side (default 1).
fn quality(params: &Params) -> i32 {
    params.i32_or("quality", 1).clamp(1, 8)
}

/// `min(W, H) / 256`: how much the shorter image side scales the amplitude.
fn unit(ctx: &OperationContext) -> f64 {
    f64::from(ctx.doc_width.min(ctx.doc_height)) / REFERENCE_SIDE
}

/// The displacement amplitude in pixels.
fn amplitude(ctx: &OperationContext, params: &Params) -> f64 {
    AMPLITUDE_PER_LEVEL * refraction(params) * scale(params) * unit(ctx)
}

/// The number of fBm octaves, 1–8.
fn octaves(params: &Params) -> u32 {
    (math::round(detail(params) * 8.0 / 100.0) as i32).clamp(1, 8) as u32
}

/// The fBm persistence, `0.3 + Turbulence / 100`.
fn persistence(params: &Params) -> f64 {
    0.3 + turbulence(params) / 100.0
}

/// `Σ p^o` over the octaves: the sum of an fBm's amplitudes, its reach.
fn amplitude_sum(octave_count: u32, persistence: f64) -> f64 {
    let mut sum = 0.0;
    let mut weight = 1.0;
    for _ in 0..octave_count {
        sum += weight;
        weight *= persistence;
    }
    sum
}

/// Pixels of input the plan needs on each side: three quarters of the reach
/// of the displacement, two more for bilinear sampling, capped by the manifest.
fn halo(ctx: &OperationContext, params: &Params) -> u32 {
    let reach = amplitude(ctx, params) * 0.75 * amplitude_sum(octaves(params), persistence(params));
    let pixels = math::ceil(reach) as i64 + 2;
    pixels.clamp(0, i64::from(MAX_HALO_PX)) as u32
}

/// A uniform draw in `0..1` from a SplitMix64 result.
fn uniform(h: u64) -> f64 {
    ((h >> 11) as f64) * INV_2_53
}

/// The unit gradient at lattice point `(i, j)`, at a seeded angle.
fn gradient(seed: u64, field: u64, i: i32, j: i32) -> (f64, f64) {
    let key = (i as i64 as u64) ^ splitmix64(j as i64 as u64);
    let h = splitmix64(seed ^ splitmix64(field ^ splitmix64(key)));
    let theta = core::f64::consts::TAU * uniform(h);
    (math::cos(theta), math::sin(theta))
}

/// The smoothstep `t³(t(6t − 15) + 10)`, zero slope at both ends.
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Seeded 2D Perlin gradient noise: 0 on every lattice point, at most the
/// square root of a half in magnitude between them.
fn perlin(seed: u64, field: u64, x: f64, y: f64) -> f64 {
    let cell_x = math::floor(x);
    let cell_y = math::floor(y);
    let (fx, fy) = (x - cell_x, y - cell_y);
    let (i, j) = (cell_x as i32, cell_y as i32);
    let g00 = gradient(seed, field, i, j);
    let g10 = gradient(seed, field, i + 1, j);
    let g01 = gradient(seed, field, i, j + 1);
    let g11 = gradient(seed, field, i + 1, j + 1);
    let n00 = g00.0 * fx + g00.1 * fy;
    let n10 = g10.0 * (fx - 1.0) + g10.1 * fy;
    let n01 = g01.0 * fx + g01.1 * (fy - 1.0);
    let n11 = g11.0 * (fx - 1.0) + g11.1 * (fy - 1.0);
    let u = fade(fx);
    let v = fade(fy);
    let top = n00 + u * (n10 - n00);
    let bottom = n01 + u * (n11 - n01);
    top + v * (bottom - top)
}

/// Fractal Brownian motion: `octaves` octaves of [`perlin`], each twice the
/// frequency and `persistence` times weaker, over its own noise field.
fn fbm(seed: u64, field: u64, x: f64, y: f64, octave_count: u32, persistence: f64) -> f64 {
    let mut sum = 0.0;
    let mut weight = 1.0;
    let mut frequency = 1.0;
    for octave in 0..octave_count {
        let noise = perlin(
            seed,
            field * FIELD_STRIDE + u64::from(octave),
            x * frequency,
            y * frequency,
        );
        sum += weight * noise;
        weight *= persistence;
        frequency *= 2.0;
    }
    sum
}

/// The straight RGBA8 pixel as premultiplied `f64` channels.
fn premultiplied(rgba: [u8; 4]) -> [f64; 4] {
    let alpha = f64::from(rgba[3]) / 255.0;
    [
        f64::from(rgba[0]) * alpha,
        f64::from(rgba[1]) * alpha,
        f64::from(rgba[2]) * alpha,
        f64::from(rgba[3]),
    ]
}

/// One premultiplied sample of `src` at tile position `(px, py)`, where pixel
/// `(i, j)` has its center at `(i + 0.5, j + 0.5)`.
fn sample(src: &TileView, px: f64, py: f64) -> [f64; 4] {
    let grid_x = px - 0.5;
    let grid_y = py - 0.5;
    let x0 = math::floor(grid_x) as i32;
    let y0 = math::floor(grid_y) as i32;
    let (tx, ty) = (grid_x - f64::from(x0), grid_y - f64::from(y0));
    let a = premultiplied(src.rgba8(x0, y0));
    let b = premultiplied(src.rgba8(x0 + 1, y0));
    let c = premultiplied(src.rgba8(x0, y0 + 1));
    let d = premultiplied(src.rgba8(x0 + 1, y0 + 1));
    let mut out = [0.0f64; 4];
    for channel in 0..4 {
        let top = a[channel] + tx * (b[channel] - a[channel]);
        let bottom = c[channel] + tx * (d[channel] - c[channel]);
        out[channel] = top + ty * (bottom - top);
    }
    out
}

impl EffectPlugin for Dents {
    fn plan_render(&self, ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        let halo = if scale(params) <= 0.0 || refraction(params) <= 0.0 {
            0
        } else {
            halo(ctx, params)
        };
        Ok(RenderPlan::cpu_tiles(
            halo,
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
        let amplitude = amplitude(ctx, params);
        if scale(params) <= 0.0 || refraction(params) <= 0.0 || amplitude <= 0.0 {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    dst.set_rgba8(x, y, src.rgba8(x as i32, y as i32));
                }
            }
            return Ok(());
        }

        let seed = effective_seed(ctx, params);
        let octave_count = octaves(params);
        let persistence = persistence(params);
        // The halo the host gave the tile, less the two pixels bilinear
        // sampling reads beyond it, is as far as a sample may travel.
        let limit = (i64::from(src.halo()) - 2).max(0) as f64;
        let theta = angle(params) * core::f64::consts::PI / 180.0;
        let (cos_theta, sin_theta) = (math::cos(theta), math::sin(theta));
        let inv_scale = 1.0 / scale(params);
        let samples = quality(params);
        let count = (samples * samples) as f64;
        let origin = (f64::from(dst.origin_x()), f64::from(dst.origin_y()));

        for y in 0..dst.height() {
            let gy = dst.origin_y() + y;
            for x in 0..dst.width() {
                let gx = dst.origin_x() + x;
                let mut acc = [0.0f64; 4];
                for b in 0..samples {
                    let sy = f64::from(gy) + (f64::from(b) + 0.5) / f64::from(samples);
                    for a in 0..samples {
                        let sx = f64::from(gx) + (f64::from(a) + 0.5) / f64::from(samples);
                        let nx = (sx * cos_theta + sy * sin_theta) * inv_scale;
                        let ny = (-sx * sin_theta + sy * cos_theta) * inv_scale;
                        let dx = (amplitude * fbm(seed, 1, nx, ny, octave_count, persistence))
                            .clamp(-limit, limit);
                        let dy = (amplitude * fbm(seed, 2, nx, ny, octave_count, persistence))
                            .clamp(-limit, limit);
                        let found = sample(src, sx + dx - origin.0, sy + dy - origin.1);
                        for channel in 0..4 {
                            acc[channel] += found[channel];
                        }
                    }
                }

                let mean = [
                    acc[0] / count,
                    acc[1] / count,
                    acc[2] / count,
                    acc[3] / count,
                ];
                let alpha = math::round(mean[3]).clamp(0.0, 255.0);
                let color = if alpha <= 0.0 {
                    [0.0, 0.0, 0.0]
                } else {
                    [
                        mean[0] * 255.0 / alpha,
                        mean[1] * 255.0 / alpha,
                        mean[2] * 255.0 / alpha,
                    ]
                };
                dst.set_rgba8(
                    x,
                    y,
                    [
                        math::round(color[0]).clamp(0.0, 255.0) as u8,
                        math::round(color[1]).clamp(0.0, 255.0) as u8,
                        math::round(color[2]).clamp(0.0, 255.0) as u8,
                        alpha as u8,
                    ],
                );
            }
        }

        Ok(())
    }
}

export_effect!(Dents);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    fn context(width: u32, height: u32) -> OperationContext {
        OperationContext {
            doc_width: width,
            doc_height: height,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed: 0,
            dpi_x: 96.0,
            dpi_y: 96.0,
        }
    }

    fn params_with(pairs: &[(&str, f64)]) -> Params {
        let mut params = Params::new();
        for (key, value) in pairs {
            params.set(key, openpdnr_plugin_sdk::Value::Float32(*value as f32));
        }
        params
    }

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("dents", true)
            .float("scale", "param.scale", 0.0, 200.0, 25.0)
            .float("refraction", "param.refraction", 0.0, 200.0, 50.0)
            .float("detail", "param.detail", 0.0, 100.0, 10.0)
            .float("turbulence", "param.turbulence", 0.0, 100.0, 10.0)
            .angle("angle", "param.angle", 0.0)
            .int("quality", "param.quality", 1, 8, 1)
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
            "menu.dents",
            "param.angle",
            "param.detail",
            "param.quality",
            "param.randomize",
            "param.refraction",
            "param.scale",
            "param.turbulence",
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
    fn halo_matches_the_formula() {
        let ctx = context(600, 300);
        // Scale 25, Refraction 50, Detail 10, Turbulence 10: one octave.
        let default = params_with(&[
            ("scale", 25.0),
            ("refraction", 50.0),
            ("detail", 10.0),
            ("turbulence", 10.0),
        ]);
        assert_eq!(octaves(&default), 1);
        assert_eq!(halo(&ctx, &default), 16);

        // Scale 10, Refraction 80, Detail 50, Turbulence 50: four octaves.
        let second = params_with(&[
            ("scale", 10.0),
            ("refraction", 80.0),
            ("detail", 50.0),
            ("turbulence", 50.0),
        ]);
        assert_eq!(octaves(&second), 4);
        assert_eq!(halo(&ctx, &second), 27);
    }

    /// A 6 × 4 tile of a fixed pattern, for the identity checks.
    const TILE: [u8; 6 * 4 * 4] = {
        let mut out = [0_u8; 6 * 4 * 4];
        let mut index = 0;
        while index < out.len() {
            out[index] = index as u8;
            index += 1;
        }
        out
    };

    fn tile() -> TileView<'static> {
        let region = openpdnr_plugin_sdk::wit::TileRegion {
            out_x: 0,
            out_y: 0,
            out_w: 6,
            out_h: 4,
            halo: 0,
        };
        let Ok(view) = TileView::from_wit(region, &TILE) else {
            panic!("the tile does not match its region");
        };
        view
    }

    fn identity(params: Params) {
        let src = tile();
        let mut dst = TileMut::new(0, 0, 6, 4);
        Dents
            .render_tile(&context(600, 300), &params, None, &src, &mut dst)
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(dst.into_bytes(), TILE, "the tile changed");
    }

    #[test]
    fn zero_refraction_is_identity() {
        identity(params_with(&[("refraction", 0.0)]));
    }

    #[test]
    fn zero_scale_is_identity() {
        identity(params_with(&[("scale", 0.0)]));
    }

    #[test]
    fn a_sample_at_a_pixel_center_is_that_pixel() {
        let src = tile();
        for (x, y) in [(0, 0), (1, 0), (1, 1)] {
            let found = sample(&src, f64::from(x) + 0.5, f64::from(y) + 0.5);
            assert_eq!(found, premultiplied(src.rgba8(x, y)));
        }
    }

    #[test]
    fn perlin_is_zero_on_lattice_points() {
        for (i, j) in [(-3, 2), (0, 0), (1, -7), (12, 12), (64, 3)] {
            for field in [1_u64, 2_u64] {
                for seed in [0_u64, 0x9e37_79b9_7f4a_7c15, u64::MAX] {
                    let value = perlin(seed, field, f64::from(i), f64::from(j));
                    assert_eq!(value, 0.0, "perlin at ({i}, {j}) is {value}");
                }
            }
        }
    }

    #[test]
    fn perlin_is_bounded() {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        for _ in 0..4096 {
            state = splitmix64(state);
            let x = ((state >> 11) as f64) * INV_2_53 * 40.0 - 20.0;
            state = splitmix64(state);
            let y = ((state >> 11) as f64) * INV_2_53 * 40.0 - 20.0;
            for field in [1_u64, 2_u64] {
                for seed in [0_u64, 7, u64::MAX] {
                    let value = perlin(seed, field, x, y);
                    assert!(
                        value.abs() <= 0.75,
                        "perlin({seed}, {field}, {x}, {y}) is {value}"
                    );
                }
            }
        }
    }

    #[test]
    fn noise_depends_on_seed_and_field() {
        let (x, y) = (3.25, -1.5);
        let base = perlin(11, 16, x, y);
        assert_ne!(base, perlin(12, 16, x, y), "another seed reads the same");
        assert_ne!(
            base,
            perlin(11, 32, x, y),
            "the second field reads the same"
        );
        assert!(
            fbm(11, 1, x, y, 3, 0.5) != fbm(11, 2, x, y, 3, 0.5),
            "the two fBm fields agree"
        );
        assert!(fbm(11, 1, x, y, 3, 0.5).abs() <= 0.75 * (1.0 + 0.5 + 0.25));
    }
}
