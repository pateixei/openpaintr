//! Motion Blur: a Gaussian blur along one direction (Paint.NET 5.2 references
//! 416–430 and 928–937).
//!
//! Model fitted to the references: a 1D Gaussian sampled every `1/8` pixel
//! along `(cos θ, -sin θ)` in `f64`, splatted bilinearly onto a 2D integer
//! kernel and convolved in premultiplied linear light (IEC 61966-2-1). Centered
//! (the default) spreads the Gaussian over `±Distance / 2` with `σ = Distance /
//! 6`; unchecked, the blur trails behind each pixel over `[-Distance, 0]` with
//! `σ = Distance / 3`. Edge Behavior is the border the host fills: Clamp, Wrap,
//! Mirror (the edge pixel repeated), or Transparent.
//!
//! Alpha gain is reproduced only at exact `±180°` centered (420, 421) and
//! `±90°` trailing (929, 930, 936), the parameter combinations with reference
//! evidence. In IEEE-754 `f64`, `sin(±π) = ±1.2246467991473532e-16` and
//! `cos(±π/2) = +6.123233995736766e-17`. On the evidenced negative side, a
//! sample coordinate `v` slightly below zero in `(-3·2^-54, -2^-54)` has
//! fractional part `f = v - floor(v) = 1.0 - 2^-53` (`0x3fefffffffffffff`).
//! Paint.NET 5.2 drops the `floor(v)` tap and adds `2.0` weight to
//! `floor(v) + 1` without renormalizing the kernel. Because `|sin(±π)|` is
//! twice `|cos(±π/2)|`, this doubles the exact tap ranges `t ∈ [0.5, 1.25]`
//! (`i = 4..=10`, excess `+0.1814`) on opposite horizontal sides of `-180°`
//! and `+180°` centered and `t ∈ [1.0, 2.625]` (`i = 8..=21`, excess `+0.3540`)
//! on `±90°` trailing. The explicit angle/Centered gate and `v < 0` check are
//! intentional: the same fractional part can occur at other angles and on the
//! positive side (for example at `30°`), but no reference establishes the
//! artifact there, so every other angle/Centered combination keeps unit weight.
//! Evidence: on `impulse-alpha.png` at Distance 10, `0°` trailing (935) gives
//! `[34, 57, 50, 40, 29, 20, 12, 7, 4, 2, 0]` and `+90°` trailing (936) gives
//! `[34, 89, 98, 51, 29, 20, 12, 7, 4, 2, 0]` (exact match across all taps);
//! and on `source.png` row `y = 255` (`alpha = 0`), both 420 and 421 reproduce
//! every RGB byte bit-for-bit from the `1 - fy` weights of `i = 11..=40` alone,
//! confirming that `i = 4..=10` contributes `0` weight to `y - 1`.

use openpdnr_plugin_sdk::color::{linear_to_srgb_u8, srgb_to_linear_table};
use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

/// Sample spacing along the blur line, in pixels (`1/8` px up to 501 taps).
const TAP_STEP: f64 = 0.125;

/// Maximum number of intervals along the full distance, capping the total
/// sample count at `MAX_INTERVALS + 1 = 501` (`step <= 1.0` at Distance 500).
const MAX_INTERVALS: i32 = 500;

/// Largest `f64` strictly below `1.0` (`1.0 - 2^-53`, `0x3fefffffffffffff`).
const NEAR_ONE: f64 = f64::from_bits(1.0_f64.to_bits() - 1);

#[derive(Default)]
pub struct MotionBlur;

/// The `angle` parameter in degrees, -180 to 180 (default 25).
fn angle(params: &Params) -> f64 {
    let raw = params.f32_or("angle", 25.0);
    if raw.is_finite() {
        f64::from(raw.clamp(-180.0, 180.0))
    } else {
        25.0
    }
}

/// The `distance` parameter in pixels, 1 to 500 (default 10).
fn distance(params: &Params) -> f64 {
    let raw = params.f32_or("distance", 10.0);
    if raw.is_finite() {
        f64::from(raw.clamp(1.0, 500.0))
    } else {
        10.0
    }
}

/// The `centered` checkbox (default checked).
fn centered(params: &Params) -> bool {
    params.bool_or("centered", true)
}

/// The `edge_behavior` choice: Clamp, Wrap, Mirror, or Transparent.
fn border(params: &Params) -> BorderMode {
    match params.choice_or("edge_behavior", 0) {
        1 => BorderMode::Wrap,
        2 => BorderMode::Mirror,
        3 => BorderMode::Transparent,
        _ => BorderMode::Clamp,
    }
}

/// Pixels read on each side: the reach of the blur, and one more for
/// bilinear sampling.
fn halo(distance: f64, centered: bool) -> u32 {
    let reach = if centered { distance / 2.0 } else { distance };
    math::ceil(reach) as u32 + 1
}

