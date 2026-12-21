//! Waves: ripples of ten shapes and seven waveforms (Paint.NET 5.2 references
//! 727–763).
//!
//! Fitted to the references: Amplitude and Wavelength are percentages of the
//! image's shorter side, as the references on the 200 × 160 `object.png`
//! confirm (1002, 1007, and 1009). With `(a, b)` a position relative to the
//! center, turned by `−Angle`, a pattern gives a coordinate `t` and a
//! direction, and the position reads the source moved by `Amplitude · f(t /
//! Wavelength + Phase / 360°)` along it:
//!
//! - Linear: `t = a`, moved along `b`. Linear squeeze: `t = a`, along `a`.
//! - Crossed: `a` moves by `f(b / λ)` and `b` by `f(a / λ)`.
//! - Radial: `t = r`, along the radius. Tangential: `t = r`, across it.
//! - Square rings: `t = max(|a|, |b|)`; Diamond rings: `t = (|a| + |b|) / √2`;
//!   both along the radius.
//! - Spiral: `t = r + Lobes · φ / 2π · λ`, along the radius, the amplitude
//!   times `(1 − Damping / 100)^(r / λ)`. Only Spiral and Angular use Lobes,
//!   and only Spiral uses Damping and the center, as only Spiral enables them
//!   in Paint.NET's dialog.
//!
//! The waveforms run over one period `p`: Sine `sin 2πp`; Triangle
//! `2 asin(sin 2πp) / π`; Sawtooth rising through zero; Square `+1` then
//! `−1`; Semicircle, a half circle up then down; Harmonics `(sin 2πp + sin 4πp
//! / 2 + sin 8πp / 4) / 3`; Stepped Sine `sin 2πp` rounded to quarters.
//!
//! - Angular: moved along the radius by `Amplitude · f(Lobes · φ / 2π + Phase
//!   / 360°)`, with `φ` the angle about the center (reference 1001, exact).
//!   Paint.NET's dialog disables Angle, Wavelength, and Damping for it.
//! - From Edges: `t` is the distance to the nearest edge of the image,
//!   unrotated, moved toward the image's center by `Amplitude · f(t / λ +
//!   Phase / 360°)`. This is approximate.
//!
//! Sampling, Quality, and Edge Behavior (Reflect by default) follow `warp`.

use openpdnr_plugin_sdk::warp;

use core::f64::consts::{PI, TAU};

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, SourceRect,
    TileMut, TileRegion, TileView, export_effect, math,
};
use warp::{Edge, Warp};

#[derive(Default)]
pub struct Waves;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pattern {
    Linear,
    Radial,
    LinearSqueeze,
    Tangential,
    SquareRings,
    DiamondRings,
    Crossed,
    Angular,
    Spiral,
    FromEdges,
}

