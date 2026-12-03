//! The column of tool buttons.

use crate::i18n::text as tr;
use crate::mouse_shortcuts::{MouseAction, Scope};
use crate::selection::Shape;
use crate::session::ActiveSession;
use crate::shortcuts::Command;
use crate::{App, Tool, tool_icons};
use eframe::egui;
use eframe::egui::vec2;

impl App {
    pub(crate) fn tool_rail(&mut self, ui: &mut egui::Ui) {
        let mut clicked_tool: Option<Tool> = None;
        let mut run_cmd: Option<Command> = None;
        let mut picked_shape: Option<crate::vector_tools::ShapeKind> = None;
        let tools = [
            Tool::Select(Shape::Rectangle),
            Tool::Lasso,
            Tool::Select(Shape::Ellipse),
            Tool::Wand,
            Tool::Pan,
            Tool::Zoom,
            Tool::Bucket,
            Tool::Gradient,
            Tool::Brush,
            Tool::Eraser,
            Tool::Pencil,
            Tool::Eyedropper,
            Tool::CloneStamp,
            Tool::Recolor,
            Tool::Text,
            Tool::LineCurve,
            Tool::DrawShape,
        ];
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            if tool_icons::move_button(
                ui,
                self.settings.theme,
                self.tab()
                    .session
                    .as_ref()
                    .is_some_and(ActiveSession::is_transform),
            )
            .clicked()
            {
                run_cmd = Some(Command::MovePixels);
            }
            ui.separator();
            let grid_max_height = (ui.available_height() - 34.0).max(36.0);
            egui::ScrollArea::vertical()
                .id_salt("tool_rail_scroll")
                .max_height(grid_max_height)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    egui::Grid::new("tool_grid")
                        .num_columns(2)
                        .spacing(vec2(4.0, 4.0))
                        .show(ui, |ui| {
                            for (idx, tool) in tools.into_iter().enumerate() {
                                let resp = if tool == Tool::DrawShape {
                                    tool_icons::shape_tool_button(
                                        ui,
                                        self.settings.theme,
                                        self.tool_settings.shape.kind,
                                        self.tool == Tool::DrawShape,
                                    )
                                } else {
                                    tool_icons::button(
                                        ui,
                                        self.settings.theme,
                                        tool,
                                        self.tool == tool,
                                    )
                                };
                                let double_action = match tool {
                                    Tool::Pan => {
                                        self.shortcuts.mouse.click(&resp, Scope::ToolbarHand, true)
                                    }
                                    Tool::Zoom => {
                                        self.shortcuts.mouse.click(&resp, Scope::ToolbarZoom, true)
                                    }
                                    _ => None,
                                };
                                match double_action {
                                    Some(MouseAction::ZoomFit) => run_cmd = Some(Command::Fit),
                                    Some(MouseAction::ZoomActual) => {
                                        run_cmd = Some(Command::ActualSize)
                                    }
                                    _ if resp.clicked() => clicked_tool = Some(tool),
                                    _ => {}
                                }
                                if tool == Tool::DrawShape {
                                    let popup_id = resp.id.with("shape_rail_flyout");
                                    if resp.secondary_clicked()
                                        || (self.tool == Tool::DrawShape && resp.clicked())
                                    {
                                        egui::Popup::toggle_id(ui.ctx(), popup_id);
                                    }
                                    if egui::Popup::is_id_open(ui.ctx(), popup_id) {
                                        let mut current_kind = self.tool_settings.shape.kind;
                                        egui::Popup::new(
                                            popup_id,
                                            ui.ctx().clone(),
                                            egui::PopupAnchor::from(&resp),
                                            resp.layer_id,
                                        )
                                        .open_memory(None)
                                        .align(egui::RectAlign::RIGHT_START)
                                        .close_behavior(
                                            egui::PopupCloseBehavior::CloseOnClickOutside,
                                        )
                                        .show(|ui| {
                                            if crate::tool_options::shape_grid_ui(
                                                ui,
                                                &mut current_kind,
                                            ) {
                                                picked_shape = Some(current_kind);
                                            }
                                        });
                                    }
                                }
                                if idx % 2 == 1 {
                                    ui.end_row();
                                }
                            }
                        });
                });
            ui.add_space(4.0);
            ui.separator();
            if tool_icons::icon_button(
                ui,
                self.settings.theme,
                tool_icons::ActionIcon::ChevronLeft,
                true,
                false,
                vec2(22.0, 22.0),
                tr("collapse-tools-panel"),
            )
            .clicked()
            {
                self.tool_rail_open = false;
                ui.ctx().request_repaint();
            }
        });
        if let Some(cmd) = run_cmd {
            self.execute_command(ui.ctx(), cmd);
        } else if let Some(tool) = clicked_tool {
            self.activate_tool(tool);
        }
        if let Some(kind) = picked_shape {
            self.tool_settings.shape.kind = kind;
            if self.tool != Tool::DrawShape {
                self.activate_tool(Tool::DrawShape);
            }
            let mut commit_first = false;
            self.update_session(|session| {
                if let ActiveSession::Shape(shape) = session
                    && !shape.set_kind(kind)
                {
                    commit_first = true;
                }
            });
            if commit_first {
                self.commit_active_session();
            }
            ui.ctx().request_repaint();
        }
    }
}
