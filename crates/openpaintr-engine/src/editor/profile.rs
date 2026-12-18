//! Assigning and converting the document's color profile (Color and metadata,
//! step 3). The pixel work is the core's; this module records it in the history.

use std::io;

use super::{Editor, history::Edit};

/// The history label of assigning a profile.
pub const ASSIGN_PROFILE_LABEL: &str = "assign-color-profile";
/// The history label of converting to a profile.
pub const CONVERT_PROFILE_LABEL: &str = "convert-color-profile";

impl Editor {
    /// Gives the document `profile` (empty for none) and keeps its pixel values.
    /// One history entry; nothing is recorded if the profile names the space the
    /// document has (no profile and sRGB are the same) and the file's chunks
    /// already say so. Returns whether the document changed.
    pub fn assign_profile(&mut self, profile: &[u8]) -> io::Result<bool> {
        self.finish_stroke();
        if self.document.has_profile(profile) {
            return Ok(false);
        }
        let before = self.document.metadata().clone();
        self.document.assign_profile(profile)?;
        self.mark_full_refresh();
        self.record(
            ASSIGN_PROFILE_LABEL,
            Edit::Profile {
                layers: Vec::new(),
                metadata: Box::new(before),
            },
        );
        Ok(true)
    }

    /// Converts the pixels of every layer to `target` (empty for sRGB) so that
    /// the colors look the same. One history entry, which holds the layers as
    /// they were; nothing is recorded if `target` names the space the document
    /// has and the file's chunks already say so. Returns whether the document
    /// changed.
    pub fn convert_profile(
        &mut self,
        target: &[u8],
        black_point_compensation: bool,
    ) -> io::Result<bool> {
        self.finish_stroke();
        if self.document.has_profile(target) {
            return Ok(false);
        }
        let before = self.document.metadata().clone();
        let layers: Vec<_> = (0..self.document.layer_count())
            .filter_map(|layer| self.document.layer_pixels_shared(layer))
            .collect();
        self.document
            .convert_profile(target, black_point_compensation)?;
        self.mark_full_refresh();
        self.record(
            CONVERT_PROFILE_LABEL,
            Edit::Profile {
                layers,
                metadata: Box::new(before),
            },
        );
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use openpaintr_core::{BuiltinProfile, Document, Pixel};

    use super::*;

    fn editor() -> io::Result<Editor> {
        let mut document = Document::new(32, 32)?;
        document.add_layer("Second")?;
        for layer in 0..2 {
            let pixels: Vec<Pixel> = (0..32 * 32_u32)
                .map(|i| {
                    let [r, g, b, a] = (i + 17 * layer).wrapping_mul(2_654_435_761).to_le_bytes();
                    Pixel([40 + r / 2, 40 + g / 2, 40 + b / 2, a])
                })
                .collect();
            document.swap_layer_pixels(layer as usize, &mut pixels.into())?;
        }
        Ok(Editor::new(document))
    }

    fn layers(editor: &Editor) -> Vec<Vec<Pixel>> {
        (0..editor.document.layer_count())
            .map(|layer| editor.document.layer_pixels(layer).unwrap().to_vec())
            .collect()
    }

    #[test]
    fn convert_is_one_history_entry_that_undoes_and_redoes_exactly() -> io::Result<()> {
        let mut editor = editor()?;
        let original = layers(&editor);
        let p3 = BuiltinProfile::DisplayP3.bytes();
        let bytes_before = editor.undo_bytes();

        assert!(editor.convert_profile(p3, true)?);
        let converted = layers(&editor);
        assert_ne!(converted, original);
        assert_eq!(editor.document.metadata().color_profile, p3);
        assert_eq!(editor.undo.len(), 1);
        // The entry holds both layers as they were.
        assert!(editor.undo_bytes() >= bytes_before + 2 * 32 * 32 * 4);

        assert!(editor.undo()?);
        assert_eq!(layers(&editor), original);
        assert!(editor.document.metadata().color_profile.is_empty());
        assert_eq!(editor.undo_bytes(), bytes_before);

        assert!(editor.redo()?);
        assert_eq!(layers(&editor), converted);
        assert_eq!(editor.document.metadata().color_profile, p3);
        Ok(())
    }

    #[test]
    fn assign_keeps_the_pixels_and_undoes() -> io::Result<()> {
        let mut editor = editor()?;
        let original = layers(&editor);
        let adobe = BuiltinProfile::AdobeRgb.bytes();

        assert!(editor.assign_profile(adobe)?);
        assert_eq!(layers(&editor), original);
        assert_eq!(editor.document.metadata().color_profile, adobe);
        // Only the profile is held: far less than a layer.
        assert!(editor.undo_bytes() < 32 * 32 * 4);

        assert!(editor.undo()?);
        assert!(editor.document.metadata().color_profile.is_empty());
        assert!(editor.redo()?);
        assert_eq!(editor.document.metadata().color_profile, adobe);
        Ok(())
    }

    #[test]
    fn the_same_profile_or_a_refused_one_records_nothing() -> io::Result<()> {
        let mut editor = editor()?;
        let original = layers(&editor);
        assert!(!editor.assign_profile(&[])?);
        assert!(!editor.convert_profile(&[], false)?);
        assert!(editor.convert_profile(&[9; 400], false).is_err());
        assert!(editor.assign_profile(&[9; 400]).is_err());
        assert!(editor.undo.is_empty());
        assert_eq!(layers(&editor), original);
        Ok(())
    }

    #[test]
    fn no_profile_and_srgb_are_the_same_space_either_way() -> io::Result<()> {
        let srgb = BuiltinProfile::Srgb.bytes();
        for (from, to) in [(&[][..], srgb), (srgb, &[][..])] {
            let mut document = editor()?.document;
            document.assign_profile(from)?;
            let mut editor = Editor::new(document);
            let held: Vec<_> = (0..editor.document.layer_count())
                .filter_map(|layer| editor.document.layer_pixels_shared(layer))
                .collect();
            let bytes = editor.undo_bytes();

            assert!(!editor.assign_profile(to)?);
            assert!(!editor.convert_profile(to, true)?);
            assert!(editor.undo.is_empty());
            assert_eq!(editor.undo_bytes(), bytes);
            assert!(!editor.has_unsaved_edits());
            assert_eq!(editor.document.metadata().color_profile, from);
            for (layer, pixels) in held.iter().enumerate() {
                let now = editor.document.layer_pixels_shared(layer).unwrap();
                assert!(now.shares_buffer(pixels), "{layer}");
            }
        }
        Ok(())
    }

    fn picture(profile: &[u8]) -> io::Result<Document> {
        let mut document = Document::new(32, 32)?;
        let pixels: Vec<Pixel> = (0..32 * 32_u32)
            .map(|i| {
                let [r, g, b, _] = (i + 5).wrapping_mul(2_654_435_761).to_le_bytes();
                Pixel([40 + r / 2, 40 + g / 2, 40 + b / 2, 255])
            })
            .collect();
        document.swap_layer_pixels(0, &mut pixels.into())?;
        document.assign_profile(profile)?;
        Ok(document)
    }

    #[test]
    fn imported_layers_are_converted_to_the_document_profile() -> io::Result<()> {
        let p3 = BuiltinProfile::DisplayP3.bytes();
        // The same picture in sRGB is what the P3 one looks like in sRGB.
        let mut expected = picture(p3)?;
        expected.convert_profile(&[], true)?;

        let mut editor = Editor::new(Document::new(32, 32)?);
        let before = editor.document.layer_count();
        assert!(editor.import_document_layers(picture(p3)?)?);
        assert_eq!(editor.document.layer_count(), before + 1);
        assert_eq!(
            editor.document.layer_pixels(before),
            expected.layer_pixels(0)
        );
        // The file's profile does not come with the layer.
        assert!(editor.document.metadata().color_profile.is_empty());

        // Into a P3 document the layer keeps its values.
        let mut in_p3 = Editor::new(picture(p3)?);
        assert!(!in_p3.import_document_layers(picture(p3)?)?);
        assert_eq!(in_p3.document.layer_pixels(1), picture(p3)?.layer_pixels(0));
        // Without a profile on either side nothing moves.
        let mut plain = Editor::new(Document::new(32, 32)?);
        assert!(!plain.import_document_layers(picture(&[])?)?);
        assert_eq!(
            plain.document.layer_pixels(1),
            picture(&[])?.layer_pixels(0)
        );
        Ok(())
    }

    fn cicp_data(editor: &Editor) -> Vec<Vec<u8>> {
        editor
            .document
            .metadata()
            .blocks
            .iter()
            .map(|block| block.data.clone())
            .collect()
    }

    #[test]
    fn the_chunk_that_states_the_space_follows_the_profile_through_the_history() -> io::Result<()> {
        use openpaintr_core::{Block, BlockFormat, BlockPlace, Metadata};

        let mut document = Document::new(8, 8)?;
        document.set_metadata(Metadata {
            blocks: vec![Block {
                format: BlockFormat::Png,
                kind: u32::from_be_bytes(*b"cICP"),
                place: BlockPlace::Before,
                data: vec![1, 13, 0, 1],
            }],
            ..Metadata::default()
        })?;
        let mut editor = Editor::new(document);

        assert!(editor.convert_profile(BuiltinProfile::DisplayP3.bytes(), true)?);
        assert_eq!(cicp_data(&editor), [vec![12, 13, 0, 1]]);
        assert!(editor.convert_profile(BuiltinProfile::AdobeRgb.bytes(), true)?);
        assert!(cicp_data(&editor).is_empty());

        // Each step undoes to what it was, chunk included.
        assert!(editor.undo()?);
        assert_eq!(cicp_data(&editor), [vec![12, 13, 0, 1]]);
        assert!(editor.undo()?);
        assert_eq!(cicp_data(&editor), [vec![1, 13, 0, 1]]);
        assert!(editor.redo()?);
        assert!(editor.redo()?);
        assert!(cicp_data(&editor).is_empty());
        Ok(())
    }

    #[test]
    fn assigning_a_space_to_an_hdr_picture_drops_its_hdr_chunks_until_undone() -> io::Result<()> {
        use openpaintr_core::{Block, BlockFormat, BlockPlace, Metadata};

        let png = |kind: &[u8; 4], data: &[u8]| Block {
            format: BlockFormat::Png,
            kind: u32::from_be_bytes(*kind),
            place: BlockPlace::Before,
            data: data.to_vec(),
        };
        let hdr = vec![png(b"cICP", &[9, 16, 0, 1]), png(b"cLLI", &[0; 8])];
        let hdr_document = || -> io::Result<Document> {
            let mut document = Document::new(8, 8)?;
            document.set_metadata(Metadata {
                blocks: hdr.clone(),
                ..Metadata::default()
            })?;
            Ok(document)
        };

        // Naming the space it already has (sRGB) still rewrites the file: the
        // HDR chunks go, since a reader would trust them over the profile.
        let mut editor = Editor::new(hdr_document()?);
        assert!(editor.assign_profile(BuiltinProfile::Srgb.bytes())?);
        assert_eq!(
            editor.document.metadata().blocks,
            [png(b"cICP", &[1, 13, 0, 1])]
        );
        assert!(editor.undo()?);
        assert_eq!(editor.document.metadata().blocks, hdr);

        let mut editor = Editor::new(hdr_document()?);
        assert!(editor.assign_profile(BuiltinProfile::DisplayP3.bytes())?);
        assert_eq!(cicp_data(&editor), [vec![12, 13, 0, 1]]);
        assert!(editor.undo()?);
        assert_eq!(editor.document.metadata().blocks, hdr);
        Ok(())
    }
}
