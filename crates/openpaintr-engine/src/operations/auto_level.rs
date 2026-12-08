//! Auto-Level: each channel is stretched between the values that leave half a
//! percent of the pixels below and above, with a gamma that brings its mean to
//! the middle. The histogram is the host's reduction, over the selected pixels.

use std::io;

use openpaintr_core::{CancelToken, Pixel, math};

use super::{
    host::{OperationContext, TileView},
    levels::ChannelLevels,
    registry::{Operation, OperationDescriptor, Reduction},
    schema::{ParamBag, UiSchema},
};
use crate::engine_messages::{INVALID_OPERATION, invalid_input};

/// Counts of each value of red, green, and blue.
pub type Histogram = [[u64; 256]; 3];
const HISTOGRAM_BYTES: usize = 3 * 256 * 8;

/// The table that stretches one channel with this histogram. A channel with
/// fewer than two values between its limits is left as it is.
pub fn auto_level_table(histogram: &[u64; 256]) -> [u8; 256] {
    if auto_limits(histogram).is_none() {
        return std::array::from_fn(|value| value as u8);
    }
    ChannelLevels::auto(histogram).table()
}

/// The limits and gamma that Auto-Level finds in a channel's histogram, or
/// `None` where fewer than two values lie between the limits.
pub(super) fn auto_limits(histogram: &[u64; 256]) -> Option<(u8, u8, f64)> {
    let total: u64 = histogram.iter().sum();
    if total == 0 {
        return None;
    }
    // The first value that more than `share` thousandths of the pixels reach.
    let percentile = |share: u64| {
        let mut count = 0;
        histogram
            .iter()
            .position(|&pixels| {
                count += pixels;
                u128::from(count) * 1000 > u128::from(total) * u128::from(share)
            })
            .unwrap_or(255)
    };
    let (low, high) = (percentile(5), percentile(995));
    if high <= low {
        return None;
    }
    let sum: u128 = (0_u128..)
        .zip(histogram)
        .map(|(value, &pixels)| value * u128::from(pixels))
        .sum();
    let mean = sum as f64 / total as f64;
    let (low_f, range) = (low as f64, (high - low) as f64);
    let gamma = if low_f < mean && mean < high as f64 {
        (math::ln(0.5) / math::ln((mean - low_f) / range)).clamp(0.1, 10.0)
    } else {
        1.0
    };
    Some((low as u8, high as u8, gamma))
}

/// Adds one pixel's color to the counts.
pub(super) fn count(histogram: &mut Histogram, pixel: Pixel) {
    for (channel, counts) in histogram.iter_mut().enumerate() {
        counts[usize::from(pixel.0[channel])] += 1;
    }
}

pub(super) struct AutoLevel {
    pub(super) descriptor: OperationDescriptor,
    pub(super) schema: UiSchema,
}

impl Operation for AutoLevel {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn reduction(&self) -> Option<&dyn Reduction> {
        Some(self)
    }

    fn render_tile(
        &self,
        _: &OperationContext,
        _: &ParamBag,
        reduction: Option<&[u8]>,
        src: &TileView<'_>,
        out: &mut [Pixel],
        _cancel: &CancelToken,
    ) -> io::Result<()> {
        let tables = reduction
            .filter(|bytes| bytes.len() == 3 * 256)
            .ok_or_else(|| invalid_input(INVALID_OPERATION))?;
        for (out, &Pixel([r, g, b, a])) in out.iter_mut().zip(src.pixels) {
            *out = Pixel([
                tables[usize::from(r)],
                tables[256 + usize::from(g)],
                tables[512 + usize::from(b)],
                a,
            ]);
        }
        Ok(())
    }
}

impl Reduction for AutoLevel {
    fn reduce_tile(
        &self,
        _: &OperationContext,
        _: &ParamBag,
        src: &TileView<'_>,
        coverage: Option<&[u8]>,
        _cancel: &CancelToken,
    ) -> io::Result<Vec<u8>> {
        let mut histogram: Histogram = [[0; 256]; 3];
        for y in 0..src.size.1 {
            for x in 0..src.size.0 {
                let index = (y * src.size.0 + x) as usize;
                if coverage.is_some_and(|coverage| coverage[index] == 0) {
                    continue;
                }
                count(&mut histogram, src.at(i64::from(x), i64::from(y)));
            }
        }
        Ok(histogram
            .iter()
            .flatten()
            .flat_map(|count| count.to_le_bytes())
            .collect())
    }

    fn finish(
        &self,
        _: &OperationContext,
        _: &ParamBag,
        partials: Vec<Vec<u8>>,
        _cancel: &CancelToken,
    ) -> io::Result<Vec<u8>> {
        let mut histogram: Histogram = [[0; 256]; 3];
        for partial in partials {
            if partial.len() != HISTOGRAM_BYTES {
                return Err(invalid_input(INVALID_OPERATION));
            }
            let (counts, _) = partial.as_chunks::<8>();
            for (count, &bytes) in histogram.iter_mut().flatten().zip(counts) {
                *count += u64::from_le_bytes(bytes);
            }
        }
        Ok(histogram.iter().flat_map(auto_level_table).collect())
    }
}

