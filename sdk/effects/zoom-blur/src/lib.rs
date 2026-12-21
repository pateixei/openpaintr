//! Zoom Blur: a blur along lines toward a center (Paint.NET 5.2 references
//! 629–643).
//!
//! Each pixel averages samples scaled about the center by `Distance^(−t)` for
//! `t` from 0 to 1, weighted by `exp(−(k·t)² / 2)` with
//! `k = 1.07·(Focus + 1)·Distance^(−1/3)`, a fit over Distance 0.25 to 4 and
//! Focus 1 to 4 (references 629–643 and 1088–1091). The shared path sampler
//! reads bilinear samples in premultiplied linear light and repeats the edge
//! texels outside the image. The center is at `(1 + Center) / 2` of the width
//! and height. Quality only sets the sample count.

use openpdnr_plugin_sdk::sweep;

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, SourceRect,
    TileMut, TileRegion, TileView, export_effect, math,
};
use sweep::Path;

#[derive(Default)]
pub struct ZoomBlur;

fn finite_or(value: f32, default: f64) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        default
    }
}

struct Zoom {
    distance: f64,
    cx: f64,
    cy: f64,
    quality: f64,
    /// The weight's width over the path: `1.07·(Focus + 1)·Distance^(−1/3)`.
    width: f64,
}

impl Zoom {
    fn new(ctx: &OperationContext, params: &Params) -> Self {
        let (w, h) = (f64::from(ctx.doc_width), f64::from(ctx.doc_height));
        let center_x = finite_or(params.f32_or("center_x", 0.0), 0.0).clamp(-2.0, 2.0);
        let center_y = finite_or(params.f32_or("center_y", 0.0), 0.0).clamp(-2.0, 2.0);
        let distance = finite_or(params.f32_or("distance", 1.25), 1.25).clamp(0.25, 4.0);
        let focus = finite_or(params.f32_or("focus", 2.0), 2.0).clamp(1.0, 4.0);
        Self {
            distance,
            width: 1.07 * (focus + 1.0) * math::pow(distance, -1.0 / 3.0),
            cx: w / 2.0 * (1.0 + center_x),
            cy: h / 2.0 * (1.0 + center_y),
            quality: finite_or(params.f32_or("quality", 1.0), 1.0).clamp(1.0, 8.0),
        }
    }

    fn scale(&self, x: f64, y: f64, s: f64) -> (f64, f64) {
        ((x - self.cx) * s + self.cx, (y - self.cy) * s + self.cy)
    }
}

impl Path for Zoom {
    fn samples(&self, x: f64, y: f64, visit: &mut dyn FnMut(f64, f64, f64)) {
        let r = math::hypot(x - self.cx, y - self.cy);
        let n = sweep::sample_count(r * (1.0 - 1.0 / self.distance).abs(), self.quality);
        for k in 0..n {
            let t = (f64::from(k) + 0.5) / f64::from(n);
            let spread = self.width * t;
            let (fx, fy) = self.scale(x, y, math::pow(self.distance, -t));
            visit(fx, fy, math::exp(-0.5 * spread * spread));
        }
    }

    fn clamps_edges(&self) -> bool {
        true
    }

    fn reaches(
        &self,
        (x0, y0, x1, y1): (f64, f64, f64, f64),
        visit: &mut dyn FnMut(f64, f64, f64, f64),
    ) {
        // A sample travels on the straight line from its position to the
        // position scaled by `1 / distance`, so steps whose length is at most
        // 16 pixels keep every position between two visited ones.
        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
        let scale = 1.0 / self.distance;
        let ends: [(f64, f64); 4] =
            core::array::from_fn(|i| self.scale(corners[i].0, corners[i].1, scale));
        let length = corners
            .iter()
            .zip(ends)
            .map(|(&(x, y), (ex, ey))| math::hypot(ex - x, ey - y))
            .fold(0.0, f64::max);
        let steps = (math::ceil(length / 16.0) as u32).clamp(1, 100_000);
        for k in 0..steps {
            let mut bounds = (
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            );
            for i in 0..4 {
                let (ax, ay) = corners[i];
                let (bx, by) = ends[i];
                for t in [
                    f64::from(k) / f64::from(steps),
                    f64::from(k + 1) / f64::from(steps),
                ] {
                    let (px, py) = (ax + (bx - ax) * t, ay + (by - ay) * t);
                    bounds = (
                        bounds.0.min(px),
                        bounds.1.min(py),
                        bounds.2.max(px),
                        bounds.3.max(py),
                    );
                }
            }
            visit(
                bounds.0 - 1.0,
                bounds.1 - 1.0,
                bounds.2 + 1.0,
                bounds.3 + 1.0,
            );
        }
    }
}

impl EffectPlugin for ZoomBlur {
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
        Ok(sweep::source_regions(ctx, region, &Zoom::new(ctx, params)))
    }

    fn render_tile(
        &self,
        ctx: &OperationContext,
        params: &Params,
        _reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        sweep::render(ctx, &Zoom::new(ctx, params), src, dst)
    }
}

export_effect!(ZoomBlur);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("zoom-blur", true)
            .float("distance", "param.distance", 0.25, 4.0, 1.25)
            .float("focus", "param.focus", 1.0, 4.0, 2.0)
            .float("center_x", "param.center_x", -2.0, 2.0, 0.0)
            .float("center_y", "param.center_y", -2.0, 2.0, 0.0)
            .float("quality", "param.quality", 1.0, 8.0, 1.0)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    /// Every position `samples` gives for the points of `rect` lies inside one
    /// of the boxes `reaches` visits.
    fn covered(path: &Zoom, rect: (f64, f64, f64, f64), points: &[(f64, f64)]) -> bool {
        let mut boxes = Vec::new();
        path.reaches(rect, &mut |a, b, c, d| boxes.push((a, b, c, d)));
        for &(px, py) in points {
            // Every sample of the point must lie in a box, not one of them.
            let mut all = true;
            path.samples(px, py, &mut |fx, fy, weight| {
                if weight == 0.0 {
                    return;
                }
                let seen = boxes
                    .iter()
                    .any(|&(a, b, c, d)| fx >= a && fx <= c && fy >= b && fy <= d);
                all &= seen;
            });
            if !all {
                return false;
            }
        }
        true
    }

    #[test]
    fn reaches_cover_every_sample_of_the_rectangles_points() {
        for distance in [0.25, 0.5, 1.0, 1.25, 2.0, 4.0] {
            for (cx, cy) in [(0.0, 0.0), (50.0, 40.0), (-20.0, 90.0)] {
                let zoom = Zoom {
                    distance,
                    cx,
                    cy,
                    quality: 1.0,
                    width: 3.0,
                };
                for rect in [
                    (10.0, 20.0, 30.0, 40.0),
                    (0.0, 0.0, 1.0, 1.0),
                    (48.0, 38.0, 52.0, 42.0),
                    (-5.0, -5.0, 5.0, 200.0),
                    (1000.0, 1000.0, 1064.0, 1032.0),
                ] {
                    let (x0, y0, x1, y1) = rect;
                    let mut points = Vec::new();
                    for i in 0..5 {
                        for j in 0..5 {
                            let u = f64::from(i) / 4.0;
                            let v = f64::from(j) / 4.0;
                            points.push((x0 + (x1 - x0) * u, y0 + (y1 - y0) * v));
                        }
                    }
                    assert!(
                        covered(&zoom, rect, &points),
                        "distance {distance}, center ({cx}, {cy}), rect {rect:?}"
                    );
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
            "menu.zoom_blur",
            "param.center_x",
            "param.center_y",
            "param.distance",
            "param.focus",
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
