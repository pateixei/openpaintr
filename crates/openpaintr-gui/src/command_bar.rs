//! The bar of commands and tool options below the menus.

use super::i18n::text as tr;
use super::session::ActiveSession;
use super::shortcuts::Command;
use super::transform::TransformTarget;
use super::widgets::{dimension_inputs, max_canvas_side};
use super::workspace::Action;
use super::{App, geometry_dialogs, i18n, tool_icons, tools};
use eframe::egui;
use eframe::egui::{RichText, vec2};

impl App {
    pub(super) fn command_icon_button(
        &self,
        ui: &mut egui::Ui,
        icon: tool_icons::ActionIcon,
        enabled: bool,
        label_key: &str,
        command: Command,
    ) -> bool {
        tool_icons::icon_button(
            ui,
            self.active_appearance().theme,
            icon,
            enabled,
            false,
            vec2(26.0, 26.0),
            &self.shortcuts.tooltip(label_key, command),
        )
        .clicked()
    }

    pub(super) fn command_bar(&mut self, ui: &mut egui::Ui) {
        use tool_icons::ActionIcon;
        let compact = ui.available_width() < 850.0;
        let wrap_wand = tools::controller(self.tool).wraps_options()
            && !self.has_active_session()
            && ui.available_width() < 1120.0;
        egui::ScrollArea::horizontal()
            .id_salt("command_bar_scroll")
            .auto_shrink([false, true])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if self.command_icon_button(ui, ActionIcon::NewDoc, true, "new", Command::New) {
                        self.perform(ui.ctx(), Action::New);
                    }
                    if self.command_icon_button(
                        ui,
                        ActionIcon::OpenFolder,
                        true,
                        "open",
                        Command::Open,
                    ) {
                        self.perform(ui.ctx(), Action::Open);
                    }
                    if self.command_icon_button(
                        ui,
                        ActionIcon::SaveDisk,
                        true,
                        "save",
                        Command::Save,
                    ) {
                        self.save_project(ui.ctx(), false);
                    }
                    if self.command_icon_button(
                        ui,
                        ActionIcon::ExportPng,
                        true,
                        "export-options",
                        Command::Export,
                    ) {
                        self.export(ui.ctx());
                    }

                    ui.separator();
                    if self.command_icon_button(
                        ui,
                        ActionIcon::Undo,
                        self.tab().editor.has_edits(),
                        "undo",
                        Command::Undo,
                    ) {
                        self.step_history(false);
                    }
                    if self.command_icon_button(
                        ui,
                        ActionIcon::Redo,
                        self.tab().editor.can_redo(),
                        "redo",
                        Command::Redo,
                    ) {
                        self.step_history(true);
                    }

                    ui.separator();
                    let theme = self.active_appearance().theme;
                    match self.tab().session.as_ref() {
                        Some(ActiveSession::Transform(t)) => {
                            let (target, mut method, shift, scale, degrees) = (
                                t.target,
                                t.method,
                                t.affine.shift,
                                t.affine.scale,
                                t.affine.degrees,
                            );
                            ui.label(theme.muted_label(tr("transform-field")));
                            ui.label(theme.section_label(tr(target.short_label_key())));
                            if target != TransformTarget::Mask {
                                let prev = method;
                                geometry_dialogs::resampling_selector(ui, &mut method);
                                if method != prev {
                                    let tab = self.tab_mut();
                                    if let Some(transform) = tab
                                        .session
                                        .as_mut()
                                        .and_then(ActiveSession::as_transform_mut)
                                    {
                                        transform.method = method;
                                    }
                                    tab.editor.mark_full_refresh();
                                }
                            }
                            ui.label(theme.muted_label(format!(
                                "Δ({:.0}, {:.0}) px · {:.0}%×{:.0}% · {:.1}°",
                                shift.0,
                                shift.1,
                                scale.0 * 100.0,
                                scale.1 * 100.0,
                                degrees
                            )));
                            self.session_commit_buttons(ui);
                        }
                        Some(ActiveSession::Gradient(g)) => {
                            let mut params = g.params;
                            ui.label(theme.section_label(tr("gradient-field")));
                            if Self::gradient_controls(ui, &mut params) {
                                self.tool_settings.set_gradient_params(params);
                                self.update_session(|session| {
                                    if let ActiveSession::Gradient(g) = session {
                                        g.params = params;
                                    }
                                });
                            }
                            self.session_commit_buttons(ui);
                        }
                        Some(ActiveSession::LineCurve(lc)) => {
                            let mut params = lc.params;
                            ui.label(theme.section_label(tr("line-curve-field")));
                            if Self::line_curve_controls(ui, &mut params) {
                                self.tool_settings.set_line_curve_params(params);
                                self.update_session(|session| {
                                    if let ActiveSession::LineCurve(lc) = session {
                                        lc.params = params;
                                    }
                                });
                            }
                            self.session_commit_buttons(ui);
                        }
                        Some(ActiveSession::Shape(s)) => {
                            let mut params = s.params;
                            ui.label(theme.section_label(tr("shape-field")));
                            if Self::shape_controls(ui, &mut params) {
                                self.tool_settings.set_shape_params(params);
                                self.update_session(|session| {
                                    if let ActiveSession::Shape(s) = session {
                                        s.params = params;
                                    }
                                });
                            }
                            self.session_commit_buttons(ui);
                        }
                        Some(ActiveSession::Text(t)) => {
                            let mut text = t.text.clone();
                            let mut params = t.params.clone();
                            ui.label(theme.section_label(tr("text-field")));
                            let text_resp = ui.add(
                                egui::TextEdit::singleline(&mut text)
                                    .desired_width(120.0)
                                    .hint_text(tr("placeholder-text")),
                            );
                            let changed = text_resp.changed()
                                | Self::text_controls(
                                    ui,
                                    &self.font_catalog,
                                    &mut self.font_picker,
                                    &mut params,
                                );
                            if changed {
                                self.set_text_params(params.clone());
                                self.update_session(|session| {
                                    if let Some(t) = session.as_text_mut() {
                                        t.text = text;
                                        t.params = params;
                                    }
                                });
                            }
                            self.session_commit_buttons(ui);
                        }
                        Some(ActiveSession::CanvasResize(cr)) => {
                            let (original, mut preview_size) = (cr.original, cr.preview_size);
                            let limit = max_canvas_side(ui.ctx());
                            ui.label(theme.section_label(tr("canvas-size-field")));
                            let (wc, hc) = dimension_inputs(
                                ui,
                                &mut preview_size.0,
                                &mut preview_size.1,
                                limit,
                                false,
                            );
                            if (wc || hc)
                                && let Some(cr) = self
                                    .tab_mut()
                                    .session
                                    .as_mut()
                                    .and_then(ActiveSession::as_canvas_resize_mut)
                            {
                                cr.preview_size = preview_size;
                            }
                            ui.label(
                                RichText::new(i18n::format(
                                    "canvas-resize-hint",
                                    &[&original.0, &original.1],
                                ))
                                .size(11.5)
                                .color(theme.text_muted()),
                            );
                            self.session_commit_buttons(ui);
                        }
                        // Its parameters are in its dialog.
                        Some(ActiveSession::Operation(_)) | None => {
                            self.tool_options(ui, compact, wrap_wand)
                        }
                    }
                });
            });
        if wrap_wand {
            ui.horizontal(|ui| self.wrapped_tool_options(ui));
        }
    }
}
