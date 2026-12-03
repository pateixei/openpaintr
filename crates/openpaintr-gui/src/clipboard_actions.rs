//! Copying and pasting pixels, documents, and selection masks.

use super::App;
use super::app_settings::PasteResizeBehavior;
use super::dialog_chrome::{Button, Chrome};
use super::dialogs::{self, escaped};
use super::geometry::{self, Affine};
use super::i18n::{self, text as tr};
use super::selection::{Selection, Shape};
use super::session::ActiveSession;
use super::transform::{PasteBase, Transform};
use super::widgets::max_canvas_side;
use eframe::egui;
use eframe::egui::vec2;
use openpaintr_engine::floating::Image;
use std::io;

pub(super) struct PasteResizeDialog {
    pub(super) image: Image,
    pub(super) cut: Option<u64>,
    pub(super) new_layer: bool,
    pub(super) dont_ask_again: bool,
}

impl App {
    pub(super) fn copy_to_clipboard(&mut self, flattened: bool, cut: bool) {
        self.finish_opacity();
        self.commit_active_session();
        self.tab_mut().editor.finish_stroke();
        match self.tab().editor.copy_image(flattened) {
            Ok(image) => {
                let system = self.clipboard.put(image);
                if cut {
                    let soft = self.tab().editor.has_soft_selection();
                    match self.tab_mut().editor.cut_image() {
                        Ok(changed) => {
                            if changed {
                                self.tab_mut().editor.mark_full_refresh();
                            }
                            let editor = &self.tab().editor;
                            if let Some(stamp) = editor
                                .document
                                .layer_revision(editor.selected)
                                .filter(|_| changed && soft)
                            {
                                self.clipboard.mark_cut(stamp);
                            }
                        }
                        Err(error) => {
                            self.report(Err(error), "");
                            return;
                        }
                    }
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

    pub(super) fn paste_from_clipboard(&mut self, ctx: &egui::Context, new_layer: bool) {
        self.finish_opacity();
        self.commit_active_session();
        let image = match self.clipboard.get() {
            Ok(image) => image,
            Err(error) => {
                self.report(Err(error), "");
                return;
            }
        };
        let cut = self.clipboard.cut_of(&image);
        let canvas = self.tab().editor.document.dimensions();
        let larger = image.size.0 > canvas.0 || image.size.1 > canvas.1;
        if larger {
            match self.settings.paste_resize {
                PasteResizeBehavior::Ask => {
                    self.paste_resize_dialog = Some(PasteResizeDialog {
                        image,
                        cut,
                        new_layer,
                        dont_ask_again: false,
                    });
                    return;
                }
                PasteResizeBehavior::Expand => {
                    self.apply_paste(image, cut, new_layer, true, Some(max_canvas_side(ctx)));
                    return;
                }
                PasteResizeBehavior::Keep => {}
            }
        }
        self.apply_paste(image, cut, new_layer, false, None);
    }

    pub(super) fn apply_paste(
        &mut self,
        mut image: Image,
        cut: Option<u64>,
        new_layer: bool,
        expand: bool,
        max_side: Option<u32>,
    ) -> bool {
        if expand {
            let cur = self.tab().editor.document.dimensions();
            let target = (cur.0.max(image.size.0), cur.1.max(image.size.1));
            if let Some(limit) = max_side
                && target.0.max(target.1) > limit
            {
                self.report(Err(io::Error::other(tr("clipboard-image-too-large"))), "");
                return false;
            }
        }
        if new_layer {
            let result = self
                .tab_mut()
                .editor
                .paste_cut_into_new_layer_expanding(image, cut, expand);
            let ok = result.is_ok();
            let merged = matches!(result, Ok(true));
            self.finish_geometry(result.map(drop));
            if merged {
                self.report_merge();
            }
            return ok;
        }
        let previous_selection = self.tab().editor.selection.clone();
        let mut previous_document = None;
        if expand {
            let cur = self.tab().editor.document.dimensions();
            let target = (cur.0.max(image.size.0), cur.1.max(image.size.1));
            if target != cur {
                match geometry::canvas_size(&self.tab().editor.document, target, (0, 0)) {
                    Ok(next) => {
                        let tab = self.tab_mut();
                        let old = std::mem::replace(&mut tab.editor.document, next);
                        previous_document = Some(old);
                        tab.view.scroll_to = Some(eframe::egui::Vec2::ZERO);
                        image.origin = (0, 0);
                    }
                    Err(error) => {
                        self.report(Err(error), "");
                        return false;
                    }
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
        tab.editor.selection = Some(Selection::new(Shape::Rectangle, image.origin, end));
        tab.editor.restore_cut(&image, cut);
        let mut transform = Transform::with_floating(affine, (min, max), image);
        transform.paste_base = Some(PasteBase {
            previous_document,
            previous_selection,
        });
        tab.session = Some(ActiveSession::Transform(transform));
        tab.editor.mark_full_refresh();
        true
    }

    pub(super) fn paste_resize_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.paste_resize_dialog.take() else {
            return;
        };
        let canvas = self.tab().editor.document.dimensions();
        let response = dialogs::modal(ctx, "paste_resize_modal").show(ctx, |ui| {
            let chrome = Chrome::new(ui, "paste_resize_modal", 400.0);
            let close = chrome.header(ui, tr("paste-resize-title"));
            let iw = dialog.image.size.0.to_string();
            let ih = dialog.image.size.1.to_string();
            let cw = canvas.0.to_string();
            let ch = canvas.1.to_string();
            ui.label(i18n::format("paste-resize-body", &[&iw, &ih, &cw, &ch]));
            ui.add_space(6.0);
            ui.checkbox(&mut dialog.dont_ask_again, tr("dont-ask-again"));
            let clicked = chrome.footer(
                ui,
                |_| {},
                &[
                    Button::new(tr("cancel")),
                    Button::new(tr("keep-canvas-size")),
                    Button::primary(tr("expand-canvas")),
                ],
            );
            chrome.end(ui);
            if close || clicked == Some(0) {
                Some(None)
            } else if clicked == Some(1) {
                Some(Some(false))
            } else if clicked == Some(2) {
                Some(Some(true))
            } else {
                None
            }
        });
        let choice = match response.inner {
            None if escaped(&response) => Some(None),
            other => other,
        };
        match choice {
            None => self.paste_resize_dialog = Some(dialog),
            Some(None) => {}
            Some(Some(expand)) => {
                let pasted = self.apply_paste(
                    dialog.image,
                    dialog.cut,
                    dialog.new_layer,
                    expand,
                    Some(max_canvas_side(ctx)),
                );
                if pasted && dialog.dont_ask_again {
                    self.settings.paste_resize = if expand {
                        PasteResizeBehavior::Expand
                    } else {
                        PasteResizeBehavior::Keep
                    };
                    self.save_settings();
                }
            }
        }
    }

    pub fn paste_new_document(&mut self, ctx: &egui::Context) {
        let result = (|| {
            let image = self.clipboard.get()?;
            let (width, height) = image.size;
            let limit = max_canvas_side(ctx) as usize;
            if width.max(height) as usize > limit {
                return Err(io::Error::other(tr("clipboard-image-too-large")));
            }
            let mut doc = super::new_document(width, height)?;
            doc.swap_layer_pixels(0, &mut image.pixels.into())?;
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
        let Some((mask, old_size)) = &self.clipboard.mask else {
            return;
        };
        let size = self.tab().editor.document.dimensions();
        let result = mask
            .fit_to(*old_size, size)
            .and_then(|mask| mask.combine(self.tab().editor.selection.as_ref(), size, mode));
        match result {
            Ok(mask) => self
                .tab_mut()
                .editor
                .set_selection(Some(mask), "paste-mask"),
            Err(error) => self.report(Err(error), ""),
        }
    }
}
