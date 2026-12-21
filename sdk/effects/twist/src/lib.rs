//! Twist: turns the image around the center, most at the middle (Paint.NET
//! 5.2 references 712–726).
//!
//! Fitted to the references: a position at distance `r` from the center reads
//! the source at the same distance, turned by `−Amount · |Amount| / 100 · t³`
//! radians, where `t = 1 − r / R` and `R` is Size times half the image's
//! shorter side; outside that disk nothing moves. Center X and Y move the
//! center by that fraction of half the width and height. The exact center reads
//! transparency, as in Paint.NET. Edges clamp. Sampling and Quality follow
//! `warp`.

use openpdnr_plugin_sdk::warp;

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, SourceRect,
    TileMut, TileRegion, TileView, export_effect, math,
};
use warp::{Edge, Warp};

#[derive(Default)]
pub struct Twist;

struct TwistMap {
    k: f64,
    cx: f64,
    cy: f64,
    radius: f64,
}

impl TwistMap {
    fn new(ctx: &OperationContext, params: &Params) -> Self {
        let amount = f64::from(params.i32_or("amount", 30).clamp(-200, 200));
        let size = finite_or(params.f32_or("size", 1.0), 1.0).clamp(0.01, 2.0);
        let x = finite_or(params.f32_or("center_x", 0.0), 0.0).clamp(-2.0, 2.0);
        let y = finite_or(params.f32_or("center_y", 0.0), 0.0).clamp(-2.0, 2.0);
        let (w, h) = (f64::from(ctx.doc_width), f64::from(ctx.doc_height));
        Self {
            k: -amount * amount.abs() / 100.0,
            cx: w / 2.0 * (1.0 + x),
            cy: h / 2.0 * (1.0 + y),
            radius: w.min(h) / 2.0 * size,
        }
    }
}

impl Warp for TwistMap {
    fn map(&self, x: f64, y: f64) -> (f64, f64) {
        let (u, v) = (x - self.cx, y - self.cy);
        let r = math::sqrt(u * u + v * v);
        if r == 0.0 {
            return (f64::NAN, f64::NAN);
        }
        let t = 1.0 - r / self.radius;
        let theta = math::atan2(v, u) + if t > 0.0 { t * t * t * self.k } else { 0.0 };
        (
            math::cos(theta) * r + self.cx,
            math::sin(theta) * r + self.cy,
        )
    }
}

fn finite_or(value: f32, default: f64) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        default
    }
}

fn edge(_params: &Params) -> Edge {
    Edge::Clamp
}

fn quality(params: &Params) -> i32 {
    params.i32_or("quality", 1).clamp(1, 8)
}

impl EffectPlugin for Twist {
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
        let map = TwistMap::new(ctx, params);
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
        let map = TwistMap::new(ctx, params);
        warp::render(ctx, quality(params), &map, edge(params), src, dst)
    }
}

export_effect!(Twist);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("twist", true)
            .int("amount", "param.amount_direction", -200, 200, 30)
            .float("size", "param.size", 0.01, 2.0, 1.0)
            .float("center_x", "param.center_x", -2.0, 2.0, 0.0)
            .float("center_y", "param.center_y", -2.0, 2.0, 0.0)
            .int("quality", "param.quality", 1, 8, 1)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn the_center_reads_nothing_and_the_outside_does_not_move() {
        let map = TwistMap {
            k: -9.0,
            cx: 128.0,
            cy: 128.0,
            radius: 128.0,
        };
        assert!(map.map(128.0, 128.0).0.is_nan());
        let (x, y) = map.map(10.0, 10.0);
        assert!((x - 10.0).abs() < 1e-9 && (y - 10.0).abs() < 1e-9);
        let (x, y) = map.map(128.0 + 64.0, 128.0);
        let turn = -9.0 * 0.125;
        assert!((x - (128.0 + 64.0 * math::cos(turn))).abs() < 1e-9);
        assert!((y - (128.0 + 64.0 * math::sin(turn))).abs() < 1e-9);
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
            "menu.twist",
            "param.amount_direction",
            "param.center_x",
            "param.center_y",
            "param.quality",
            "param.size",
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
