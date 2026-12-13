//! The column of tool buttons.

use crate::mouse_shortcuts::{MouseAction, Scope};
use crate::selection::Shape;
use crate::session::ActiveSession;
use crate::shortcuts::Command;
use crate::{App, Tool, tool_icons};
use eframe::egui;
use eframe::egui::vec2;

impl App {
    pub(crate) fn tool_rail(&mut self, ui: &mut egui::Ui) {
        if self.file_io.is_some() {
            ui.disable();
        }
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
        egui::ScrollArea::vertical()
            .id_salt("tool_rail_scroll")
            .auto_shrink([true, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    if tool_icons::move_button(
                        ui,
                        self.active_appearance().theme,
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
                    egui::Grid::new("tool_grid")
                        .num_columns(2)
                        .spacing(vec2(4.0, 4.0))
                        .show(ui, |ui| {
                            for (idx, tool) in tools.into_iter().enumerate() {
                                let resp = if tool == Tool::DrawShape {
                                    tool_icons::shape_tool_button(
                                        ui,
                                        self.active_appearance().theme,
                                        self.tool_settings.shape.kind,
                                        self.tool == Tool::DrawShape,
                                    )
                                } else {
                                    tool_icons::button(
                                        ui,
                                        self.active_appearance().theme,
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
                                    if resp.secondary_clicked() {
                                        if self.tool != Tool::DrawShape {
                                            clicked_tool = Some(Tool::DrawShape);
                                        }
                                        egui::Popup::toggle_id(ui.ctx(), popup_id);
                                    } else if self.tool == Tool::DrawShape && resp.clicked() {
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
            self.update_session(|session| {
                if let ActiveSession::Shape(shape) = session {
                    shape.params.kind = kind;
                }
            });
            ui.ctx().request_repaint();
        }
    }

    /// The tool rail collapsed: only the button that expands it again.
    pub(crate) fn collapsed_tool_rail(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            if tool_icons::rail_collapse_button(
                ui,
                self.active_appearance().theme,
                vec2(28.0, 28.0),
                true,
                crate::i18n::text("expand-tools-panel"),
            )
            .clicked()
            {
                self.execute_command(ui.ctx(), Command::ToggleTools);
            }
        });
    }

    pub(crate) fn toggle_tool_rail(&mut self) {
        self.tool_rail_open = !self.tool_rail_open;
    }
}
