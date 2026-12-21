//! Radial Blur: a blur along circles around a center (Paint.NET 5.2
//! references 617–628).
//!
//! First model, fitted to the default and center references: each pixel
//! averages samples rotated about the center over `±Angle / 2`, evenly spaced,
//! through the shared path sampler (bilinear, premultiplied linear light,
//! texels outside the image left out). The center is at `(1 + Center) / 2` of
//! the width and height. Large angles are the least exact: means are at most
//! 0.08 levels over the references, except 1.71 at 360° (622), 0.80 (620),
//! and 0.73 (623). Quality is not fitted yet.

use openpdnr_plugin_sdk::sweep;

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, SourceRect,
    TileMut, TileRegion, TileView, export_effect, math,
};
use sweep::Path;

#[derive(Default)]
pub struct RadialBlur;

fn finite_or(value: f32, default: f64) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        default
    }
}

struct Rotation {
    angle: f64,
    cx: f64,
    cy: f64,
    quality: f64,
}

impl Rotation {
    fn new(ctx: &OperationContext, params: &Params) -> Self {
        let degrees = finite_or(params.f32_or("angle", 4.0), 4.0).clamp(0.0, 360.0);
        let (w, h) = (f64::from(ctx.doc_width), f64::from(ctx.doc_height));
        let center_x = finite_or(params.f32_or("center_x", 0.0), 0.0).clamp(-2.0, 2.0);
        let center_y = finite_or(params.f32_or("center_y", 0.0), 0.0).clamp(-2.0, 2.0);
        Self {
            angle: degrees.to_radians(),
            cx: w / 2.0 * (1.0 + center_x),
            cy: h / 2.0 * (1.0 + center_y),
            quality: finite_or(params.f32_or("quality", 1.0), 1.0).clamp(1.0, 8.0),
        }
    }

    fn rotate(&self, x: f64, y: f64, a: f64) -> (f64, f64) {
        let (u, v) = (x - self.cx, y - self.cy);
        let (s, c) = (math::sin(a), math::cos(a));
        (u * c - v * s + self.cx, u * s + v * c + self.cy)
    }
}

impl Path for Rotation {
    fn samples(&self, x: f64, y: f64, visit: &mut dyn FnMut(f64, f64, f64)) {
        let r = math::hypot(x - self.cx, y - self.cy);
        let n = sweep::sample_count(r * self.angle, self.quality);
        for k in 0..n {
            let a = ((f64::from(k) + 0.5) / f64::from(n) - 0.5) * self.angle;
            let (fx, fy) = self.rotate(x, y, a);
            visit(fx, fy, 1.0);
        }
    }

    fn reaches(
        &self,
        (x0, y0, x1, y1): (f64, f64, f64, f64),
        visit: &mut dyn FnMut(f64, f64, f64, f64),
    ) {
        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
        let r_max = corners
            .iter()
            .map(|&(x, y)| math::hypot(x - self.cx, y - self.cy))
            .fold(0.0, f64::max);
        // Steps whose angle is small enough that the arc of a sample bulges
        // less than a pixel beyond the chord of its own step.
        let steps = (math::ceil(r_max * self.angle / 16.0) as u32).clamp(1, 100_000);
        for k in 0..steps {
            let (a0, a1) = (
                (f64::from(k) / f64::from(steps) - 0.5) * self.angle,
                (f64::from(k + 1) / f64::from(steps) - 0.5) * self.angle,
            );
            // An arc of `a1 − a0` bulges less than `r · (a1 − a0)² / 8` beyond
            // its chord.
            let bulge = r_max * (a1 - a0).powi(2) / 8.0 + 1.0;
            let mut bounds = (
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            );
            for a in [a0, a1] {
                for &(x, y) in &corners {
                    let (fx, fy) = self.rotate(x, y, a);
                    bounds = (
                        bounds.0.min(fx),
                        bounds.1.min(fy),
                        bounds.2.max(fx),
                        bounds.3.max(fy),
                    );
                }
            }
            visit(
                bounds.0 - bulge,
                bounds.1 - bulge,
                bounds.2 + bulge,
                bounds.3 + bulge,
            );
        }
    }
}

impl EffectPlugin for RadialBlur {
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
        Ok(sweep::source_regions(
            ctx,
            region,
            &Rotation::new(ctx, params),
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
        sweep::render(ctx, &Rotation::new(ctx, params), src, dst)
    }
}

export_effect!(RadialBlur);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("radial-blur", true)
            .float("angle", "param.angle", 0.0, 360.0, 4.0)
            .float("center_x", "param.center_x", -2.0, 2.0, 0.0)
            .float("center_y", "param.center_y", -2.0, 2.0, 0.0)
            .float("quality", "param.quality", 1.0, 8.0, 1.0)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn sample_counts_follow_the_arc() {
        assert_eq!(sweep::sample_count(0.0, 1.0), 2);
        assert_eq!(sweep::sample_count(10.0, 1.0), 11);
        assert_eq!(sweep::sample_count(10.0, 3.0), 31);
        assert_eq!(sweep::sample_count(1e9, 8.0), 256);
        assert_eq!(sweep::sample_count(f64::NAN, 1.0), 2);
    }

    /// Every position `samples` gives for the points of `rect` lies inside one
    /// of the boxes `reaches` visits.
    fn covered(path: &Rotation, rect: (f64, f64, f64, f64), points: &[(f64, f64)]) -> bool {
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
        for degrees in [0.0_f64, 1.0, 4.0, 90.0, 180.0, 359.0, 360.0] {
            for (cx, cy) in [(0.0, 0.0), (50.0, 40.0), (-20.0, 90.0)] {
                for quality in [1.0, 4.0, 8.0] {
                    let rotation = Rotation {
                        angle: degrees.to_radians(),
                        cx,
                        cy,
                        quality,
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
                            covered(&rotation, rect, &points),
                            "angle {degrees}, center ({cx}, {cy}), quality {quality}, rect {rect:?}"
                        );
                    }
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
            "menu.radial_blur",
            "param.angle",
            "param.center_x",
            "param.center_y",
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
