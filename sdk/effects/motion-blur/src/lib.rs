//! Motion Blur: a Gaussian blur along one direction (Paint.NET 5.2 references
//! 416–430).
//!
//! Model fitted to the references: a Gaussian integrated along the direction
//! through bilinear samples, in premultiplied linear light (IEC 61966-2-1).
//! Centered (the default) spreads it over `±Distance / 2` with `σ = Distance /
//! 6`; unchecked, the blur trails behind each pixel over `[0, Distance]` with
//! `σ = Distance / 3`. Edge Behavior is the border the host fills: Clamp, Wrap,
//! Mirror (the edge pixel repeated), or Transparent. At exactly ±180° centered,
//! and ±90° trailing, Paint.NET 5.2 also raises the alpha (by up to 39 levels
//! on references 420 and 421); that is not reproduced.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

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

/// The positions along the direction and their normalized weights. Trailing
/// taps have negative positions: they read behind the pixel.
fn taps(distance: f64, centered: bool) -> Vec<(f64, f64)> {
    let sigma = if centered {
        distance / 6.0
    } else {
        distance / 3.0
    };
    // Fine enough that the sum approaches the integral: σ / 8, at most 1 pixel.
    let step = (sigma / 8.0).min(1.0);
    // The ±3σ cut, but never past the reach (`ceil` could step over it).
    let reach = if centered { distance / 2.0 } else { distance };
    let count = (math::ceil(3.0 * sigma / step) as i32).min((reach / step) as i32);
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

fn linear_to_srgb_u8(linear: f64) -> u8 {
    let v = linear.clamp(0.0, 1.0);
    let s = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * math::pow(v, 1.0 / 2.4) - 0.055
    };
    math::round(s * 255.0).clamp(0.0, 255.0) as u8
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
        let radians = angle(params) * core::f64::consts::PI / 180.0;
        let (ux, uy) = (math::cos(radians), -math::sin(radians));
        let taps = taps(distance, centered);
        let lut = srgb_to_linear_lut();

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
        let last_x = (stage_w - 1) as f64;
        let last_y = (stage_h - 1) as f64;
        let sample = |x: f64, y: f64| -> [f64; 4] {
            let x = x.clamp(0.0, last_x);
            let y = y.clamp(0.0, last_y);
            let (x0, y0) = (math::floor(x), math::floor(y));
            let (fx, fy) = (x - x0, y - y0);
            let (x0, y0) = (x0 as usize, y0 as usize);
            let x1 = (x0 + 1).min(stage_w - 1);
            let y1 = (y0 + 1).min(stage_h - 1);
            let p00 = stage[y0 * stage_w + x0];
            let p10 = stage[y0 * stage_w + x1];
            let p01 = stage[y1 * stage_w + x0];
            let p11 = stage[y1 * stage_w + x1];
            core::array::from_fn(|c| {
                (p00[c] * (1.0 - fx) + p10[c] * fx) * (1.0 - fy)
                    + (p01[c] * (1.0 - fx) + p11[c] * fx) * fy
            })
        };

        for y in 0..out_h {
            for x in 0..out_w {
                let (cx, cy) = (f64::from(x + halo), f64::from(y + halo));
                let mut acc = [0.0_f64; 4];
                for &(t, weight) in &taps {
                    let px = sample(cx + t * ux, cy + t * uy);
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
    use openpdnr_plugin_sdk::ui::UiBuilder;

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
