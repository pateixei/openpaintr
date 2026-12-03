//! Picking a color from the image.

use crate::Tool;
use crate::i18n::text as tr;
use crate::mouse_shortcuts::{MouseAction, Scope};
use crate::tools::{CanvasPointerEvent, ToolContext, ToolController, ToolOutcome};
use eframe::egui;

pub(super) struct Eyedropper;

impl ToolController for Eyedropper {
    fn tool(&self) -> Tool {
        Tool::Eyedropper
    }

    fn options_ui(&mut self, ui: &mut egui::Ui, cx: &mut ToolContext, _second_row: bool) {
        let app = &mut *cx.app;
        ui.add_space(6.0);
        ui.checkbox(
            &mut app.tool_settings.eyedropper_composite,
            tr("sample-composite"),
        );
        ui.checkbox(
            &mut app.tool_settings.eyedropper_stay,
            tr("stay-eyedropper"),
        );
    }

    fn deselects_outside(&self) -> bool {
        false
    }

    fn on_pointer(&mut self, event: &CanvasPointerEvent, cx: &mut ToolContext) -> ToolOutcome {
        let app = &mut *cx.app;
        let ui = event.ui;
        let response = event.response;
        let document_point = |position| event.document_point(position);
        if let Some(point) = response.interact_pointer_pos().and_then(document_point)
            && let Some((button, action)) =
                app.shortcuts
                    .mouse
                    .click_with_button(response, Scope::Eyedropper, false)
        {
            let sample_comp = app.tool_settings.eyedropper_composite
                || action == MouseAction::EyedropperComposite;
            let px = app.tab().editor.sample_pixel(point, sample_comp);
            if action == MouseAction::EyedropperSecondary
                || (action == MouseAction::EyedropperComposite
                    && button == egui::PointerButton::Secondary)
            {
                app.palette.set_secondary(px);
            } else {
                app.palette.set_primary(px);
            }
            if !app.tool_settings.eyedropper_stay {
                let back = app.last_paint_tool;
                app.activate_tool(back);
            }
            ui.ctx().request_repaint();
        }
        ToolOutcome::Unchanged
    }
}
