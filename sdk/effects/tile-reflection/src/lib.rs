//! Tile Reflection: a grid of curved glass tiles (Paint.NET 5.2 references
//! 691–711).
//!
//! As in Paint.NET 3.36's tile reflection, positions are turned by `−Angle`
//! about the center, each rotated coordinate `s` becomes `s + k · tan(π · s /
//! Tile size)` with `k = Curvature · |Curvature| / 10`, and the result is
//! turned back. Offset moves the center by that fraction of half the width and
//! height. The map runs in single precision, as Paint.NET's does: near the
//! tangent's poles that changes which texel a sample reads. Sampling, Quality,
//! and Edge Behavior (Reflect by default) follow `warp`.

use openpdnr_plugin_sdk::warp;

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, SourceRect,
    TileMut, TileRegion, TileView, export_effect, math,
};
use warp::{Edge, Warp};

#[derive(Default)]
pub struct TileReflection;

struct TileMap {
    cos: f32,
    sin: f32,
    k: f32,
    frequency: f32,
    cx: f32,
    cy: f32,
}

impl TileMap {
    fn new(ctx: &OperationContext, params: &Params) -> Self {
        let angle = finite_or(params.f32_or("angle", 30.0), 30.0);
        let size = finite_or(params.f32_or("tile_size", 40.0), 40.0).clamp(1.0, 1600.0) as f32;
        let curvature = finite_or(params.f32_or("curvature", 8.0), 8.0).clamp(-200.0, 200.0) as f32;
        let (x, y) = params.pair_or("offset", (0.0, 0.0));
        let x = finite_or(x, 0.0).clamp(-1.0, 1.0) as f32;
        let y = finite_or(y, 0.0).clamp(-1.0, 1.0) as f32;
        let theta = (-angle * core::f64::consts::PI / 180.0) as f32;
        let (w, h) = (ctx.doc_width as f32, ctx.doc_height as f32);
        Self {
            cos: math::cosf(theta),
            sin: math::sinf(theta),
            k: curvature * curvature.abs() / 10.0,
            frequency: core::f32::consts::PI / size,
            cx: w / 2.0 * (1.0 + x),
            cy: h / 2.0 * (1.0 + y),
        }
    }

    /// `tan` in double precision, rounded: `libm` has no `tanf` in the SDK.
    fn tan(a: f32) -> f32 {
        math::tan(f64::from(a)) as f32
    }
}

impl Warp for TileMap {
    fn map(&self, x: f64, y: f64) -> (f64, f64) {
        let (u, v) = (x as f32 - self.cx, y as f32 - self.cy);
        let s = self.cos * u + self.sin * v;
        let t = -self.sin * u + self.cos * v;
        let s = s + self.k * Self::tan(s * self.frequency);
        let t = t + self.k * Self::tan(t * self.frequency);
        (
            f64::from(self.cos * s - self.sin * t + self.cx),
            f64::from(self.sin * s + self.cos * t + self.cy),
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

fn edge(params: &Params) -> Edge {
    Edge::from_choice(params.choice_or("edge_behavior", 2))
}

fn quality(params: &Params) -> i32 {
    params.i32_or("quality", 1).clamp(1, 8)
}

impl EffectPlugin for TileReflection {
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
        let map = TileMap::new(ctx, params);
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
        let map = TileMap::new(ctx, params);
        warp::render(ctx, quality(params), &map, edge(params), src, dst)
    }
}

export_effect!(TileReflection);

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
        let built = UiBuilder::new("tile-reflection", true)
            .angle("angle", "param.angle", 30.0)
            .float("tile_size", "param.tile_size", 1.0, 1600.0, 40.0)
            .float("curvature", "param.curvature", -200.0, 200.0, 8.0)
            .center_offset("offset", "param.offset", 0.0, 0.0)
            .choice("edge_behavior", "param.edge_behavior", 2, EDGES)
            .int("quality", "param.quality", 1, 8, 1)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn tile_centers_do_not_move() {
        let map = TileMap {
            cos: 1.0,
            sin: 0.0,
            k: 6.4,
            frequency: core::f32::consts::PI / 40.0,
            cx: 128.0,
            cy: 128.0,
        };
        let (x, y) = map.map(128.0, 128.0);
        assert!((x - 128.0).abs() < 1e-4 && (y - 128.0).abs() < 1e-4);
        let (x, _) = map.map(128.0 + 10.0, 128.0);
        assert!((x - (128.0 + 10.0 + 6.4)).abs() < 1e-3);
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
            "menu.tile_reflection",
            "option.clamp",
            "option.reflect",
            "option.transparent",
            "option.wrap",
            "param.angle",
            "param.curvature",
            "param.edge_behavior",
            "param.offset",
            "param.quality",
            "param.tile_size",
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
