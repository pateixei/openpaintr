//! Whether a saved file keeps what a document holds.

use std::collections::HashSet;

use openpaintr_core::{BlendMode, Document, Pixel};

use crate::{Codec, Loss, Options};

/// Whether a file that `codec` writes with `options` keeps what `document`
/// holds. The detail that lossy compression discards does not count. A loss
/// that the format declares counts only if the document has what it would take
/// away.
pub fn keeps(codec: &dyn Codec, document: &Document, options: &Options) -> std::io::Result<bool> {
    if codec.format().keeps_document() {
        return Ok(true);
    }
    // One layer whose properties change nothing, or the file lacks them.
    let plain = document.layer_count() == 1
        && document.layer_meta(0).is_some_and(|layer| {
            layer.visible && layer.opacity == 255 && layer.blend == BlendMode::Normal
        });
    if !plain {
        return Ok(false);
    }
    let losses = codec.losses(document, options);
    let harmless = |loss: &Loss| *loss == Loss::Lossy || loss.is_warning();
    if losses.iter().all(harmless) {
        return Ok(true);
    }
    let only_pixel_or_harmless = losses.iter().all(|loss| {
        matches!(
            loss,
            Loss::Lossy
                | Loss::StalePreview
                | Loss::MakerNote
                | Loss::MergeMode
                | Loss::CutEdge
                | Loss::TransparencyRemoved
                | Loss::TransparencyReduced
                | Loss::Colors
        )
    });
    if !only_pixel_or_harmless {
        return Ok(false);
    }
    let Some(pixels) = document.layer_pixels(0) else {
        return Ok(false);
    };
    Ok(losses.into_iter().all(|loss| match loss {
        Loss::Lossy | Loss::StalePreview | Loss::MakerNote | Loss::MergeMode | Loss::CutEdge => {
            true
        }
        Loss::TransparencyRemoved => pixels.iter().all(|pixel| pixel.0[3] == 255),
        Loss::TransparencyReduced => pixels.iter().all(|pixel| matches!(pixel.0[3], 0 | 255)),
        Loss::Colors => few_colors(pixels),
        _ => false,
    }))
}

/// Whether a palette of 256 entries holds every color, counting transparent
/// pixels as one.
fn few_colors(pixels: &[Pixel]) -> bool {
    let mut colors = HashSet::new();
    pixels.iter().all(|pixel| {
        let color = if pixel.0[3] == 0 {
            Pixel::default().0
        } else {
            pixel.0
        };
        colors.insert(color);
        colors.len() <= 256
    })
}
