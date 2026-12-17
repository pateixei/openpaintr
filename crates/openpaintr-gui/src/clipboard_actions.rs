//! Copying and pasting pixels, documents, and selection masks.

use super::App;
use super::app_settings::PasteResizeBehavior;
use super::dialogs;
use super::editor::canvas_fitting;
use super::geometry::Affine;
use super::i18n::{self, text as tr};
use super::selection::{Selection, Shape};
use super::session::ActiveSession;
use super::transform::Transform;
use super::widgets::max_canvas_side;
use eframe::egui;
use eframe::egui::vec2;
use openpaintr_core::convert_pixels;
use openpaintr_engine::floating::Image;
use std::io;

pub(super) struct PasteResizeDialog {
    pub(super) tab: usize,
    pub(super) image: Image,
    pub(super) cut: Option<u64>,
    pub(super) new_layer: bool,
    /// Whether the colors were converted to the document's profile.
    pub(super) converted: bool,
    pub(super) dont_ask_again: bool,
}

impl App {
    pub(super) fn copy_to_clipboard(&mut self, flattened: bool, cut: bool) {
        self.finish_opacity();
        self.commit_active_session();
        self.tab_mut().editor.finish_stroke();
        let soft = self.tab().editor.has_soft_selection();
        match self.tab().editor.copy_image(flattened) {
            Ok(image) => {
                let mut cut_stamp = None;
                if cut {
                    match self.tab_mut().editor.cut_image() {
                        Ok(changed) => {
                            if changed {
                                self.tab_mut().editor.mark_full_refresh();
                            }
                            let editor = &self.tab().editor;
                            cut_stamp = editor
                                .document
                                .layer_revision(editor.selected)
                                .filter(|_| changed && soft);
                        }
                        Err(error) => {
                            self.report(Err(error), "");
                            return;
                        }
                    }
                }
                let profile = self.tab().editor.document.metadata().color_profile.clone();
                let system = self.clipboard.put_with_profile(image, profile);
                if let Some(stamp) = cut_stamp {
                    self.clipboard.mark_cut(stamp);
                }
                self.report(
                    Ok(()),
                    if system {
                        tr("image-copied")
                    } else {
                        tr("image-copied-internally")
                    },
                );
            }
            Err(error) => self.report(Err(error), ""),
        }
    }

    /// Says that a paste took the Merge mode.
    pub(super) fn report_merge(&mut self) {
        let key = if self.tab_mut().editor.take_edge_missed() {
            "merge-edge-missed"
        } else {
            "merge-mode-applied"
        };
        self.report(Ok(()), tr(key));
    }

    /// Converts a pasted image from the profile it came with to the document's.
    /// Returns the image and whether its colors changed.
    fn convert_pasted(&self, mut image: Image, source: &[u8]) -> io::Result<(Image, bool)> {
        let target = &self.tab().editor.document.metadata().color_profile;
        let width = image.size.0 as usize;
        let converted = convert_pixels(&mut image.pixels, width, source, target)?;
        Ok((image, converted))
    }

    /// Pastes the clipboard's image; one larger than the canvas may expand
    /// it, to at most `limit` pixels a side.
    pub(super) fn paste_from_clipboard(&mut self, new_layer: bool, limit: u32) {
        self.finish_opacity();
        self.commit_active_session();
        let image = match self.clipboard.get() {
            Ok(image) => image,
            Err(error) => {
                self.report(Err(error), "");
                return;
            }
        };
        let source = self.clipboard.profile_of(&image);
        let (image, converted) = match self.convert_pasted(image, &source) {
            Ok(pasted) => pasted,
            Err(error) => {
                self.report(Err(error), "");
                return;
            }
        };
        // Converted colors no longer match what a cut set aside, so its soft
        // edges are not restored.
        let cut = self.clipboard.cut_of(&image);
        let canvas = self.tab().editor.document.dimensions();
        let larger = image.size.0 > canvas.0 || image.size.1 > canvas.1;
        let fitting = canvas_fitting(canvas, image.size);
        if larger && fitting.0.max(fitting.1) > limit {
            // The canvas cannot grow that far: the image is pasted as it is.
            self.apply_paste(image, cut, new_layer, false, converted);
            self.report(Ok(()), tr("clipboard-image-too-large"));
            return;
        }
        if larger {
            match self.settings.paste_resize {
                PasteResizeBehavior::Ask => {
                    self.paste_resize_dialog = Some(PasteResizeDialog {
                        tab: self.active_tab,
                        image,
                        cut,
                        new_layer,
                        converted,
                        dont_ask_again: false,
                    });
                    return;
                }
                PasteResizeBehavior::Expand => {
                    self.apply_paste(image, cut, new_layer, true, converted);
                    return;
                }
                PasteResizeBehavior::Keep => {}
            }
        }
        self.apply_paste(image, cut, new_layer, false, converted);
    }