#[cfg(test)]
mod tests {
    use openpaintr_core::{CancelToken, Document};

    use super::*;
    use crate::{
        editor::Editor,
        operations::{Registry, apply_to_editor},
        selection::{Selection, Shape},
    };

    /// The histograms of a photograph's channels and the values Paint.NET 5.2
    /// gave them: every value must come within one level.
    #[test]
    fn tables_match_paint_net_on_a_photograph() {
        let text = include_str!("../../../../tests/fixtures/adjustments/auto-level-pdn52.txt");
        for case in ["whole", "ellipse"] {
            for channel in 0..3 {
                let rows: Vec<(usize, u64, Option<u8>)> = text
                    .lines()
                    .filter_map(|line| {
                        let mut words = line.split(' ');
                        if words.next()? != case || words.next()? != channel.to_string() {
                            return None;
                        }
                        let value = words.next()?.parse().ok()?;
                        let count = words.next()?.parse().ok()?;
                        Some((value, count, words.next()?.parse().ok()))
                    })
                    .collect();
                assert!(rows.len() > 200, "{case} {channel}");
                let mut histogram = [0; 256];
                for &(value, count, _) in &rows {
                    histogram[value] = count;
                }
                let table = auto_level_table(&histogram);
                let (mut differing, mut compared) = (0, 0);
                for (value, count, expected) in rows {
                    let Some(expected) = expected else { continue };
                    let difference = table[value].abs_diff(expected);
                    assert!(difference <= 1, "{case} {channel} {value}");
                    differing += count * u64::from(difference);
                    compared += count;
                }
                assert!(differing * 100 <= compared, "{case} {channel}: {differing}");
            }
        }
    }

    #[test]
    fn a_flat_or_empty_channel_is_left_as_it_is() {
        let identity: [u8; 256] = std::array::from_fn(|value| value as u8);
        assert_eq!(auto_level_table(&[0; 256]), identity);
        let mut flat = [0; 256];
        flat[90] = 1000;
        assert_eq!(auto_level_table(&flat), identity);
    }

    /// Two grays inside the selection stretch to black and white whatever lies
    /// outside it, across more than one tile.
    #[test]
    fn only_selected_pixels_set_the_levels() -> io::Result<()> {
        let mut document = Document::new(600, 4)?;
        let gray = |v| Pixel([v, v, v, 255]);
        for (x, pixel) in document.layer_pixels_mut(0)?.iter_mut().enumerate() {
            let x = x % 600;
            *pixel = match x {
                0..300 if x % 2 == 0 => gray(100),
                0..300 => gray(150),
                _ => gray(if x % 2 == 0 { 0 } else { 255 }),
            };
        }
        let mut editor = Editor::new(document);
        editor.selection = Some(Selection::new(Shape::Rectangle, (0, 0), (299, 3)));
        let registry = Registry::builtin();
        let entry = registry.get("openpaintr.auto_level").expect("registered");
        apply_to_editor(
            &mut editor,
            entry.as_ref(),
            (Pixel::default(), Pixel::default(), 0),
            &ParamBag::new(),
            &CancelToken::default(),
        )?;
        let pixels = editor.active_pixels()?;
        assert_eq!(pixels[0], gray(0));
        assert_eq!(pixels[1], gray(255));
        assert_eq!(pixels[298], gray(0));
        assert_eq!(pixels[300], gray(0));
        assert_eq!(pixels[301], gray(255));
        assert_eq!(editor.history().collect::<Vec<_>>(), ["auto-level"]);
        Ok(())
    }

    /// The corners of an ellipse's bounds hold black and white, which would
    /// leave the grays inside as they are if the histogram counted them.
    #[test]
    fn pixels_inside_the_bounds_but_outside_the_selection_do_not_count() -> io::Result<()> {
        let selection = Selection::new(Shape::Ellipse, (0, 0), (39, 39));
        let gray = |v| Pixel([v, v, v, 255]);
        let mut document = Document::new(40, 40)?;
        for (index, pixel) in document.layer_pixels_mut(0)?.iter_mut().enumerate() {
            let (x, y) = (index as u32 % 40, index as u32 / 40);
            let inside = selection.coverage_u8((x, y)) > 0;
            *pixel = gray(match (inside, x % 2) {
                (true, 0) => 100,
                (true, _) => 150,
                (false, 0) => 0,
                (false, _) => 255,
            });
        }
        assert_eq!(selection.coverage_u8((0, 0)), 0);
        let mut editor = Editor::new(document);
        editor.selection = Some(selection);
        let registry = Registry::builtin();
        let entry = registry.get("openpaintr.auto_level").expect("registered");
        apply_to_editor(
            &mut editor,
            entry.as_ref(),
            (Pixel::default(), Pixel::default(), 0),
            &ParamBag::new(),
            &CancelToken::default(),
        )?;
        let pixels = editor.active_pixels()?;
        assert_eq!(pixels[20 * 40 + 20], gray(0));
        assert_eq!(pixels[20 * 40 + 21], gray(255));
        assert_eq!(pixels[1], gray(255), "outside the selection");
        Ok(())
    }
}
