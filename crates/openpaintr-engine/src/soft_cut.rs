//! Pasting back what was cut with partly covered pixels, without the halo.
//!
//! Cut leaves part of such a pixel behind and takes the rest. The two add to the
//! opacity it had, which Normal does not restore and Merge does. Merge is used
//! only where that gives the picture from before the cut: at the place of the
//! cut, with the layer cut from unchanged.

use std::io;

use openpaintr_core::{BlendMode, Document, LayerData, LayerProps, Pixel};

use super::{floating::Image, selection::Point, selection::Selection};

/// Whether `selection` covers some pixels in part.
pub(crate) fn is_soft(selection: &Selection, size: Point) -> bool {
    if size.0 == 0 || size.1 == 0 {
        return false;
    }
    if matches!(
        selection.region,
        super::selection::Region::Shape(super::selection::Shape::Rectangle, _)
    ) {
        return false;
    }
    let bounds = if selection.inverted {
        Some(((0, 0), (size.0 - 1, size.1 - 1)))
    } else {
        selection.bounds(size)
    };
    bounds.is_some_and(|(min, max)| {
        (min.1..=max.1)
            .any(|y| (min.0..=max.0).any(|x| !matches!(selection.coverage_u8((x, y)), 0 | 255)))
    })
}

/// Whether `layer` shows nothing where `image` has something.
fn clear_under(document: &Document, layer: usize, image: &Image) -> bool {
    let Some(meta) = document.layer_meta(layer) else {
        return false;
    };
    if !meta.visible || meta.opacity == 0 {
        return true;
    }
    positions(image).all(|(x, y, pixel)| {
        pixel.0[3] == 0
            || document
                .pixel(layer, x, y)
                .is_none_or(|under| under.0[3] == 0)
    })
}

/// The layer whose state is the one `stamp` names, as the cut left it.
pub(crate) fn source(document: &Document, stamp: u64) -> Option<usize> {
    (0..document.layer_count()).find(|&index| document.layer_revision(index) == Some(stamp))
}

/// Whether `image`, cut from the layer `stamp` names, restores the picture as a
/// Merge layer at `target`, which is empty or about to be added. Nothing may
/// show under the layer cut from, and between it and the piece only other parts
/// of the picture: Merge layers whose opacities, with the piece's, add to no more
/// than full.
pub(crate) fn merges_at(document: &Document, stamp: u64, image: &Image, target: usize) -> bool {
    let Some(source) = source(document, stamp).filter(|&source| source < target) else {
        return false;
    };
    let plain = |layer| {
        document.layer_meta(layer).is_some_and(|meta| {
            meta.visible && meta.opacity == 255 && meta.blend == BlendMode::Normal
        })
    };
    let mut parts = Vec::new();
    for layer in (0..target).filter(|&layer| layer != source) {
        if document.is_cut_edge(layer) || clear_under(document, layer, image) {
            continue;
        }
        let part = layer > source
            && document
                .layer_meta(layer)
                .is_some_and(|meta| meta.opacity == 255 && meta.blend == BlendMode::Merge);
        if !part {
            return false;
        }
        parts.push(layer);
    }
    parts.push(source);
    plain(source)
        && (target == document.layer_count() || plain(target))
        && positions(image).all(|(x, y, piece)| {
            let others: u32 = parts
                .iter()
                .filter_map(|&layer| document.pixel(layer, x, y))
                .map(|pixel| u32::from(pixel.0[3]))
                .sum();
            piece.0[3] == 0 || others + u32::from(piece.0[3]) <= 255
        })
}

/// The layer that keeps the edges of cuts from `source`: the one under it, if it
/// is marked as such.
pub(crate) fn edge_under(document: &Document, source: usize) -> Option<usize> {
    source
        .checked_sub(1)
        .filter(|&layer| document.is_cut_edge(layer))
}

/// Adds to `edge`, the pixels of the layer under `source`, what Normal lacks to
/// restore the picture once `image` was cut from it: shown, that layer does so in
/// programs without the Merge mode. Only pixels that the two share get any, all
/// of it where the picture was opaque.
///
/// With `1 - y` for what the edge lets through, the cut that splits the opacity
/// `t + k` into the piece's `t` and the layer's `k` keeps the result the same if
/// `1 - y'` is `(1 - y)(1 - t - k) / ((1 - t)(1 - k))`.
pub(crate) fn add_to_edge(edge: &mut [Pixel], document: &Document, source: usize, image: &Image) {
    let width = document.dimensions().0;
    for (x, y, piece) in positions(image) {
        let Some(left) = document.pixel(source, x, y) else {
            continue;
        };
        let (taken, kept) = (u64::from(piece.0[3]), u64::from(left.0[3]));
        if taken == 0 || kept == 0 {
            continue;
        }
        let Some(under) = edge.get_mut((y * width + x) as usize) else {
            continue;
        };
        // Neither is full where both have some.
        let (taken, kept) = (taken.min(254), kept.min(254));
        let free = (255 - taken) * (255 - kept);
        let through = u64::from(255 - under.0[3]) * 255 * 255u64.saturating_sub(taken + kept);
        let through = ((through + free / 2) / free).min(255) as u8;
        let color = if under.0[3] == 0 { piece } else { *under };
        if through < 255 {
            *under = Pixel([color.0[0], color.0[1], color.0[2], 255 - through]);
        }
    }
}

/// The pixels of `image` with their places on the canvas.
fn positions(image: &Image) -> impl Iterator<Item = (u32, u32, Pixel)> {
    let width = image.size.0.max(1) as usize;
    image.pixels.iter().enumerate().map(move |(index, &pixel)| {
        let x = image.origin.0 + (index % width) as u32;
        let y = image.origin.1 + (index / width) as u32;
        (x, y, pixel)
    })
}

/// A hidden edge layer holding `pixels`, to be inserted under the layer cut from.
pub(crate) fn edge_layer(
    document: &mut Document,
    pixels: Vec<Pixel>,
    name: String,
) -> io::Result<LayerData> {
    // Made as a layer of the document, and taken out again.
    let index = document.add_layer(name)?;
    let hidden = LayerProps {
        visible: false,
        opacity: 255,
    };
    let made = document
        .swap_layer_pixels(index, &mut pixels.into())
        .and_then(|()| document.set_layer_properties(index, hidden))
        .and_then(|()| document.mark_cut_edge(index));
    let data = document.remove_layer(index)?;
    made.map(|()| data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render_settings::AaMode, selection::Shape};

    #[test]
    fn is_soft_short_circuits_rectangles_and_detects_antialiased_selections() -> io::Result<()> {
        let rect = Selection::new(Shape::Rectangle, (1, 1), (8, 8));
        assert!(!is_soft(&rect, (10, 10)));

        let mut inverted_rect = rect.clone();
        inverted_rect.inverted = true;
        assert!(!is_soft(&inverted_rect, (10, 10)));

        assert!(!is_soft(&rect, (0, 10)));
        assert!(!is_soft(&rect, (10, 0)));

        let ellipse = Selection::new(Shape::Ellipse, (1, 1), (8, 8));
        assert!(is_soft(&ellipse, (10, 10)));

        let feathered = rect.feather_with_aa((10, 10), 50, AaMode::Analytical)?;
        assert!(is_soft(&feathered, (10, 10)));
        Ok(())
    }
}