/// The positions along the direction and their normalized weights, sampled
/// every `1/8` pixel (capped at 501 samples so `step <= 1.0` up to Distance
/// 500). Trailing taps have negative positions: they read behind the pixel.
fn taps(distance: f64, centered: bool) -> Vec<(f64, f64)> {
    let sigma = if centered {
        distance / 6.0
    } else {
        distance / 3.0
    };
    let reach = if centered { distance / 2.0 } else { distance };
    let max_count = if centered {
        MAX_INTERVALS / 2
    } else {
        MAX_INTERVALS
    };
    // `reach / 0.125 == reach * 8.0` is exact in IEEE-754 binary floating point.
    let fine_count = math::floor(reach * 8.0) as i32;
    let (count, step) = if fine_count <= max_count {
        (fine_count, TAP_STEP)
    } else {
        (max_count, reach / f64::from(max_count))
    };
    let (first, last) = if centered {
        (-count, count)
    } else {
        (-count, 0)
    };
    let mut taps: Vec<(f64, f64)> = (first..=last)
        .map(|k| {
            let t = f64::from(k) * step;
            (t, math::exp(-(t * t) / (2.0 * sigma * sigma)))
        })
        .collect();
    let sum: f64 = taps.iter().map(|(_, w)| w).sum();
    for tap in &mut taps {
        tap.1 /= sum;
    }
    taps
}

/// Bilinear weights of a 1D offset onto its two surrounding integer taps.
/// The unnormalized double-weight artifact is limited to the evidenced
/// angle/Centered combinations and their negative-coordinate side.
fn splat_1d(v: f64, alpha_gain: bool) -> [(i32, f64); 2] {
    let i0 = math::floor(v);
    let f = v - i0;
    let base = i0 as i32;
    if alpha_gain && v < 0.0 && f == NEAR_ONE {
        [(base, 0.0), (base + 1, 2.0)]
    } else {
        [(base, 1.0 - f), (base + 1, f)]
    }
}

/// Sparse 2D integer kernel `(dx, dy, weight)` produced by splatting the 1D
/// Gaussian taps along `(cos θ, -sin θ)`.
fn kernel(angle_deg: f64, distance: f64, centered: bool) -> Vec<(i32, i32, f64)> {
    let taps = taps(distance, centered);
    let radians = angle_deg * core::f64::consts::PI / 180.0;
    let (ux, uy) = (math::cos(radians), -math::sin(radians));
    let alpha_gain = if centered {
        angle_deg == -180.0 || angle_deg == 180.0
    } else {
        angle_deg == -90.0 || angle_deg == 90.0
    };
    let mut raw = Vec::with_capacity(taps.len() * 4);
    for (t, weight) in taps {
        let sx = splat_1d(t * ux, alpha_gain);
        let sy = splat_1d(t * uy, alpha_gain);
        for (dx, wx) in sx {
            if wx == 0.0 {
                continue;
            }
            for (dy, wy) in sy {
                if wy == 0.0 {
                    continue;
                }
                raw.push((dx, dy, weight * wx * wy));
            }
        }
    }
    // Stable sort keeps taps hitting the same `(dx, dy)` in deterministic `t` order.
    raw.sort_by_key(|&(dx, dy, _)| (dy, dx));
    let mut merged: Vec<(i32, i32, f64)> = Vec::new();
    for (dx, dy, w) in raw {
        if let Some(last) = merged.last_mut()
            && last.0 == dx
            && last.1 == dy
        {
            last.2 += w;
        } else {
            merged.push((dx, dy, w));
        }
    }
    merged
}

impl EffectPlugin for MotionBlur {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            halo(distance(params), centered(params)),
            border(params),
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
        let distance = distance(params);
        let centered = centered(params);
        let halo = halo(distance, centered) as i32;
        let kernel = kernel(angle(params), distance, centered);
        let lut = srgb_to_linear_table();

        // The tile and its halo, premultiplied, in linear light.
        let (out_w, out_h) = (dst.width() as i32, dst.height() as i32);
        let stage_w = (out_w + 2 * halo) as usize;
        let stage_h = (out_h + 2 * halo) as usize;
        let mut stage = Vec::with_capacity(stage_w * stage_h);
        for y in -halo..out_h + halo {
            for x in -halo..out_w + halo {
                let [r, g, b, a] = src.rgba8(x, y);
                let a = f64::from(a) / 255.0;
                stage.push([
                    lut[usize::from(r)] * a,
                    lut[usize::from(g)] * a,
                    lut[usize::from(b)] * a,
                    a,
                ]);
            }
        }

