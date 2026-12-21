//! Polar Inversion: turns the image inside out around a circle (Paint.NET 5.2
//! references 659–673).
//!
//! As in Paint.NET 3.36's polar inversion, a position at offset `(u, v)` from
//! the center reads the source at `(u, v) · (1 + (R² / r² − 1) · Scale)`,
//! where `r² = u² + v²` and `R` is half the image's shorter side. Offset X and
//! Y move the center by that fraction of half the width and height. The exact
//! center reads transparency. Sampling, Quality, and Edge Behavior (Reflect by
//! default) follow `warp`.

use openpdnr_plugin_sdk::warp;

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, SourceRect,
    TileMut, TileRegion, TileView, export_effect,
};
use warp::{Edge, Warp};

#[derive(Default)]
pub struct PolarInversion;

struct PolarMap {
    scale: f64,
    cx: f64,
    cy: f64,
    radius2: f64,
}

impl PolarMap {
    fn new(ctx: &OperationContext, params: &Params) -> Self {
        let scale = finite_or(params.f32_or("scale", 1.0), 1.0).clamp(-8.0, 8.0);
        let x = finite_or(params.f32_or("offset_x", 0.0), 0.0).clamp(-2.0, 2.0);
        let y = finite_or(params.f32_or("offset_y", 0.0), 0.0).clamp(-2.0, 2.0);
        let (w, h) = (f64::from(ctx.doc_width), f64::from(ctx.doc_height));
        let radius = w.min(h) / 2.0;
        Self {
            scale,
            cx: w / 2.0 * (1.0 + x),
            cy: h / 2.0 * (1.0 + y),
            radius2: radius * radius,
        }
    }
}

impl Warp for PolarMap {
    fn map(&self, x: f64, y: f64) -> (f64, f64) {
        let (u, v) = (x - self.cx, y - self.cy);
        // At the exact center `0 · ∞` is not a number: the sample is skipped.
        let inverse = 1.0 + (self.radius2 / (u * u + v * v) - 1.0) * self.scale;
        (u * inverse + self.cx, v * inverse + self.cy)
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
    Edge::from_choice(params.choice_or("edge_behavior", 2))
}

fn quality(params: &Params) -> i32 {
    params.i32_or("quality", 1).clamp(1, 8)
}

impl EffectPlugin for PolarInversion {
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
        let map = PolarMap::new(ctx, params);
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
        let map = PolarMap::new(ctx, params);
        warp::render(ctx, quality(params), &map, edge(params), src, dst)
    }
}

export_effect!(PolarInversion);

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
        let built = UiBuilder::new("polar-inversion", true)
            .float("scale", "param.scale", -8.0, 8.0, 1.0)
            .float("offset_x", "param.offset_x", -2.0, 2.0, 0.0)
            .float("offset_y", "param.offset_y", -2.0, 2.0, 0.0)
            .choice("edge_behavior", "param.edge_behavior", 2, EDGES)
            .int("quality", "param.quality", 1, 8, 1)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn the_circle_stays_and_the_center_reads_nothing() {
        let map = PolarMap {
            scale: 1.0,
            cx: 128.0,
            cy: 128.0,
            radius2: 128.0 * 128.0,
        };
        assert_eq!(map.map(256.0, 128.0), (256.0, 128.0));
        assert!(map.map(128.0, 128.0).0.is_nan());
        let (x, _) = map.map(128.0 + 64.0, 128.0);
        assert!((x - (128.0 + 256.0)).abs() < 1e-9);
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
            "menu.polar_inversion",
            "option.clamp",
            "option.reflect",
            "option.transparent",
            "option.wrap",
            "param.edge_behavior",
            "param.offset_x",
            "param.offset_y",
            "param.quality",
            "param.scale",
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
