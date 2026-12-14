//! Cropping, and the dialogs that resize the image or the canvas.

use super::dialog_chrome::{Button, Chrome};
use super::dialogs::{escaped, modal};
use super::geometry::{Resampling, anchor_offset, constrained_size};
use super::i18n::text as tr;
use super::selection::Point;
use super::widgets::translated;
use super::widgets::{dimension_inputs, enum_combo, max_canvas_side, max_texture_side};
use super::{App, geometry};
use eframe::egui;
use openpaintr_core::Document;
use std::io;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum SizeKind {
    Resize,
    Canvas,
}

pub struct SizeDialog {
    pub(super) tab: usize,
    pub(super) kind: SizeKind,
    pub(super) dimensions: Point,
    pub(super) original: Point,
    pub(super) proportional: bool,
    pub(super) anchor: (i64, i64),
    pub(super) method: Resampling,
}

pub(super) fn resampling_selector(ui: &mut egui::Ui, method: &mut Resampling) {
    enum_combo(
        ui,
        "resampling",
        None,
        method,
        &Resampling::ALL,
        translated(Resampling::label_key),
    );
}

impl App {
    pub(super) fn crop(&mut self, ctx: &egui::Context) {
        self.commit_active_session();
        let dimensions = self.tab().editor.document.dimensions();
        let Some((min, max)) = self
            .tab()
            .editor
            .selection
            .as_ref()
            .and_then(|selection| selection.bounds(dimensions))
        else {
            return;
        };
        let size = super::selection::bounds_size((min, max));
        let limit = max_texture_side(ctx);
        if size.0.max(size.1) as usize > limit {
            self.report(Err(io::Error::other(tr("selection-too-large"))), "");
            return;
        }
        let selected = self.tab().editor.selected;
        let result = {
            let tab = self.tab();
            let selection = tab.editor.selection.as_ref().unwrap();
            geometry::crop(&tab.editor.document, selection)
        };
        self.install_geometry(result, selected, "crop-selection");
    }

    pub(super) fn install_geometry(
        &mut self,
        result: io::Result<Document>,
        selected: usize,
        label: &'static str,
    ) {
        self.finish_opacity();
        self.commit_active_session();
        let result = result.and_then(|document| {
            self.tab_mut()
                .editor
                .replace_geometry(document, selected, label)
        });
        if result.is_ok() {
            let view = &mut self.tab_mut().view;
            view.centered = false;
            view.scroll_to = None;
        }
        self.finish_geometry(result);
    }

    pub(super) fn finish_geometry(&mut self, result: io::Result<()>) {
        if result.is_ok() {
            self.tab_mut().editor.mark_full_refresh();
        }
        self.report(result, "");
    }

    pub fn geometry_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(mut dialog) = self.size_dialog.take() {
            let limit = max_canvas_side(ctx);
            let response = modal(ctx, "dimensions").show(ctx, |ui| {
                let chrome = Chrome::with_width_salt(ui, "dimensions", dialog.kind, 320.0);
                let close = chrome.header(
                    ui,
                    if dialog.kind == SizeKind::Resize {
                        tr("resize")
                    } else {
                        tr("canvas-size")
                    },
                );
                ui.horizontal(|ui| {
                    let (w, h) = dimension_inputs(
                        ui,
                        &mut dialog.dimensions.0,
                        &mut dialog.dimensions.1,
                        limit,
                        true,
                    );
                    if dialog.kind == SizeKind::Resize && dialog.proportional {
                        if w {
                            dialog.dimensions =
                                constrained_size(dialog.dimensions.0, dialog.original, limit);
                        } else if h {
                            let (height, width) = constrained_size(
                                dialog.dimensions.1,
                                (dialog.original.1, dialog.original.0),
                                limit,
                            );
                            dialog.dimensions = (width, height);
                        }
                    }
                });
                if dialog.kind == SizeKind::Resize {
                    ui.checkbox(&mut dialog.proportional, tr("maintain-aspect"));
                    resampling_selector(ui, &mut dialog.method);
                } else {
                    ui.label(tr("anchor"));
                    for row in 0..3 {
                        ui.horizontal(|ui| {
                            for col in 0..3 {
                                ui.selectable_value(
                                    &mut dialog.anchor,
                                    (col, row),
                                    [["↖", "↑", "↗"], ["←", "•", "→"], ["↙", "↓", "↘"]]
                                        [row as usize][col as usize],
                                );
                            }
                        });
                    }
                }
                let clicked = chrome.footer(
                    ui,
                    |_| {},
                    &[Button::new(tr("cancel")), Button::primary(tr("apply"))],
                );
                chrome.end(ui);
                (clicked == Some(1), close || clicked == Some(0))
            });
            if response.inner.0 {
                if self.tabs.get(dialog.tab).is_none() {
                    return;
                }
                self.switch_tab(dialog.tab);
                self.finish_opacity();
                self.commit_active_session();
                let tab = self.tab();
                let selected = tab.editor.selected;
                let size = dialog.dimensions;
                let (result, label) = if dialog.kind == SizeKind::Resize {
                    (
                        geometry::resize(&tab.editor.document, size, dialog.method),
                        "resize",
                    )
                } else {
                    let shift = anchor_offset(dialog.original, size, dialog.anchor);
                    (
                        geometry::canvas_size(&tab.editor.document, size, shift),
                        "canvas-size",
                    )
                };
                self.install_geometry(result, selected, label);
            } else if !response.inner.1 && !escaped(&response) {
                self.size_dialog = Some(dialog);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use openpaintr_core::Pixel;

    use super::*;

    #[test]
    fn crop_clears_color_outside_irregular_mask_and_undo_restores_document() -> io::Result<()> {
        let context = egui::Context::default();
        let mut document = Document::new(8, 8)?;
        let red = Pixel([244, 12, 23, 255]);
        document.fill_layer(0, red)?;
        let mut app = App::new(&context, document);
        let mask = super::super::Selection::lasso((8, 8), &[(1, 1), (6, 1), (1, 6)])?;
        let (min, max) = mask.bounds((8, 8)).unwrap();
        app.tab_mut()
            .editor
            .set_selection(Some(mask.clone()), "Laço");
        app.crop(&context);
        assert_eq!(
            app.tab().editor.document.dimensions(),
            (max.0 - min.0 + 1, max.1 - min.1 + 1)
        );
        assert_eq!(app.tab().editor.document.pixel(0, 1, 1), Some(red));
        assert_eq!(
            &app.tab().editor.document.pixel(0, 0, 0).unwrap().0[..3],
            &red.0[..3]
        );
        assert_eq!(
            app.tab()
                .editor
                .document
                .pixel(0, max.0 - min.0, max.1 - min.1),
            Some(Pixel::default())
        );
        assert!(app.tab_mut().editor.undo()?);
        assert_eq!(app.tab().editor.document.dimensions(), (8, 8));
        assert_eq!(app.tab().editor.selection, Some(mask));
        Ok(())
    }
}
