mod layer_alert;
mod recent_files;
mod save_dialog;

pub use layer_alert::{LayerAlertAction, LayerAlertDialog};
pub use recent_files::RecentFiles;
pub use save_dialog::{SaveDialogAction, SaveOptionsDialog, WritePolicy, initial_write_policy};

use super::dialog_chrome::{Button, Chrome};
use super::file_actions::{SaveAim, SaveOutcome, new_document};
use super::i18n::text as tr;
use super::theme::ResolvedAppearance;
use super::widgets::{blend_mode_combo, dimension_inputs, max_canvas_side, opacity_slider};
use super::{App, MAX_BRUSH_DIAMETER, i18n, window_chrome};
use eframe::egui;
use eframe::egui::Color32;
use openpaintr_core::{LayerMeta, is_valid_layer_name};

pub(super) fn modal(ctx: &egui::Context, id: &str) -> egui::Modal {
    let modal = movable(ctx, id);
    let fullscreen = ctx.input(|input| input.viewport().fullscreen.unwrap_or(false));
    let radius = window_chrome::corner_radius(ctx, fullscreen);
    // Keep the shaded area inside the rounded window while retaining the modal's input blocker.
    ctx.layer_painter(modal.area.layer()).rect_filled(
        ctx.content_rect(),
        radius,
        modal.backdrop_color,
    );
    unshaded(modal, ctx)
}

/// A modal dialog that leaves what is behind it as it is, for dialogs whose
/// preview the picture shows, as Paint.NET's adjustments and effects do.
pub(super) fn modal_over_preview(ctx: &egui::Context, id: &str) -> egui::Modal {
    unshaded(movable(ctx, id), ctx)
}

/// Maximum center-offset for a draggable modal dialog so its header remains
/// reachable inside the window even after a resize.
fn dialog_offset_limit(ctx: &egui::Context) -> egui::Vec2 {
    ((ctx.content_rect().size() - egui::vec2(120.0, 80.0)) * 0.5).max(egui::Vec2::ZERO)
}

/// The modal dialog `id`, where its header was dragged to; see [`drag`].
fn movable(ctx: &egui::Context, id: &str) -> egui::Modal {
    let id = egui::Id::new(id);
    let limit = dialog_offset_limit(ctx);
    let offset = ctx.data_mut(|data| {
        let entry = data.get_temp_mut_or_default::<egui::Vec2>(offset_id(id));
        *entry = entry.clamp(-limit, limit);
        *entry
    });
    let area = egui::Modal::default_area(id).anchor(egui::Align2::CENTER_CENTER, offset);
    egui::Modal::new(id).area(area)
}

/// Where a dialog sits, as an offset from the window's center.
fn offset_id(id: egui::Id) -> egui::Id {
    id.with("offset")
}

/// Moves the dialog `id` by `delta`, keeping it within the window.
pub(super) fn drag(ctx: &egui::Context, id: &str, delta: egui::Vec2) {
    if delta == egui::Vec2::ZERO {
        return;
    }
    let id = offset_id(egui::Id::new(id));
    let limit = dialog_offset_limit(ctx);
    ctx.data_mut(|data| {
        let offset = data.get_temp_mut_or_default::<egui::Vec2>(id);
        *offset = (offset.clamp(-limit, limit) + delta).clamp(-limit, limit);
    });
    ctx.request_repaint();
}

