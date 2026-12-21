//! Spherize: wraps a disk of the image around a sphere (Paint.NET 5.2
//! references 674–690).
//!
//! Fitted to the references: within a disk of radius `R`, Radius percent of
//! half the image's shorter side, a position at relative distance `r = d / R`
//! reads the source at relative distance `r + (g(r) − r) · |Amount| / 100`,
//! where `g(r) = 2 · asin(r) / π` for a positive Amount and `sin(π · r / 2)`
//! for a negative one; outside the disk nothing moves. Center X and Y move the
//! center by that fraction of half the width and height. Sampling, Quality, and
//! Edge Behavior follow `warp`.

use openpdnr_plugin_sdk::warp;

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, SourceRect,
    TileMut, TileRegion, TileView, export_effect, math,
};
use warp::{Edge, Warp};

#[derive(Default)]
pub struct Spherize;

struct SpherizeMap {
    amount: f64,
    cx: f64,
    cy: f64,
    radius: f64,
}

impl SpherizeMap {
    fn new(ctx: &OperationContext, params: &Params) -> Self {
        let amount = finite_or(params.f32_or("amount", 50.0), 50.0).clamp(-100.0, 100.0);
        let radius = finite_or(params.f32_or("radius", 100.0), 100.0).clamp(1.0, 100.0);
        let x = finite_or(params.f32_or("center_x", 0.0), 0.0).clamp(-2.0, 2.0);
        let y = finite_or(params.f32_or("center_y", 0.0), 0.0).clamp(-2.0, 2.0);
        let (w, h) = (f64::from(ctx.doc_width), f64::from(ctx.doc_height));
        Self {
            amount: amount / 100.0,
            cx: w / 2.0 * (1.0 + x),
            cy: h / 2.0 * (1.0 + y),
            radius: w.min(h) / 2.0 * radius / 100.0,
        }
    }
}

impl Warp for SpherizeMap {
    fn map(&self, x: f64, y: f64) -> (f64, f64) {
        let (u, v) = (x - self.cx, y - self.cy);
        let r = math::sqrt(u * u + v * v) / self.radius;
        if r >= 1.0 || r == 0.0 {
            return (x, y);
        }
        let g = if self.amount >= 0.0 {
            math::asin(r) * 2.0 / core::f64::consts::PI
        } else {
            math::sin(r * core::f64::consts::PI / 2.0)
        };
        let scale = (r + (g - r) * self.amount.abs()) / r;
        (u * scale + self.cx, v * scale + self.cy)
    }
}

fn finite_or(value: f32, default: f64) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        default
    }
}

fn edge(params: &Params) -> Edge {
    Edge::from_choice(params.choice_or("edge_behavior", 0))
}

fn quality(params: &Params) -> i32 {
    params.i32_or("quality", 1).clamp(1, 8)
}

impl EffectPlugin for Spherize {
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
        let map = SpherizeMap::new(ctx, params);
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
        let map = SpherizeMap::new(ctx, params);
        warp::render(ctx, quality(params), &map, edge(params), src, dst)
    }
}

export_effect!(Spherize);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    const EDGES: &[&str] = &[
        "option.clamp",
        "option.wrap",
        "option.reflect",
        "option.transparent",
    ];

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("spherize", true)
            .float("amount", "param.amount", -100.0, 100.0, 50.0)
            .float("radius", "param.radius", 1.0, 100.0, 100.0)
            .float("center_x", "param.center_x", -2.0, 2.0, 0.0)
            .float("center_y", "param.center_y", -2.0, 2.0, 0.0)
            .choice("edge_behavior", "param.edge_behavior", 0, EDGES)
            .int("quality", "param.quality", 1, 8, 1)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn full_amounts_follow_the_sphere() {
        let mut map = SpherizeMap {
            amount: 1.0,
            cx: 0.0,
            cy: 0.0,
            radius: 100.0,
        };
        let (x, _) = map.map(50.0, 0.0);
        assert!((x - 100.0 * math::asin(0.5) * 2.0 / core::f64::consts::PI).abs() < 1e-9);
        map.amount = -1.0;
        let (x, _) = map.map(50.0, 0.0);
        assert!((x - 100.0 * math::sin(core::f64::consts::PI / 4.0)).abs() < 1e-9);
        assert_eq!(map.map(150.0, 0.0), (150.0, 0.0));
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
            "menu.spherize",
            "option.clamp",
            "option.reflect",
            "option.transparent",
            "option.wrap",
            "param.amount",
            "param.center_x",
            "param.center_y",
            "param.edge_behavior",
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
