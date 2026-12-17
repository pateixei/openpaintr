//! Outline: the spread of each channel over a circular window, inverted
//! (Paint.NET 5.2 references 403–415).
//!
//! As in Paint.NET 3.36's outline, each color channel becomes `255 − (high −
//! low)`, where `low` and `high` are percentiles of the channel over a disk at
//! `(100 − Intensity) / 2` and `(100 + Intensity) / 2` percent. Measured on the
//! references: the disk has a radius of `Thickness + 0.5`, the border is
//! clamped, a percentile `p` takes the `floor(area × p / 200)`-th smallest
//! value counted from 0, and the alpha is the high percentile of the alpha.
//! Colors are within 1 level of every reference at Quality 8 and 9 (alpha
//! bit-exact). Below 8 each percentile is approximated as in Median Blur, by
//! halving the window's [min, max] range Quality times. Paint.NET 5.2 also
//! caps the disk's radius at 50: Thickness 70 matches Thickness 50 within 1
//! level on a 256 × 256 image (reference 408).

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect, math,
};

#[derive(Default)]
pub struct Outline;

/// The largest disk radius Paint.NET 5.2 uses, whatever the Thickness.
const MAX_RADIUS: u32 = 50;

/// The disk's radius: the `thickness` parameter, 1 to 70 (default 3), capped
/// at [`MAX_RADIUS`].
fn radius(params: &Params) -> u32 {
    (params.i32_or("thickness", 3).clamp(1, 70) as u32).min(MAX_RADIUS)
}

/// The `quality` parameter, 1 to 9 (default 8).
fn quality(params: &Params) -> u32 {
    params.i32_or("quality", 8).clamp(1, 9) as u32
}

/// The `intensity` parameter, 0 to 100 (default 50).
fn intensity(params: &Params) -> u32 {
    params.i32_or("intensity", 50).clamp(0, 100) as u32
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

impl EffectPlugin for Outline {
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
        let intensity = intensity(params);
        let quality = quality(params);
        for_each_window(
            src,
            dst.width(),
            dst.height(),
            radius(params),
            |x, y, histogram| {
                let low_rank = histogram.area * (100 - intensity) / 200;
                let high_rank = histogram.area * (100 + intensity) / 200;
                let mut px = [0_u8; 4];
                for (channel, out) in px.iter_mut().enumerate() {
                    let high = histogram.percentile(channel, high_rank, quality);
                    let value = if channel == 3 {
                        high
                    } else {
                        255.0 - (high - histogram.percentile(channel, low_rank, quality))
                    };
                    *out = math::round(value).clamp(0.0, 255.0) as u8;
                }
                dst.set_rgba8(x, y, px);
            },
        );
        Ok(())
    }
}

export_effect!(Outline);

#[cfg(test)]
mod tests {
    use super::*;
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("outline", true)
            .int("thickness", "param.thickness", 1, 70, 3)
            .int("intensity", "param.intensity", 0, 100, 50)
            .int("quality", "param.quality", 1, 9, 8)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }

    #[test]
    fn the_window_is_a_disk_of_radius_and_a_half() {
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
            "menu.outline",
            "param.intensity",
            "param.quality",
            "param.thickness",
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