/// Whether the person left the dialog with Escape. Unlike egui's
/// `should_close`, a click outside it does nothing: as in Paint.NET, the dialog
/// waits for an answer.
pub(super) fn escaped<T>(response: &egui::ModalResponse<T>) -> bool {
    let ctx = &response.response.ctx;
    response.response.should_close()
        || (response.is_top_modal
            && !response.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
}

fn unshaded(modal: egui::Modal, ctx: &egui::Context) -> egui::Modal {
    let radius = ResolvedAppearance::active(ctx)
        .settings
        .corners
        .dialog_radius();
    modal
        .backdrop_color(Color32::TRANSPARENT)
        .frame(egui::Frame::popup(&ctx.style()).corner_radius(radius))
}

pub struct LayerPropertiesDialog {
    pub tab: usize,
    pub layer: usize,
    pub original: LayerMeta,
    pub draft: LayerMeta,
    pub error: Option<String>,
}

impl LayerPropertiesDialog {
    pub fn new(layer: usize, meta: LayerMeta) -> Self {
        Self {
            tab: 0,
            layer,
            original: meta.clone(),
            draft: meta,
            error: None,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> LayerDialogAction {
        let mut live_changed = false;
        let response = modal(ctx, "layer_properties").show(ctx, |ui| {
            let width = (ctx.content_rect().width() - 40.0).clamp(280.0, 380.0);
            ui.set_width(width);
            let chrome = Chrome::new(ui, "layer_properties", width);
            let close = chrome.header(ui, tr("layer-properties"));
            ui.horizontal(|ui| {
                ui.label(tr("name"));
                if ui.text_edit_singleline(&mut self.draft.name).changed() {
                    self.error = None;
                }
            });
            if ui
                .checkbox(&mut self.draft.visible, tr("visible"))
                .changed()
            {
                live_changed = true;
            }
            live_changed |= ui
                .add(opacity_slider(&mut self.draft.opacity).text(tr("opacity")))
                .changed();
            live_changed |= blend_mode_combo(
                ui,
                egui::ComboBox::new("blend-mode", tr("blend-mode")),
                &mut self.draft.blend,
            );
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            let clicked = chrome.footer(
                ui,
                |_| {},
                &[Button::new(tr("cancel")), Button::primary(tr("ok"))],
            );
            chrome.end(ui);
            (clicked == Some(1), close || clicked == Some(0))
        });
        let (ok, cancel) = response.inner;
        if ok {
            if !is_valid_layer_name(&self.draft.name) {
                self.error = Some(tr("invalid-layer-name").into());
                LayerDialogAction::Open(live_changed)
            } else {
                LayerDialogAction::Confirm
            }
        } else if cancel || escaped(&response) {
            LayerDialogAction::Cancel
        } else {
            LayerDialogAction::Open(live_changed)
        }
    }
}

pub enum LayerDialogAction {
    Open(bool),
    Confirm,
    Cancel,
}

pub(super) fn format_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

impl App {
    /// Goes on with the close that waited for a save, as `outcome` says. A save
    /// that is canceled or fails stops the close and keeps the document open.
    pub(super) fn finish_close_save(&mut self, ctx: &egui::Context, outcome: SaveOutcome) {
        match outcome {
            SaveOutcome::Pending => {
                if let Some(pending) = &mut self.pending_close {
                    pending.waiting_save_dialog = true;
                }
            }
            SaveOutcome::SavedKept => {
                if let Some(pending) = self.pending_close.take()
                    && pending.waiting_save_dialog
                {
                    self.advance_close_flow(ctx, pending.scope, pending.tab_index);
                }
            }
            SaveOutcome::SavedNotKept => {
                if let Some(pending) = self.pending_close.take()
                    && pending.waiting_save_dialog
                {
                    // A save that left something out is asked about again.
                    if self.tabs[pending.tab_index].editor.has_unsaved_edits() {
                        self.begin_close_flow(ctx, pending.scope);
                    } else {
                        self.advance_close_flow(ctx, pending.scope, pending.tab_index);
                    }
                }
            }
            SaveOutcome::Cancelled | SaveOutcome::Failed => {
                if self
                    .pending_close
                    .as_ref()
                    .is_some_and(|p| p.waiting_save_dialog)
                {
                    self.pending_close = None;
                }
            }
        }
    }

    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        if self.tool_size_popup {
            let mut open = true;
            egui::Window::new(tr("stroke-size"))
                .id(egui::Id::new("stroke_size"))
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.add(
                        egui::Slider::new(&mut self.tool_settings.diameter, 1..=MAX_BRUSH_DIAMETER)
                            .suffix(" px")
                            .text(tr("size")),
                    );
                });
            if !open {
                self.tool_size_popup = false;
            }
        }

        if let Some(pending) = &self.pending_close
            && !pending.waiting_save_dialog
        {
            let scope = pending.scope;
            let tab_index = pending.tab_index;
            let doc_name = self.tabs[tab_index].title();
            let needs_document = pending.needs_document;
            let response = modal(ctx, "discard").show(ctx, |ui| {
                let chrome = Chrome::new(ui, "discard", 360.0);
                let close = chrome.header(ui, &i18n::format("save-changes", &[&doc_name]));
                let save = if needs_document {
                    ui.label(tr("close-not-kept"));
                    tr("save-as-document")
                } else {
                    tr("save-continue")
                };
                let clicked = chrome.footer(
                    ui,
                    |_| {},
                    &[
                        Button::primary(save),
                        Button::new(tr("discard-continue")),
                        Button::new(tr("cancel")),
                    ],
                );
                chrome.end(ui);
                (
                    clicked == Some(0),
                    clicked == Some(1),
                    close || clicked == Some(2),
                )
            });
            let (save, discard, cancel) = response.inner;
            if discard {
                self.pending_close = None;
                self.advance_close_flow(ctx, scope, tab_index);
            } else if save {
                self.switch_tab(tab_index);
                let outcome = if needs_document {
                    self.flush_edits();
                    self.prompt_save_options(ctx, SaveAim::Document);
                    SaveOutcome::Pending
                } else {
                    self.save_project(ctx, false)
                };
                match outcome {
                    SaveOutcome::SavedKept => {
                        self.pending_close = None;
                        self.advance_close_flow(ctx, scope, tab_index);
                    }
                    // A save that left the document's layers out is asked about again.
                    SaveOutcome::SavedNotKept => self.begin_close_flow(ctx, scope),
                    SaveOutcome::Pending
                        if self.save_dialog.is_some()
                            || self.file_dialog.is_some()
                            || self.layer_alert.is_some()
                            || self.file_io.is_some() =>
                    {
                        if let Some(pending) = &mut self.pending_close {
                            pending.waiting_save_dialog = true;
                        }
                    }
                    // No save comes of it, so the close stops.
                    SaveOutcome::Pending | SaveOutcome::Cancelled | SaveOutcome::Failed => {
                        self.pending_close = None
                    }
                }
            } else if cancel || escaped(&response) {
                self.pending_close = None;
            }
        }

        if let Some(mut dialog) = self.save_dialog.take() {
            let action = dialog.show(ctx, &self.checker);
            match action {
                SaveDialogAction::Open => {
                    self.save_dialog = Some(dialog);
                }
                SaveDialogAction::Cancel => {
                    self.finish_close_save(ctx, SaveOutcome::Cancelled);
                }
                SaveDialogAction::Save => {
                    // A save that waits for a confirmation keeps the dialog, and
                    // the close that waits for it.
                    let outcome = self.confirm_or_alert_save(ctx, dialog);
                    self.finish_close_save(ctx, outcome);
                }
            }
        }

        if let Some(mut alert) = self.layer_alert.take() {
            match alert.show(ctx) {
                LayerAlertAction::Open => {
                    self.layer_alert = Some(alert);
                }
                LayerAlertAction::SaveAsPdn => {
                    let outcome = self.open_pdn_save_from_alert(ctx, alert);
                    self.finish_close_save(ctx, outcome);
                }
                LayerAlertAction::Continue => {
                    let outcome = self.confirm_save(ctx, alert.dialog);
                    self.finish_close_save(ctx, outcome);
                }
                LayerAlertAction::Cancel => {
                    self.finish_close_save(ctx, SaveOutcome::Cancelled);
                }
            }
        }

        if let Some(mut dialog) = self.layer_dialog.take() {
            match dialog.show(ctx) {
                LayerDialogAction::Open(live_changed) => {
                    if let Some(tab) = self.tabs.get_mut(dialog.tab) {
                        if live_changed {
                            let layer = dialog.layer;
                            let mut preview_meta = dialog.draft.clone();
                            if !is_valid_layer_name(&preview_meta.name) {
                                preview_meta.name = dialog.original.name.clone();
                            }
                            let _ = tab.editor.set_layer_meta(layer, preview_meta);
                        }
                        self.layer_dialog = Some(dialog);
                    }
                }
                LayerDialogAction::Confirm => {
                    let result = self.tabs.get_mut(dialog.tab).map(|tab| {
                        let layer = dialog.layer;
                        let result = tab.editor.set_layer_meta(layer, dialog.draft);
                        if result.is_ok() {
                            tab.editor.record_layer_meta(
                                layer,
                                dialog.original,
                                "layer-properties",
                            );
                        }
                        result
                    });
                    if let Some(result) = result {
                        self.report(result, "");
                    }
                }
                LayerDialogAction::Cancel => {
                    if let Some(tab) = self.tabs.get_mut(dialog.tab) {
                        let _ = tab.editor.set_layer_meta(dialog.layer, dialog.original);
                    }
                }
            }
        }

        if let Some((mut width, mut height)) = self.new_size {
            let limit = max_canvas_side(ctx);
            let response = modal(ctx, "new").show(ctx, |ui| {
                let chrome = Chrome::new(ui, "new", 320.0);
                let close = chrome.header(ui, tr("new-image"));
                ui.horizontal(|ui| {
                    dimension_inputs(ui, &mut width, &mut height, limit, true);
                });
                let clicked = chrome.footer(
                    ui,
                    |_| {},
                    &[Button::new(tr("cancel")), Button::primary(tr("create"))],
                );
                chrome.end(ui);
                (clicked == Some(1), close || clicked == Some(0))
            });
            if response.inner.0 {
                match new_document(width, height) {
                    Ok(document) => self.open_in_new_tab(document, String::new(), None),
                    Err(error) => self.report(Err(error), ""),
                }
                self.new_size = None;
            } else if response.inner.1 || escaped(&response) {
                self.new_size = None;
            } else {
                self.new_size = Some((width, height));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragged_modal_offset_reclamps_when_window_shrinks() {
        let ctx = egui::Context::default();
        let big = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 800.0));
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(big),
                ..Default::default()
            },
            |ctx| {
                drag(ctx, "test_dlg", egui::vec2(500.0, 300.0));
            },
        );
        let small = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(720.0, 480.0));
        let mut clamped_limit = egui::Vec2::ZERO;
        let mut dialog_rect = egui::Rect::NOTHING;
        for _ in 0..2 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(small),
                    ..Default::default()
                },
                |ctx| {
                    clamped_limit = dialog_offset_limit(ctx);
                    let resp = movable(ctx, "test_dlg").show(ctx, |ui| {
                        ui.label("body");
                    });
                    dialog_rect = resp.response.rect;
                },
            );
        }
        let stored = ctx
            .data(|d| d.get_temp::<egui::Vec2>(offset_id(egui::Id::new("test_dlg"))))
            .unwrap_or_default();
        assert_eq!(stored, clamped_limit);
        assert!(
            small.intersects(dialog_rect) && dialog_rect.center().x <= small.right(),
            "rendered dialog {dialog_rect:?} escaped shrunk window {small:?}"
        );
    }
}
