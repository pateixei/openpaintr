//! The selection tools: rectangle, ellipse, lasso, and Magic Wand.

use crate::canvas::overlays::paint_dashed_line;
use crate::i18n::text as tr;
use crate::mouse_shortcuts::{MouseAction, Scope, Trigger};
use crate::selection::{Combine, Point, Selection};
use crate::tool_options::labeled_slider;
use crate::tools::{CanvasPointerEvent, ToolContext, ToolController, ToolOutcome};
use crate::workspace::SelectionGesture;
use crate::{App, Tool};
use eframe::egui;
use eframe::egui::vec2;

/// The rectangle, ellipse, and lasso selections.
pub(super) struct SelectionTool(pub(super) Tool);

impl ToolController for SelectionTool {
    fn tool(&self) -> Tool {
        self.0
    }

    fn options_ui(&mut self, ui: &mut egui::Ui, cx: &mut ToolContext, second_row: bool) {
        selection_options(ui, cx.app, self.tool(), second_row);
    }

    fn on_pointer(&mut self, event: &CanvasPointerEvent, cx: &mut ToolContext) -> ToolOutcome {
        let app = &mut *cx.app;
        let ui = event.ui;
        let viewport = event.viewport;
        let painter = event.painter;
        let modifiers = event.modifiers;
        let origin = event.origin;
        let pointer = event.pointer;
        let can_begin = event.can_begin();
        let start = event.start();
        let (width, height) = event.size;
        let mut preview = app.tab().editor.selection.clone();
        if can_begin
            && app.tab().selection_gesture.is_none()
            && let Some(start_pt) = start
        {
            let pressed = app.shortcuts.mouse.pressed_in(ui.ctx(), Scope::Selection);
            if let Some((button, action)) = pressed {
                let combine = match action {
                    MouseAction::SelectAdd => Combine::Add,
                    MouseAction::SelectSubtract => Combine::Subtract,
                    MouseAction::SelectXor => Combine::Xor,
                    MouseAction::SelectIntersect => Combine::Intersect,
                    _ => app.tool_settings.selection_combine,
                };
                let world = origin
                    .or(pointer)
                    .map_or(vec2(start_pt.0 as f32, start_pt.1 as f32), |p| {
                        viewport.to_world(p)
                    });
                app.finish_opacity();
                let tab = app.tab_mut();
                tab.editor.finish_stroke();
                tab.selection_gesture = Some(SelectionGesture {
                    anchor: start_pt,
                    anchor_f: vec2(start_pt.0 as f32, start_pt.1 as f32),
                    last_world: world,
                    button,
                    combine,
                });
                tab.selection_path.clear();
                tab.selection_path.push(start_pt);
            }
        }

        if let Some((btn, mode)) = app
            .tab()
            .selection_gesture
            .as_ref()
            .map(|g| (g.button, g.combine))
        {
            let (down, released) = ui.input(|input| {
                (
                    input.pointer.button_down(btn),
                    input.pointer.button_released(btn),
                )
            });
            if let Some(position) = pointer {
                let pixel = viewport.to_world(position);
                let relocating = matches!(self.0, Tool::Select(_))
                    && ui.ctx().input(|i| {
                        app.shortcuts.mouse.is_gesture_down_during_drag(
                            MouseAction::SelectionRelocate,
                            btn,
                            i,
                        )
                    });
                if let Some(g) = app.tab_mut().selection_gesture.as_mut() {
                    if relocating {
                        let delta = pixel - g.last_world;
                        g.anchor_f.x = (g.anchor_f.x + delta.x).clamp(0.0, (width - 1) as f32);
                        g.anchor_f.y = (g.anchor_f.y + delta.y).clamp(0.0, (height - 1) as f32);
                        g.anchor = (g.anchor_f.x.round() as u32, g.anchor_f.y.round() as u32);
                    }
                    g.last_world = pixel;
                }
                let anchor = app.tab().selection_gesture.as_ref().unwrap().anchor;
                let mut end = (
                    (pixel.x.max(0.0) as u32).min(width - 1),
                    (pixel.y.max(0.0) as u32).min(height - 1),
                );
                let constrain = app.shortcuts.mouse.at(
                    ui.ctx(),
                    Scope::Selection,
                    Trigger::Button(btn),
                    modifiers,
                ) == Some(MouseAction::SelectSquare);
                if constrain && matches!(self.0, Tool::Select(_)) {
                    end = constrain_square_point(anchor, end, (width, height));
                }
                match self.0 {
                    Tool::Select(shape) => {
                        let candidate =
                            Selection::new_with_aa(shape, anchor, end, app.settings.antialiasing);
                        if released {
                            app.commit_selection_with(Ok(candidate), mode, self.0.label_key());
                            preview = app.tab().editor.selection.clone();
                        } else {
                            preview = app.selection_candidate(candidate, mode).ok();
                        }
                    }
                    Tool::Lasso => {
                        if app.tab().selection_path.last() != Some(&end) {
                            app.tab_mut().selection_path.push(end);
                        }
                        if released
                            || (app.tool_settings.selection_feather > 0
                                && app.tab().selection_path.len() >= 3)
                        {
                            let selection = Selection::lasso_with_aa(
                                (width, height),
                                &app.tab().selection_path,
                                app.settings.antialiasing,
                            );
                            if released {
                                app.commit_selection_with(selection, mode, self.0.label_key());
                                preview = app.tab().editor.selection.clone();
                            } else {
                                preview = selection
                                    .and_then(|candidate| app.selection_candidate(candidate, mode))
                                    .ok();
                            }
                        } else if app.tab().selection_path.len() >= 2 {
                            let points = app
                                .tab()
                                .selection_path
                                .iter()
                                .map(|&(x, y)| {
                                    viewport.to_screen(vec2(x as f32 + 0.5, y as f32 + 0.5))
                                })
                                .collect::<Vec<_>>();
                            paint_dashed_line(painter, &points);
                        }
                    }
                    _ => unreachable!(),
                }
            }
            if released {
                ui.ctx().request_repaint();
            }
            if !down || released {
                let tab = app.tab_mut();
                tab.selection_gesture = None;
                tab.selection_path.clear();
            }
        }
        ToolOutcome::Preview(preview)
    }
}

