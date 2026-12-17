//! The tools that open a drawing session: Gradient, Line/Curve, Shapes, and
//! Text.

use crate::gradient_tool::GradientSession;
use crate::mouse_shortcuts::{MouseAction, Scope};
use crate::session::ActiveSession;
use crate::text_tool::TextSession;
use crate::tools::{CanvasPointerEvent, ToolContext, ToolController, ToolOutcome};
use crate::vector_tools::{LineCurveSession, ShapeSession};
use crate::{App, Tool};
use eframe::egui;

pub(super) struct DrawingTool(pub(super) Tool);

impl ToolController for DrawingTool {
    fn tool(&self) -> Tool {
        self.0
    }

    fn options_ui(&mut self, ui: &mut egui::Ui, cx: &mut ToolContext, _second_row: bool) {
        let app = &mut *cx.app;
        match self.0 {
            Tool::Gradient => {
                let mut params = app.tool_settings.gradient_params();
                if App::gradient_controls(ui, &mut params) {
                    app.tool_settings.set_gradient_params(params);
                }
            }
            Tool::LineCurve => {
                let mut params = app.tool_settings.line_curve_params();
                if App::line_curve_controls(ui, &mut params) {
                    app.tool_settings.set_line_curve_params(params);
                }
            }
            Tool::DrawShape => {
                let mut params = app.tool_settings.shape_params();
                if App::shape_controls(ui, &mut params) {
                    app.tool_settings.set_shape_params(params);
                }
            }
            _ => {
                let mut params = app.tool_settings.text_params();
                if App::text_controls(ui, &app.font_catalog, &mut app.font_picker, &mut params) {
                    app.set_text_params(params);
                }
            }
        }
    }

    fn on_pointer(&mut self, event: &CanvasPointerEvent, cx: &mut ToolContext) -> ToolOutcome {
        let app = &mut *cx.app;
        let ui = event.ui;
        let viewport = event.viewport;
        let origin = event.origin;
        let pointer = event.pointer;
        let document_point = |position| event.document_point(position);
        let can_begin = event.can_begin();
        if can_begin
            && let Some(pos) = origin.or(pointer)
            && document_point(pos).is_some()
        {
            let scope = match self.0 {
                Tool::Gradient => Scope::Gradient,
                Tool::LineCurve => Scope::LineCurve,
                Tool::DrawShape => Scope::ShapeTool,
                Tool::Text => Scope::Text,
                _ => unreachable!(),
            };
            let pressed = app.shortcuts.mouse.pressed_in(ui.ctx(), scope);
            if let Some((btn, action)) = pressed {
                app.finish_opacity();
                let world_pt = viewport.to_world(pos);
                let created = match (self.0, action) {
                    (
                        Tool::Gradient,
                        MouseAction::GradientPrimary | MouseAction::GradientSecondary,
                    ) => Some((
                        ActiveSession::Gradient(GradientSession::new(
                            world_pt,
                            world_pt,
                            app.palette.primary(),
                            app.palette.secondary(),
                            action == MouseAction::GradientSecondary,
                            app.tool_settings.gradient_params(),
                        )),
                        true,
                    )),
                    (Tool::LineCurve, MouseAction::LinePrimary | MouseAction::LineSecondary) => {
                        let color = app.palette.color(action == MouseAction::LineSecondary);
                        Some((
                            ActiveSession::LineCurve(LineCurveSession::new(
                                world_pt,
                                world_pt,
                                color,
                                app.tool_settings.line_curve_params(),
                            )),
                            true,
                        ))
                    }
                    (Tool::DrawShape, MouseAction::ShapePrimary | MouseAction::ShapeSecondary) => {
                        let (outline, fill) =
                            app.palette.pair(action == MouseAction::ShapeSecondary);
                        Some((
                            ActiveSession::Shape(ShapeSession::new(
                                world_pt,
                                world_pt,
                                outline,
                                fill,
                                app.tool_settings.shape_params(),
                            )),
                            true,
                        ))
                    }
                    (Tool::Text, MouseAction::TextPlace) => Some((
                        ActiveSession::Text(TextSession::new(
                            world_pt,
                            app.palette.primary(),
                            app.tool_settings.text_params(),
                        )),
                        false,
                    )),
                    _ => None,
                };
                if let Some((session, drag)) = created {
                    let tab = app.tab_mut();
                    tab.session = Some(session);
                    tab.session_creation = drag.then_some((btn, world_pt));
                    tab.editor.mark_full_refresh();
                }
                ui.ctx().request_repaint();
            }
        }
        ToolOutcome::Unchanged
    }
}