    pub(super) fn apply_paste(
        &mut self,
        mut image: Image,
        cut: Option<u64>,
        new_layer: bool,
        expand: bool,
        converted: bool,
    ) {
        if new_layer {
            let result = self
                .tab_mut()
                .editor
                .paste_cut_into_new_layer_expanding(image, cut, expand);
            let merged = matches!(result, Ok(true));
            self.finish_geometry(result.map(drop));
            if merged {
                self.report_merge();
            } else if converted {
                self.show_notice(tr("color-profile-converted-paste").into(), false, None);
            }
            return;
        }
        if expand {
            match self.tab_mut().editor.expand_canvas_to_fit(image.size) {
                Ok(true) => {
                    self.finish_geometry(Ok(()));
                    image.origin = (0, 0);
                }
                Ok(false) => {}
                Err(error) => {
                    self.report(Err(error), "");
                    return;
                }
            }
        }
        let size = self.tab().editor.document.dimensions();
        image.origin = image.clamped_origin(size);
        let end = (
            (image.origin.0 + image.size.0.saturating_sub(1)).min(size.0 - 1),
            (image.origin.1 + image.size.1.saturating_sub(1)).min(size.1 - 1),
        );
        let min = vec2(image.origin.0 as f32, image.origin.1 as f32);
        let max = vec2(end.0 as f32 + 1.0, end.1 as f32 + 1.0);
        let mut affine = Affine::centered(size);
        let center = (min + max) * 0.5;
        affine.center = (f64::from(center.x), f64::from(center.y));
        let tab = self.tab_mut();
        let recorded = tab.editor.set_selection(
            Some(Selection::new(Shape::Rectangle, image.origin, end)),
            "paste",
        );
        let recorded_selection = recorded.then(|| tab.editor.undo_len());
        tab.editor.restore_cut(&image, cut);
        let mut transform = Transform::with_floating(affine, (min, max), image);
        transform.recorded_selection = recorded_selection;
        tab.session = Some(ActiveSession::Transform(transform));
        tab.editor.mark_full_refresh();
        if converted {
            self.show_notice(tr("color-profile-converted-paste").into(), false, None);
        }
    }

    pub(super) fn paste_resize_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.paste_resize_dialog.take() else {
            return;
        };
        let Some(canvas) = self
            .tabs
            .get(dialog.tab)
            .map(|tab| tab.editor.document.dimensions())
        else {
            return;
        };
        let mut choice: Option<Option<bool>> = None;
        let response = dialogs::modal(ctx, "paste_resize_modal").show(ctx, |ui| {
            ui.set_max_width(400.0);
            ui.heading(tr("paste-resize-title"));
            ui.add_space(6.0);
            let iw = dialog.image.size.0.to_string();
            let ih = dialog.image.size.1.to_string();
            let cw = canvas.0.to_string();
            let ch = canvas.1.to_string();
            ui.label(i18n::format("paste-resize-body", &[&iw, &ih, &cw, &ch]));
            ui.add_space(8.0);
            ui.checkbox(&mut dialog.dont_ask_again, tr("dont-ask-again"));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button(tr("expand-canvas")).clicked() {
                    choice = Some(Some(true));
                }
                if ui.button(tr("keep-canvas-size")).clicked() {
                    choice = Some(Some(false));
                }
                if ui.button(tr("cancel")).clicked() {
                    choice = Some(None);
                }
            });
        });
        if response.should_close() {
            choice = Some(None);
        }
        match choice {
            None => self.paste_resize_dialog = Some(dialog),
            Some(None) => {}
            Some(Some(expand)) => {
                if dialog.dont_ask_again {
                    self.settings.paste_resize = if expand {
                        PasteResizeBehavior::Expand
                    } else {
                        PasteResizeBehavior::Keep
                    };
                    self.save_settings();
                }
                self.switch_tab(dialog.tab);
                self.apply_paste(
                    dialog.image,
                    dialog.cut,
                    dialog.new_layer,
                    expand,
                    dialog.converted,
                );
            }
        }
    }

    pub fn paste_new_document(&mut self, ctx: &egui::Context) {
        let result = (|| {
            let image = self.clipboard.get()?;
            let source = self.clipboard.profile_of(&image);
            let (width, height) = image.size;
            let limit = max_canvas_side(ctx) as usize;
            if width.max(height) as usize > limit {
                return Err(io::Error::other(tr("clipboard-image-too-large")));
            }
            let mut doc = super::new_document(width, height)?;
            doc.swap_layer_pixels(0, &mut image.pixels.into())?;
            // The new image keeps the colors it was copied with. A profile that
            // cannot be used is left out: the image shows as sRGB either way.
            if openpaintr_core::check_profile(&source).is_ok() {
                doc.assign_profile(&source)?;
            }
            self.open_in_new_tab(doc, super::i18n::logical_text("image-pasted").into(), None);
            self.tab_mut().editor.mark_new_content();
            Ok(())
        })();
        self.report(result, "");
    }

    pub(super) fn copy_mask(&mut self) {
        let dims = self.tab().editor.document.dimensions();
        if let Some(mask) = &self.tab().editor.selection {
            self.clipboard.mask = Some((mask.clone(), dims));
        }
    }

    pub(super) fn paste_mask(&mut self, mode: super::selection::Combine) {
        self.commit_active_session();
        let Some((mask, old_size)) = &self.clipboard.mask else {
            return;
        };
        let size = self.tab().editor.document.dimensions();
        let result = mask
            .fit_to(*old_size, size)
            .and_then(|mask| mask.combine(self.tab().editor.selection.as_ref(), size, mode));
        match result {
            Ok(mask) => {
                self.tab_mut()
                    .editor
                    .set_selection(Some(mask), "paste-mask");
            }
            Err(error) => self.report(Err(error), ""),
        }
    }
}
