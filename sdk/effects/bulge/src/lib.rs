//! Bulge: magnifies (or, below zero, pinches) a disk around the center
//! (Paint.NET 5.2 references 644–658).
//!
//! As in Paint.NET 3.36's bulge, a position at distance `r` from the center
//! reads the source at `r · (1 − Bulge · t²)`, where `t = 1 − r / R` and `R` is
//! half the image's shorter side; outside the disk nothing moves. Center X and
//! Y move the center by that fraction of half the width and height. Sampling
//! and Quality follow `warp`.

use openpdnr_plugin_sdk::warp;

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, SourceRect,
    TileMut, TileRegion, TileView, export_effect,
};
use warp::{Edge, Warp};

#[derive(Default)]
pub struct Bulge;

struct BulgeMap {
    amount: f64,
    cx: f64,
    cy: f64,
    radius: f64,
}

impl BulgeMap {
    fn new(ctx: &OperationContext, params: &Params) -> Self {
        let amount = finite_or(params.f32_or("bulge", 0.45), 0.45).clamp(-3.0, 1.0);
        let (x, y) = params.pair_or("center", (0.0, 0.0));
        let (w, h) = (f64::from(ctx.doc_width), f64::from(ctx.doc_height));
        Self {
            amount,
            cx: w / 2.0 * (1.0 + finite_or(x, 0.0).clamp(-1.0, 1.0)),
            cy: h / 2.0 * (1.0 + finite_or(y, 0.0).clamp(-1.0, 1.0)),
            radius: w.min(h) / 2.0,
        }
    }
}

impl Warp for BulgeMap {
    fn map(&self, x: f64, y: f64) -> (f64, f64) {
        let (u, v) = (x - self.cx, y - self.cy);
        let t = 1.0 - openpdnr_plugin_sdk::math::sqrt(u * u + v * v) / self.radius;
        let scale = if t > 0.0 {
            1.0 - self.amount * t * t
        } else {
            1.0
        };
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

impl EffectPlugin for Bulge {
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
        let map = BulgeMap::new(ctx, params);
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
        let map = BulgeMap::new(ctx, params);
        warp::render(ctx, quality(params), &map, edge(params), src, dst)
    }
}

export_effect!(Bulge);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("bulge", true)
            .float("bulge", "param.bulge", -3.0, 1.0, 0.45)
            .center_offset("center", "param.center", 0.0, 0.0)
            .choice(
                "edge_behavior",
                "param.edge_behavior",
                0,
                &[
                    "option.clamp",
                    "option.wrap",
                    "option.reflect",
                    "option.transparent",
                ],
            )
            .int("quality", "param.quality", 1, 8, 1)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn the_disk_edge_and_the_outside_do_not_move() {
        let map = BulgeMap {
            amount: 0.45,
            cx: 128.0,
            cy: 128.0,
            radius: 128.0,
        };
        assert_eq!(map.map(128.0 + 128.0, 128.0), (256.0, 128.0));
        assert_eq!(map.map(10.0, 10.0), (10.0, 10.0));
        let (x, _) = map.map(128.0 + 64.0, 128.0);
        assert!((x - (128.0 + 64.0 * (1.0 - 0.45 * 0.25))).abs() < 1e-12);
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
            "menu.bulge",
            "option.clamp",
            "option.reflect",
            "option.transparent",
            "option.wrap",
            "param.bulge",
            "param.center",
            "param.edge_behavior",
            "param.quality",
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