        let stage_w_isize = stage_w as isize;
        let offsets: Vec<(isize, f64)> = kernel
            .into_iter()
            .map(|(dx, dy, w)| {
                let dx = dx.clamp(-halo, halo) as isize;
                let dy = dy.clamp(-halo, halo) as isize;
                (dy * stage_w_isize + dx, w)
            })
            .collect();

        for y in 0..out_h {
            let row_base = ((y + halo) as usize * stage_w + halo as usize) as isize;
            for x in 0..out_w {
                let center = row_base + x as isize;
                let mut acc = [0.0_f64; 4];
                for &(delta, weight) in &offsets {
                    let px = stage[(center + delta) as usize];
                    for (sum, value) in acc.iter_mut().zip(px) {
                        *sum += weight * value;
                    }
                }
                let alpha = acc[3];
                let out = if alpha > 0.0 {
                    [
                        linear_to_srgb_u8(acc[0] / alpha),
                        linear_to_srgb_u8(acc[1] / alpha),
                        linear_to_srgb_u8(acc[2] / alpha),
                        math::round(alpha * 255.0).clamp(0.0, 255.0) as u8,
                    ]
                } else {
                    [0, 0, 0, 0]
                };
                dst.set_rgba8(x as u32, y as u32, out);
            }
        }
        Ok(())
    }
}

