//! Bokeh Blur: a lens blur over a disk (Paint.NET 5.2 references 478–490 and
//! 1075–1082).
//!
//! The disk is a sum of separable complex Gaussian kernels (Kleber Garcia's
//! circular separable convolution, the generator tables for 1 to 5
//! components): component `c` filters rows and then columns with
//! `f(x) = exp(bₓ·x²)·e^{i·aₓ·x²}`, and the disk is `Σ A·Re + B·Im` of the
//! result, normalized to a unit sum. The taps span `−⌊Radius⌋..=⌊Radius⌋`
//! with `x = (1 + t)·d / Radius`, `t` being the transition band. Quality 1
//! uses one component with `t = 0.385`, Quality 3 three components and
//! Quality 5 and 10 five, all with `t = 0.2` (references 488, 478, 490 and
//! 489; Quality 2 and 4 are not measured and use two and four components).
//!
//! The filter runs in linear light (IEC 61966-2-1): each straight linear color
//! is raised to `1 + Gamma Boost` and multiplied by alpha, alpha itself stays
//! linear, and the filtered color is divided by the filtered alpha before it
//! is clamped and takes the root. The border is mirrored.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct BokehBlur;

fn finite_or(value: f32, default: f64) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        default
    }
}

/// The `radius` parameter, 0 to 300 pixels (default 25).
fn radius(params: &Params) -> f64 {
    finite_or(params.f32_or("radius", 25.0), 25.0).clamp(0.0, 300.0)
}

/// The exponent applied to linear colors: `1 + Gamma Boost`, with Gamma Boost
/// from −0.99 to 2 (default 0).
fn exponent(params: &Params) -> f64 {
    1.0 + finite_or(params.f32_or("gamma_boost", 0.0), 0.0).clamp(-0.99, 2.0)
}

/// One component's `[a, b, A, B]`: the phase and decay of
/// `exp(b·x²)·e^{i·a·x²}` and the weights of its real and imaginary parts.
type Component = [f64; 4];

const ONE: [Component; 1] = [[1.624835, -0.862325, 0.767583, 1.862321]];
const TWO: [Component; 2] = [
    [5.268909, -0.886528, 0.411259, -0.548794],
    [1.558213, -1.960518, 0.513282, 4.561110],
];
const THREE: [Component; 3] = [
    [5.043495, -2.176490, 1.621035, -2.105439],
    [9.027613, -1.019306, -0.280860, -0.162882],
    [1.597273, -2.815110, -0.366471, 10.300301],
];
const FOUR: [Component; 4] = [
    [1.553635, -4.338459, -5.767909, 46.164397],
    [4.693183, -3.839993, 9.795391, 15.227561],
    [8.178137, -2.791880, -3.048324, 0.302959],
    [12.328289, -1.342190, 0.010001, 0.244650],
];
const FIVE: [Component; 5] = [
    [1.685979, -4.892608, -22.356787, 85.912460],
    [4.998496, -4.711870, 35.918936, -28.875618],
    [8.244168, -4.052795, -13.212253, -1.578428],
    [11.900859, -2.929212, 0.507991, 1.816328],
    [16.116382, -1.512961, 0.138051, -0.010000],
];

/// The components and transition band for the `quality` parameter (1 to 10,
/// default 3).
fn components(params: &Params) -> (&'static [Component], f64) {
    match params.i32_or("quality", 3).clamp(1, 10) {
        1 => (&ONE, 0.385),
        2 => (&TWO, 0.2),
        3 => (&THREE, 0.2),
        4 => (&FOUR, 0.2),
        _ => (&FIVE, 0.2),
    }
}

/// A complex number as `(re, im)`.
type Complex = (f64, f64);