pub(super) struct MagicWand;

impl ToolController for MagicWand {
    fn tool(&self) -> Tool {
        Tool::Wand
    }

    fn options_ui(&mut self, ui: &mut egui::Ui, cx: &mut ToolContext, second_row: bool) {
        selection_options(ui, cx.app, self.tool(), second_row);
    }

    fn wraps_options(&self) -> bool {
        true
    }

    fn wrapped_options_ui(&mut self, ui: &mut egui::Ui, cx: &mut ToolContext) {
        cx.app.wand_options(ui);
    }

    fn on_pointer(&mut self, event: &CanvasPointerEvent, cx: &mut ToolContext) -> ToolOutcome {
        let app = &mut *cx.app;
        let ui = event.ui;
        let response = event.response;
        let document_point = |position| event.document_point(position);
        let mut preview = app.tab().editor.selection.clone();
        if let Some(start) = response.interact_pointer_pos().and_then(document_point)
            && let Some(action) = app.shortcuts.mouse.click(response, Scope::Wand, false)
        {
            let (mode, contiguous) = match action {
                MouseAction::Wand => (
                    app.tool_settings.selection_combine,
                    app.tool_settings.wand_contiguous,
                ),
                MouseAction::WandAdd => (Combine::Add, app.tool_settings.wand_contiguous),
                MouseAction::WandSubtract => (Combine::Subtract, app.tool_settings.wand_contiguous),
                MouseAction::WandXor => (Combine::Xor, app.tool_settings.wand_contiguous),
                MouseAction::WandIntersect => {
                    (Combine::Intersect, app.tool_settings.wand_contiguous)
                }
                MouseAction::WandGlobal => (app.tool_settings.selection_combine, false),
                MouseAction::WandGlobalAdd => (Combine::Add, false),
                MouseAction::WandGlobalSubtract => (Combine::Subtract, false),
                MouseAction::WandGlobalXor => (Combine::Xor, false),
                MouseAction::WandGlobalIntersect => (Combine::Intersect, false),
                _ => (
                    app.tool_settings.selection_combine,
                    app.tool_settings.wand_contiguous,
                ),
            };
            app.finish_opacity();
            app.commit_selection_with(app.wand(start, contiguous), mode, Tool::Wand.label_key());
            preview = app.tab().editor.selection.clone();
            ui.ctx().request_repaint();
        }
        ToolOutcome::Preview(preview)
    }
}

/// The options of the selection tools, including the Magic Wand.
fn selection_options(ui: &mut egui::Ui, app: &mut App, tool: Tool, second_row: bool) {
    let theme = app.active_appearance().theme;
    ui.add_space(6.0);
    ui.label(theme.muted_label(tr("mode-field")));
    app.combine_selector(ui);
    labeled_slider(
        ui,
        theme,
        "feather-field",
        &mut app.tool_settings.selection_feather,
        0..=100,
        "%",
    )
    .on_hover_text(tr("feather-help"));
    if tool == Tool::Wand && !second_row {
        ui.add_space(4.0);
        app.wand_options(ui);
    }
}

pub(crate) fn constrain_square_point(anchor: Point, end: Point, size: Point) -> Point {
    let dx = end.0 as i64 - anchor.0 as i64;
    let dy = end.1 as i64 - anchor.1 as i64;
    let side = dx.abs().max(dy.abs());
    let sx = if dx >= 0 { 1 } else { -1 };
    let sy = if dy >= 0 { 1 } else { -1 };
    (
        (anchor.0 as i64 + sx * side).clamp(0, i64::from(size.0) - 1) as u32,
        (anchor.1 as i64 + sy * side).clamp(0, i64::from(size.1) - 1) as u32,
    )
}