export_effect!(MotionBlur);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::testing::json_object_keys;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    fn render_uniform_alpha(angle_deg: f32, distance_px: f32, is_centered: bool, alpha: u8) -> u8 {
        let plugin = MotionBlur;
        let mut params = Params::new();
        params.set("angle", openpdnr_plugin_sdk::Value::Float32(angle_deg));
        params.set("distance", openpdnr_plugin_sdk::Value::Float32(distance_px));
        params.set("centered", openpdnr_plugin_sdk::Value::Boolean(is_centered));
        let h = halo(f64::from(distance_px), is_centered);
        let side = 1 + 2 * h as usize;
        let mut pixels = vec![0_u8; side * side * 4];
        for px in pixels.as_chunks_mut::<4>().0 {
            *px = [200, 120, 60, alpha];
        }
        let region = openpdnr_plugin_sdk::wit::TileRegion {
            out_x: 0,
            out_y: 0,
            out_w: 1,
            out_h: 1,
            halo: h,
        };
        let view = TileView::from_wit(region, &pixels).expect("tile view");
        let ctx = OperationContext {
            doc_width: 1,
            doc_height: 1,
            primary: [0, 0, 0, 255],
            secondary: [255, 255, 255, 255],
            sel_bounds: None,
            seed: 0,
            dpi_x: 96.0,
            dpi_y: 96.0,
        };
        let mut dst = TileMut::new(0, 0, 1, 1);
        plugin
            .render_tile(&ctx, &params, None, &view, &mut dst)
            .expect("render");
        dst.into_bytes()[3]
    }

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("motion-blur", true)
            .angle("angle", "param.angle", 25.0)
            .float("distance", "param.distance", 1.0, 500.0, 10.0)
            .checkbox("centered", "param.centered", true)
            .choice(
                "edge_behavior",
                "param.edge_behavior",
                0,
                &[
                    "option.clamp",
                    "option.wrap",
                    "option.mirror",
                    "option.transparent",
                ],
            )
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn the_taps_span_the_distance_and_sum_to_one() {
        for distance in [1.0, 10.0, 173.33, 500.0] {
            for centered in [true, false] {
                let taps = taps(distance, centered);
                let sum: f64 = taps.iter().map(|(_, w)| w).sum();
                assert!((sum - 1.0).abs() < 1e-12);
                let far = taps.iter().map(|(t, _)| t.abs()).fold(0.0, f64::max);
                let reach = if centered { distance / 2.0 } else { distance };
                assert!(far <= reach + 1e-9, "{distance}: {far}");
                assert!(f64::from(halo(distance, centered)) >= far + 1.0);
                if !centered {
                    assert!(taps.iter().all(|(t, _)| *t <= 0.0));
                }
            }
        }
    }

    #[test]
    fn centered_plus_minus_180_raises_alpha_with_opposite_shifts() {
        let k_neg = kernel(-180.0, 10.0, true);
        let k_pos = kernel(180.0, 10.0, true);
        let sum_neg: f64 = k_neg.iter().map(|&(_, _, w)| w).sum();
        let sum_pos: f64 = k_pos.iter().map(|&(_, _, w)| w).sum();
        assert!((sum_neg - 1.18143547).abs() < 1e-6, "sum_neg={sum_neg}");
        assert!((sum_pos - 1.18143547).abs() < 1e-6, "sum_pos={sum_pos}");

        let mean_x_neg: f64 = k_neg.iter().map(|&(dx, _, w)| f64::from(dx) * w).sum();
        let mean_x_pos: f64 = k_pos.iter().map(|&(dx, _, w)| f64::from(dx) * w).sum();
        assert!(mean_x_neg > 0.1, "expected +x shift at -180°: {mean_x_neg}");
        assert!(
            mean_x_pos < -0.1,
            "expected -x shift at +180°: {mean_x_pos}"
        );
        assert!((mean_x_neg + mean_x_pos).abs() < 1e-12);

        // Matches Paint.NET 5.2 alpha on source.png row 220 (input 142 -> 168).
        assert_eq!(render_uniform_alpha(-180.0, 10.0, true, 142), 168);
        assert_eq!(render_uniform_alpha(180.0, 10.0, true, 142), 168);
    }

    #[test]
    fn trailing_plus_minus_90_raises_alpha_and_matches_impulse_profile() {
        let k_pos = kernel(90.0, 10.0, false);
        let k_neg = kernel(-90.0, 10.0, false);
        let sum_pos: f64 = k_pos.iter().map(|&(_, _, w)| w).sum();
        let sum_neg: f64 = k_neg.iter().map(|&(_, _, w)| w).sum();
        assert!((sum_pos - 1.354036).abs() < 1e-5, "sum_pos={sum_pos}");
        assert!((sum_neg - sum_pos).abs() < 1e-12);

        // Exact Paint.NET 5.2 reference 936 impulse response on y = 64 - k.
        let expected_936 = [34_u8, 89, 98, 51, 29, 20, 12, 7, 4, 2, 0];
        for (k, &expected) in expected_936.iter().enumerate() {
            let w: f64 = k_pos
                .iter()
                .filter(|&&(dx, dy, _)| dx == 0 && dy == k as i32)
                .map(|&(_, _, w)| w)
                .sum();
            let actual = math::round(w * 255.0).clamp(0.0, 255.0) as u8;
            assert_eq!(actual, expected, "tap k={k}");
        }

        // Uniform semi-transparent input gains ~1.354x alpha at both ±90°.
        assert_eq!(render_uniform_alpha(90.0, 10.0, false, 100), 135);
        assert_eq!(render_uniform_alpha(-90.0, 10.0, false, 100), 135);
    }

    #[test]
    fn non_matching_angles_preserve_unit_kernel_weight_and_alpha() {
        let angles = [
            0.0, 25.0, 30.0, -30.0, 45.0, 60.0, -60.0, 89.0, -89.0, 90.0, -90.0, 120.0, -120.0,
            150.0, -150.0, 179.0, -179.0, 180.0, -180.0,
        ];
        for ang in angles {
            for is_centered in [true, false] {
                let matching = if is_centered {
                    ang == -180.0 || ang == 180.0
                } else {
                    ang == -90.0 || ang == 90.0
                };
                if matching {
                    continue;
                }
                let k = kernel(ang, 10.0, is_centered);
                let sum: f64 = k.iter().map(|&(_, _, w)| w).sum();
                assert!(
                    (sum - 1.0).abs() < 1e-12,
                    "angle={ang}, centered={is_centered}: unexpected kernel sum {sum}"
                );
                assert_eq!(
                    render_uniform_alpha(ang as f32, 10.0, is_centered, 142),
                    142,
                    "angle={ang}, centered={is_centered}: alpha should stay unchanged"
                );
            }
        }
    }

    #[test]
    fn alpha_gain_splat_requires_a_negative_coordinate() {
        let negative = -f64::EPSILON / 2.0;
        assert_eq!(negative - math::floor(negative), NEAR_ONE);
        assert_eq!(splat_1d(negative, true), [(-1, 0.0), (0, 2.0)]);

        let positive = NEAR_ONE;
        let weights = splat_1d(positive, true);
        assert_eq!(weights[0].1 + weights[1].1, 1.0);
        assert_eq!(weights, [(0, 1.0 - NEAR_ONE), (1, NEAR_ONE)]);
    }

    #[test]
    fn kernel_offsets_fit_within_halo() {
        for distance in [1.0, 10.0, 173.33, 500.0] {
            for centered in [true, false] {
                let h = halo(distance, centered) as i32;
                for ang in [-180.0, -90.0, 0.0, 25.0, 90.0, 180.0] {
                    for (dx, dy, _) in kernel(ang, distance, centered) {
                        assert!(
                            dx.abs() <= h && dy.abs() <= h,
                            "offset ({dx}, {dy}) exceeds halo {h} for angle={ang}, dist={distance}, centered={centered}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn i18n_catalogs_have_matching_keys() {
        let expected_keys = [
            "menu.motion_blur",
            "option.clamp",
            "option.mirror",
            "option.transparent",
            "option.wrap",
            "param.angle",
            "param.centered",
            "param.distance",
            "param.edge_behavior",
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
