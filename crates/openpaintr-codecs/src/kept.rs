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
    if losses.iter().any(|loss| {
        !matches!(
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
    }) {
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

#[cfg(test)]
mod tests {
    use openpaintr_core::{Document, Pixel};

    use crate::{Alpha, Capabilities, Codec, Format, Loss, MetadataKinds, Options, Probe, keeps};

    /// A codec that declares one format and reports fixed losses.
    struct FakeCodec {
        format: Format,
        losses: Vec<Loss>,
    }

    impl Codec for FakeCodec {
        fn format(&self) -> &Format {
            &self.format
        }

        fn probe(&self, _: &[u8]) -> Probe {
            Probe::No
        }

        fn losses(&self, _: &Document, _: &Options) -> Vec<Loss> {
            self.losses.clone()
        }
    }

    fn codec(losses: Vec<Loss>) -> FakeCodec {
        FakeCodec {
            format: Format {
                id: "fake.test",
                name_key: "format.fake",
                name: "Fake",
                extensions: &["fake"],
                media_type: "application/x-fake",
                capabilities: Capabilities {
                    read: true,
                    write: true,
                    layers: false,
                    blend_modes: false,
                    alpha: Alpha::None,
                    animation: false,
                    lossy: false,
                    metadata: MetadataKinds::default(),
                    max_side: None,
                },
            },
            losses,
        }
    }

    fn opaque_document() -> Document {
        Document::from_pixels(1, 1, vec![Pixel([1, 2, 3, 255])], None).expect("document")
    }

    #[test]
    fn keeps_transparency_removed_only_when_no_pixel_is_semi_transparent() -> std::io::Result<()> {
        let document = opaque_document();
        let codec = codec(vec![Loss::TransparencyRemoved]);
        assert!(keeps(&codec, &document, &Options::default())?);

        let mut pixels = document.layer_pixels(0).expect("pixels").to_vec();
        pixels[0] = Pixel([1, 2, 3, 128]);
        let see_through = Document::from_pixels(1, 1, pixels, None).expect("document with alpha");
        assert!(!keeps(&codec, &see_through, &Options::default())?);
        Ok(())
    }

    #[test]
    fn keeps_is_false_when_metadata_is_discarded() -> std::io::Result<()> {
        let document = opaque_document();
        let codec = codec(vec![Loss::MetadataDiscarded]);
        assert!(!keeps(&codec, &document, &Options::default())?);
        Ok(())
    }
}
