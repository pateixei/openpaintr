//! Median Blur: each channel's percentile over a circular window (Paint.NET
//! 5.2 references 442–454).
//!
//! The local histogram follows Paint.NET 3.36's median, a percentile of each
//! channel over a disk, alpha included. Measured on the references: the disk
//! has a radius of `Radius + 0.5`, the border is clamped, and the value taken
//! is the `floor(area × Percentile / 100)`-th smallest, counted from 0. At
//! Quality 8 and 9 every reference is bit-exact. Below 8, Paint.NET 5.2
//! approximates the percentile by halving the window's [min, max] range
//! Quality times (see `Histogram::percentile`); fitted to 15 extra Paint.NET
//! 5.2 outputs at Quality 1 to 7 (references 901–915), the mean error is
//! under 2 levels at Quality 1 and at most 0.02 at Quality 7, though single
//! pixels still differ.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct MedianBlur;

/// The `radius` parameter, 0 to 100 (default 10).
fn radius(params: &Params) -> u32 {
    params.i32_or("radius", 10).clamp(0, 100) as u32
}

/// The `quality` parameter, 1 to 9 (default 8).
fn quality(params: &Params) -> u32 {
    params.i32_or("quality", 8).clamp(1, 9) as u32
}

/// The `percentile` parameter, 0 to 100 (default 50).
fn percentile(params: &Params) -> u32 {
    params.i32_or("percentile", 50).clamp(0, 100) as u32
}

/// A circular window of `radius + 0.5` pixels: the half-width of each row
/// from `-radius` to `radius`. Measured on Paint.NET 5.2's cube references
/// (tests 406 and 445), where a radius of exactly `radius` misses.
fn half_widths(radius: u32) -> Vec<u32> {
    let r = f64::from(radius) + 0.5;
    (-(radius as i32)..=radius as i32)
        .map(|dy| {
            let dy = f64::from(dy);
            math::floor(math::sqrt(r * r - dy * dy)) as u32
        })
        .collect()
}

/// Per-channel counts of the window around one pixel.
struct Histogram {
    counts: [[u32; 256]; 4],
    area: u32,
}

impl Histogram {
    fn new() -> Self {
        Self {
            counts: [[0; 256]; 4],
            area: 0,
        }
    }

    fn add(&mut self, px: [u8; 4]) {
        for (channel, value) in px.iter().enumerate() {
            self.counts[channel][usize::from(*value)] += 1;
        }
        self.area += 1;
    }

    fn remove(&mut self, px: [u8; 4]) {
        for (channel, value) in px.iter().enumerate() {
            self.counts[channel][usize::from(*value)] -= 1;
        }
        self.area -= 1;
    }

    /// The `rank`-th smallest value of `channel`, counted from 0 and capped at
    /// the window's last.
    fn rank(&self, channel: usize, rank: u32) -> u8 {
        let rank = rank.min(self.area.saturating_sub(1));
        let mut seen = 0;
        for (value, count) in self.counts[channel].iter().enumerate() {
            seen += count;
            if seen > rank {
                return value as u8;
            }
        }
        255
    }

    /// The `rank`-th value of `channel` (counted from 0) at Quality `quality`.
    /// At 8 and 9 it is exact. Below 8, as measured on Paint.NET 5.2, it is
    /// the midpoint of the interval left after `quality` halvings of the
    /// window's [min, max] range, each keeping the half that holds the rank.
    fn percentile(&self, channel: usize, rank: u32, quality: u32) -> f64 {
        let rank = rank.min(self.area.saturating_sub(1));
        if quality >= 8 {
            return f64::from(self.rank(channel, rank));
        }
        let counts = &self.counts[channel];
        let mut cumulative = [0_u32; 256];
        let mut seen = 0;
        for (total, count) in cumulative.iter_mut().zip(counts) {
            seen += count;
            *total = seen;
        }
        let mut lo = f64::from(self.rank(channel, 0));
        let mut hi = f64::from(self.rank(channel, self.area.saturating_sub(1)));
        for _ in 0..quality {
            let mid = (lo + hi) / 2.0;
            // Samples at or below `mid`: every value up to its integer part.
            let at_or_below = cumulative[math::floor(mid) as usize];
            if at_or_below > rank {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        (lo + hi) / 2.0
    }
}

/// Calls `emit(x, y, histogram)` for every output pixel, with the histogram
/// of the circular window of `radius` around it, slid along each row.
fn for_each_window(
    src: &TileView,
    out_w: u32,
    out_h: u32,
    radius: u32,
    mut emit: impl FnMut(u32, u32, &Histogram),
) {
    let widths = half_widths(radius);
    let r = radius as i32;
    for y in 0..out_h as i32 {
        let mut histogram = Histogram::new();
        for (row, &half) in widths.iter().enumerate() {
            let sy = y + row as i32 - r;
            for sx in -(half as i32)..=half as i32 {
                histogram.add(src.rgba8(sx, sy));
            }
        }
        for x in 0..out_w as i32 {
            if x > 0 {
                for (row, &half) in widths.iter().enumerate() {
                    let sy = y + row as i32 - r;
                    let half = half as i32;
                    histogram.remove(src.rgba8(x - 1 - half, sy));
                    histogram.add(src.rgba8(x + half, sy));
                }
            }
            emit(x as u32, y as u32, &histogram);
        }
    }
}

impl EffectPlugin for MedianBlur {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            radius(params),
            BorderMode::Clamp,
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
        let percentile = percentile(params);
        let quality = quality(params);
        let (out_w, out_h) = (dst.width(), dst.height());
        if radius == 0 {
            for y in 0..out_h {
                for x in 0..out_w {
                    dst.set_rgba8(x, y, src.rgba8(x as i32, y as i32));
                }
            }
            return Ok(());
        }
        for_each_window(src, out_w, out_h, radius, |x, y, histogram| {
            let rank = histogram.area * percentile / 100;
            let px = core::array::from_fn(|channel| {
                math::round(histogram.percentile(channel, rank, quality)).clamp(0.0, 255.0) as u8
            });
            dst.set_rgba8(x, y, px);
        });
        Ok(())
    }
}

export_effect!(MedianBlur);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("median-blur", true)
            .int("radius", "param.radius", 0, 100, 10)
            .int("percentile", "param.percentile", 0, 100, 50)
            .int("quality", "param.quality", 1, 9, 8)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn the_window_is_a_disk_of_radius_and_a_half() {
        // Radius 10: 349 pixels, as measured on reference 445.
        let area: u32 = half_widths(10).iter().map(|half| 2 * half + 1).sum();
        assert_eq!(area, 349);
        let area: u32 = half_widths(3).iter().map(|half| 2 * half + 1).sum();
        assert_eq!(area, 37);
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
            "menu.median_blur",
            "param.percentile",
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