/// The taps of one component, from `−⌊radius⌋` to `⌊radius⌋`.
fn taps(component: &Component, radius: f64, band: f64) -> Vec<Complex> {
    let n = math::floor(radius) as i32;
    let [a, b, _, _] = *component;
    (-n..=n)
        .map(|d| {
            let x = (1.0 + band) * f64::from(d) / radius;
            let x2 = x * x;
            let m = math::exp(b * x2);
            (m * math::cos(a * x2), m * math::sin(a * x2))
        })
        .collect()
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

impl EffectPlugin for BokehBlur {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            math::floor(radius(params)) as u32,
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
        let (out_w, out_h) = (dst.width() as i32, dst.height() as i32);
        if radius < 1.0 {
            for y in 0..out_h {
                for x in 0..out_w {
                    dst.set_rgba8(x as u32, y as u32, src.rgba8(x, y));
                }
            }
            return Ok(());
        }
        let p = exponent(params);
        let (comps, band) = components(params);
        let n = math::floor(radius) as i32;
        let lut = srgb_to_linear_lut();
        let boosted: [f64; 256] = core::array::from_fn(|i| math::pow(lut[i], p));
        // The stage: each pixel of the tile and its halo, as boosted
        // premultiplied colors and linear alpha.
        let stage_w = (out_w + 2 * n) as usize;
        let stage_h = (out_h + 2 * n) as usize;
        let mut stage = vec![[0.0_f64; 4]; stage_w * stage_h];
        for (yi, y) in (-n..out_h + n).enumerate() {
            for (xi, x) in (-n..out_w + n).enumerate() {
                let [cr, cg, cb, ca] = src.rgba8(x, y);
                let alpha = f64::from(ca) / 255.0;
                let c = |v: u8| boosted[usize::from(v)] * alpha;
                stage[yi * stage_w + xi] = [c(cr), c(cg), c(cb), alpha];
            }
        }
        let (ow, oh) = (out_w as usize, out_h as usize);
        let width = (2 * n + 1) as usize;
        let mut total = vec![[0.0_f64; 4]; ow * oh];
        let mut norm = 0.0;
        let mut rows = vec![[(0.0_f64, 0.0_f64); 4]; ow * stage_h];
        for component in comps {
            let f = taps(component, radius, band);
            let [_, _, wa, wb] = *component;
            // Rows: complex filter of the real stage.
            for y in 0..stage_h {
                for x in 0..ow {
                    let mut acc = [(0.0, 0.0); 4];
                    let line = &stage[y * stage_w + x..y * stage_w + x + width];
                    for (px, &(fr, fi)) in line.iter().zip(&f) {
                        for c in 0..4 {
                            acc[c].0 += fr * px[c];
                            acc[c].1 += fi * px[c];
                        }
                    }
                    rows[y * ow + x] = acc;
                }
            }
            // Columns: complex filter of the complex rows, then `A·Re + B·Im`.
            for y in 0..oh {
                for x in 0..ow {
                    let mut acc = [(0.0, 0.0); 4];
                    for (k, &(fr, fi)) in f.iter().enumerate() {
                        let v = &rows[(y + k) * ow + x];
                        for c in 0..4 {
                            acc[c].0 += fr * v[c].0 - fi * v[c].1;
                            acc[c].1 += fr * v[c].1 + fi * v[c].0;
                        }
                    }
                    let t = &mut total[y * ow + x];
                    for c in 0..4 {
                        t[c] += wa * acc[c].0 + wb * acc[c].1;
                    }
                }
            }
            let (sr, si) = f
                .iter()
                .fold((0.0, 0.0), |(r, i), &(fr, fi)| (r + fr, i + fi));
            norm += wa * (sr * sr - si * si) + wb * (2.0 * sr * si);
        }
        for y in 0..oh {
            for x in 0..ow {
                let t = total[y * ow + x];
                let alpha = t[3] / norm;
                let color = |s: f64| {
                    if alpha == 0.0 {
                        0
                    } else {
                        linear_to_srgb_u8(math::pow((s / norm / alpha).max(0.0), 1.0 / p))
                    }
                };
                let a8 = math::round(alpha.clamp(0.0, 1.0) * 255.0) as u8;
                dst.set_rgba8(
                    x as u32,
                    y as u32,
                    [color(t[0]), color(t[1]), color(t[2]), a8],
                );
            }
        }
        Ok(())
    }
}

export_effect!(BokehBlur);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("bokeh-blur", true)
            .float("radius", "param.radius", 0.0, 300.0, 25.0)
            .float("gamma_boost", "param.gamma_boost", -0.99, 2.0, 0.0)
            .int("quality", "param.quality", 1, 10, 3)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn the_taps_are_symmetric_and_span_the_radius() {
        let f = taps(&THREE[0], 25.0, 0.2);
        assert_eq!(f.len(), 51);
        assert_eq!(f[25], (1.0, 0.0));
        assert_eq!(f[0], f[50]);
        // At the edge, x = 1.2.
        let m = math::exp(THREE[0][1] * 1.44);
        assert!((f[50].0 - m * math::cos(THREE[0][0] * 1.44)).abs() < 1e-12);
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
            "menu.bokeh_blur",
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
            assert_eq!(
                json_object_keys(text),
                expected_keys,
                "catalog {lang} has mismatched keys"
            );
        }
    }
}
