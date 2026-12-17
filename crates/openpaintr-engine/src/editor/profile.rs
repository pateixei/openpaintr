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
    /// One history entry; nothing is recorded if the profile is the one the
    /// document has. Returns whether the document changed.
    pub fn assign_profile(&mut self, profile: &[u8]) -> io::Result<bool> {
        self.finish_stroke();
        let before = self.document.metadata().color_profile.clone();
        if before == profile {
            return Ok(false);
        }
        self.document.assign_profile(profile)?;
        self.mark_full_refresh();
        self.record(
            ASSIGN_PROFILE_LABEL,
            Edit::Profile {
                layers: Vec::new(),
                profile: before,
            },
        );
        Ok(true)
    }

    /// Converts the pixels of every layer to `target` (empty for sRGB) so that
    /// the colors look the same. One history entry, which holds the layers as
    /// they were. Returns whether the document changed.
    pub fn convert_profile(
        &mut self,
        target: &[u8],
        black_point_compensation: bool,
    ) -> io::Result<bool> {
        self.finish_stroke();
        let before = self.document.metadata().color_profile.clone();
        if before == target {
            return Ok(false);
        }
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
                profile: before,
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
}
