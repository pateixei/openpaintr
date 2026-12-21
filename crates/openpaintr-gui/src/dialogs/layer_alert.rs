//! The alert that a save in a format that cannot keep layers shows: it offers
//! the Paint.NET file that keeps them, the flat save all the same, or nothing.

use super::save_dialog::SaveOptionsDialog;
use super::{escaped, modal};
use crate::dialog_chrome::{Button, Chrome};
use crate::i18n::text as tr;
use eframe::egui;

/// What the layer alert answered.
pub enum LayerAlertAction {
    /// Still open: nothing was decided.
    Open,
    /// Save the document as a Paint.NET file instead.
    SaveAsPdn,
    /// Save in the chosen format without keeping the layers.
    Continue,
    Cancel,
}

/// The alert over the save options `dialog` opened.
pub struct LayerAlertDialog {
    pub dialog: SaveOptionsDialog,
}

impl LayerAlertDialog {
    pub fn new(dialog: SaveOptionsDialog) -> Self {
        Self { dialog }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> LayerAlertAction {
        let response = modal(ctx, "layer_alert").show(ctx, |ui| {
            let width = (ctx.content_rect().width() - 40.0).clamp(320.0, 460.0);
            ui.set_width(width);
            let chrome = Chrome::new(ui, "layer_alert", width);
            let close = chrome.header(ui, tr("layer-alert-title"));
            ui.label(tr("layer-alert-body"));
            let clicked = chrome.footer(
                ui,
                |_| {},
                &[
                    Button::primary(tr("save-as-pdn-file")),
                    Button::new(tr("continue")),
                    Button::new(tr("cancel")),
                ],
            );
            chrome.end(ui);
            (close, clicked)
        });
        let (close, clicked) = response.inner;
        match clicked {
            Some(0) => LayerAlertAction::SaveAsPdn,
            Some(1) => LayerAlertAction::Continue,
            _ if close || clicked == Some(2) || escaped(&response) => LayerAlertAction::Cancel,
            _ => LayerAlertAction::Open,
        }
    }
}