impl Pattern {
    fn from_choice(index: u32) -> Self {
        match index {
            1 => Self::Radial,
            2 => Self::LinearSqueeze,
            3 => Self::Tangential,
            4 => Self::SquareRings,
            5 => Self::DiamondRings,
            6 => Self::Crossed,
            7 => Self::Angular,
            8 => Self::Spiral,
            9 => Self::FromEdges,
            _ => Self::Linear,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waveform {
    Sine,
    Triangle,
    Sawtooth,
    Square,
    Semicircle,
    Harmonics,
    SteppedSine,
}

impl Waveform {
    fn from_choice(index: u32) -> Self {
        match index {
            1 => Self::Triangle,
            2 => Self::Sawtooth,
            3 => Self::Square,
            4 => Self::Semicircle,
            5 => Self::Harmonics,
            6 => Self::SteppedSine,
            _ => Self::Sine,
        }
    }

    /// The wave at `p` periods, from −1 to 1.
    fn at(self, p: f64) -> f64 {
        let frac = |v: f64| v - math::floor(v);
        match self {
            Self::Sine => math::sin(TAU * p),
            Self::Triangle => 2.0 / PI * math::asin(math::sin(TAU * p)),
            Self::Sawtooth => 2.0 * frac(p + 0.5) - 1.0,
            Self::Square => {
                if frac(p) < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            Self::Semicircle => {
                let x = 2.0 * frac(2.0 * p) - 1.0;
                let height = math::sqrt((1.0 - x * x).max(0.0));
                if frac(p) < 0.5 { height } else { -height }
            }
            Self::Harmonics => {
                (math::sin(TAU * p)
                    + math::sin(2.0 * TAU * p) / 2.0
                    + math::sin(4.0 * TAU * p) / 4.0)
                    / 3.0
            }
            Self::SteppedSine => math::round(math::sin(TAU * p) * 4.0) / 4.0,
        }
    }
}

struct WaveMap {
    pattern: Pattern,
    waveform: Waveform,
    amplitude: f64,
    wavelength: f64,
    lobes: f64,
    damping: f64,
    phase: f64,
    cos: f64,
    sin: f64,
    cx: f64,
    cy: f64,
    width: f64,
    height: f64,
}

fn finite_or(value: f32, default: f64) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        default
    }
}

impl WaveMap {
    fn new(ctx: &OperationContext, params: &Params) -> Self {
        let pattern = Pattern::from_choice(params.choice_or("pattern", 0));
        let (w, h) = (f64::from(ctx.doc_width), f64::from(ctx.doc_height));
        let unit = w.min(h) / 100.0;
        let spiral = pattern == Pattern::Spiral;
        let (x, y) = if spiral {
            (
                finite_or(params.f32_or("center_x", 0.0), 0.0).clamp(-2.0, 2.0),
                finite_or(params.f32_or("center_y", 0.0), 0.0).clamp(-2.0, 2.0),
            )
        } else {
            (0.0, 0.0)
        };
        let theta = -finite_or(params.f32_or("angle", 0.0), 0.0) * PI / 180.0;
        Self {
            pattern,
            waveform: Waveform::from_choice(params.choice_or("waveform", 0)),
            amplitude: finite_or(params.f32_or("amplitude", 10.0), 10.0).clamp(-50.0, 50.0) * unit,
            wavelength: finite_or(params.f32_or("wavelength", 10.0), 10.0).clamp(0.5, 200.0) * unit,
            lobes: f64::from(params.i32_or("lobes", 6).clamp(1, 64)),
            damping: if spiral {
                finite_or(params.f32_or("damping", 0.0), 0.0).clamp(0.0, 100.0)
            } else {
                0.0
            },
            phase: finite_or(params.f32_or("phase", 0.0), 0.0) / 360.0,
            cos: math::cos(theta),
            sin: math::sin(theta),
            cx: w / 2.0 * (1.0 + x),
            cy: h / 2.0 * (1.0 + y),
            width: w,
            height: h,
        }
    }

    fn wave(&self, t: f64) -> f64 {
        self.amplitude * self.waveform.at(t / self.wavelength + self.phase)
    }
}

impl Warp for WaveMap {
    fn map(&self, x: f64, y: f64) -> (f64, f64) {
        let (u, v) = (x - self.cx, y - self.cy);
        let a = self.cos * u + self.sin * v;
        let b = -self.sin * u + self.cos * v;
        let r = math::sqrt(a * a + b * b);
        let (ua, ub) = if r > 0.0 { (a / r, b / r) } else { (0.0, 0.0) };
        let (a2, b2) = match self.pattern {
            Pattern::Linear => (a, b + self.wave(a)),
            Pattern::LinearSqueeze => (a + self.wave(a), b),
            Pattern::Crossed => (a + self.wave(b), b + self.wave(a)),
            Pattern::Radial => {
                let d = self.wave(r);
                (a + d * ua, b + d * ub)
            }
            Pattern::Tangential => {
                let d = self.wave(r);
                (a - d * ub, b + d * ua)
            }
            Pattern::SquareRings => {
                let d = self.wave(a.abs().max(b.abs()));
                (a + d * ua, b + d * ub)
            }
            Pattern::DiamondRings => {
                let d = self.wave((a.abs() + b.abs()) / core::f64::consts::SQRT_2);
                (a + d * ua, b + d * ub)
            }
            Pattern::Spiral => {
                let t = r + self.lobes * math::atan2(b, a) / TAU * self.wavelength;
                let decay = math::pow(1.0 - self.damping / 100.0, r / self.wavelength);
                let d = self.wave(t) * decay;
                (a + d * ua, b + d * ub)
            }
            Pattern::Angular => {
                let d = self.amplitude
                    * self
                        .waveform
                        .at(self.lobes * math::atan2(b, a) / TAU + self.phase);
                (a + d * ua, b + d * ub)
            }
            Pattern::FromEdges => {
                // Unrotated: the distance to the nearest document edge, moved
                // along the radius toward the center.
                let t = x.min(self.width - x).min(y).min(self.height - y);
                let (u, v) = (x - self.width / 2.0, y - self.height / 2.0);
                let r = math::sqrt(u * u + v * v);
                let d = -self.wave(t);
                return if r > 0.0 {
                    (x + d * u / r, y + d * v / r)
                } else {
                    (x, y)
                };
            }
        };
        (
            self.cos * a2 - self.sin * b2 + self.cx,
            self.sin * a2 + self.cos * b2 + self.cy,
        )
    }
}

fn edge(params: &Params) -> Edge {
    Edge::from_choice(params.choice_or("edge_behavior", 2))
}

fn quality(params: &Params) -> i32 {
    params.i32_or("quality", 1).clamp(1, 8)
}

impl EffectPlugin for Waves {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            0,
            BorderMode::Transparent,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn source_regions(
        &self,
        ctx: &OperationContext,
        params: &Params,
        region: &TileRegion,
    ) -> Result<Vec<SourceRect>, String> {
        let map = WaveMap::new(ctx, params);
        Ok(warp::source_regions(
            ctx,
            region,
            quality(params),
            &map,
            edge(params),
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
        let map = WaveMap::new(ctx, params);
        warp::render(ctx, quality(params), &map, edge(params), src, dst)
    }
}

export_effect!(Waves);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    const PATTERNS: &[&str] = &[
        "option.linear",
        "option.radial",
        "option.linear_squeeze",
        "option.tangential",
        "option.square_rings",
        "option.diamond_rings",
        "option.crossed",
        "option.angular",
        "option.spiral",
        "option.from_edges",
    ];
    const WAVEFORMS: &[&str] = &[
        "option.sine",
        "option.triangle",
        "option.sawtooth",
        "option.square",
        "option.semicircle",
        "option.harmonics",
        "option.stepped_sine",
    ];
    const EDGES: &[&str] = &[
        "option.clamp",
        "option.wrap",
        "option.reflect",
        "option.transparent",
    ];

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("waves", true)
            .choice("pattern", "param.pattern", 0, PATTERNS)
            .choice("waveform", "param.waveform", 0, WAVEFORMS)
            .float("amplitude", "param.amplitude", -50.0, 50.0, 10.0)
            .float("wavelength", "param.wavelength", 0.5, 200.0, 10.0)
            .int("lobes", "param.lobes", 1, 64, 6)
            .float("damping", "param.damping", 0.0, 100.0, 0.0)
            .angle("angle", "param.angle", 0.0)
            .angle("phase", "param.phase", 0.0)
            .float("center_x", "param.center_x", -2.0, 2.0, 0.0)
            .float("center_y", "param.center_y", -2.0, 2.0, 0.0)
            .choice("edge_behavior", "param.edge_behavior", 2, EDGES)
            .int("quality", "param.quality", 1, 8, 1)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn waveforms_span_one_and_start_at_zero_or_the_crest() {
        for index in 0..7 {
            let wave = Waveform::from_choice(index);
            let peak = (0..1000)
                .map(|i| wave.at(f64::from(i) / 1000.0).abs())
                .fold(0.0, f64::max);
            let expected = if wave == Waveform::Harmonics {
                // (1 + 1/2 + 1/4) / 3 at best: the peaks do not line up.
                0.40
            } else {
                1.0
            };
            assert!((peak - expected).abs() < 0.02, "{wave:?}: {peak}");
        }
        assert!(Waveform::Sine.at(0.0).abs() < 1e-12);
        assert_eq!(Waveform::Square.at(0.1), 1.0);
        assert_eq!(Waveform::Square.at(0.6), -1.0);
        assert!((Waveform::Sawtooth.at(0.25) - 0.5).abs() < 1e-12);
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
        let mut expected_keys: Vec<String> = PATTERNS
            .iter()
            .chain(WAVEFORMS)
            .chain(EDGES)
            .map(|k| (*k).to_owned())
            .chain(
                [
                    "menu.waves",
                    "param.amplitude",
                    "param.angle",
                    "param.center_x",
                    "param.center_y",
                    "param.damping",
                    "param.edge_behavior",
                    "param.lobes",
                    "param.pattern",
                    "param.phase",
                    "param.quality",
                    "param.waveform",
                    "param.wavelength",
                ]
                .map(String::from),
            )
            .collect();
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
            assert_eq!(
                json_object_keys(text),
                expected_keys,
                "catalog {lang} has mismatched keys"
            );
        }
    }
}
