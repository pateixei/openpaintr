//! The Hand and Zoom tools.

use crate::Tool;
use crate::canvas::overlays::paint_dashed_line;
use crate::mouse_shortcuts::{MouseAction, MouseBindings, Scope, Trigger};
use crate::session::rectangle_outline;
use crate::tools::{CanvasPointerEvent, ToolContext, ToolController, ToolOutcome};
use crate::view::{ZOOM_IN_FACTOR, ZOOM_OUT_FACTOR};
use eframe::egui;
use eframe::egui::{Rect, Vec2};

pub(super) struct Hand;

impl ToolController for Hand {
    fn tool(&self) -> Tool {
        Tool::Pan
    }

    fn pans(&self) -> bool {
        true
    }
}

pub(super) struct Zoom;

impl ToolController for Zoom {
    fn tool(&self) -> Tool {
        Tool::Zoom
    }

    fn navigates(&self) -> bool {
        true
    }

    fn deselects_outside(&self) -> bool {
        false
    }

    fn cursor(
        &self,
        event: &CanvasPointerEvent,
        mouse: &MouseBindings,
    ) -> Option<egui::CursorIcon> {
        if !event.response.hovered() {
            return None;
        }
        let zoom_out = mouse.at(
            event.ui.ctx(),
            Scope::Zoom,
            Trigger::Button(egui::PointerButton::Primary),
            event.modifiers,
        ) == Some(MouseAction::ZoomOut);
        Some(if zoom_out {
            egui::CursorIcon::ZoomOut
        } else {
            egui::CursorIcon::ZoomIn
        })
    }

    fn on_pointer(&mut self, event: &CanvasPointerEvent, cx: &mut ToolContext) -> ToolOutcome {
        let app = &mut *cx.app;
        let ui = event.ui;
        let response = event.response;
        let zoom = event.zoom;
        let painter = event.painter;
        let pixels = event.layout.pixels;
        let usable = event.layout.usable;
        let padding = event.layout.padding;
        let modifiers = event.modifiers;
        if let Some((btn, press_pos, press_doc, start_zoom, is_scrubby)) = app.tab().zoom_drag {
            let (down, released, ptr) = ui.input(|i| {
                (
                    i.pointer.button_down(btn),
                    i.pointer.button_released(btn),
                    i.pointer.interact_pos(),
                )
            });
            let dragged = ptr.is_some_and(|p| p.distance(press_pos) >= 4.0);
            if let Some(pos) = ptr
                && dragged
            {
                if is_scrubby {
                    let factor = 2.0_f32.powf((pos.x - press_pos.x) / 80.0);
                    event
                        .layout
                        .center_on(app.tab_mut(), start_zoom * factor, press_doc);
                    ui.ctx().request_repaint();
                } else {
                    let marquee = Rect::from_two_pos(press_pos, pos);
                    paint_dashed_line(painter, &rectangle_outline(marquee));
                }
            }
            if !down || released {
                if dragged && !is_scrubby {
                    if let Some(pos) = ptr {
                        let p0 = press_doc.clamp(Vec2::ZERO, pixels);
                        let p1 = event.viewport.to_world(pos).clamp(Vec2::ZERO, pixels);
                        let box_w = (p1.x - p0.x).abs().max(2.0);
                        let box_h = (p1.y - p0.y).abs().max(2.0);
                        let next = ((usable.x - padding) / box_w).min((usable.y - padding) / box_h);
                        let center_doc = (p0 + p1) * 0.5;
                        event.layout.center_on(app.tab_mut(), next, center_doc);
                        ui.ctx().request_repaint();
                    }
                } else if !dragged {
                    let action = app.shortcuts.mouse.at(
                        ui.ctx(),
                        Scope::Zoom,
                        Trigger::Button(btn),
                        modifiers,
                    );
                    let factor = match action {
                        Some(MouseAction::ZoomOut) => Some(ZOOM_OUT_FACTOR),
                        Some(MouseAction::ZoomIn) => Some(ZOOM_IN_FACTOR),
                        _ => None,
                    };
                    if let Some(factor) = factor {
                        event
                            .layout
                            .center_on(app.tab_mut(), start_zoom * factor, press_doc);
                        ui.ctx().request_repaint();
                    }
                }
                app.tab_mut().zoom_drag = None;
            }
        } else if response.hovered() || response.is_pointer_button_down_on() {
            let started = ui
                .ctx()
                .input(|input| input.pointer.interact_pos())
                .and_then(|pos| {
                    let (btn, act) = app
                        .shortcuts
                        .mouse
                        .pressed_in_any(ui.ctx(), &[Scope::ZoomDrag, Scope::Zoom])?;
                    matches!(
                        act,
                        MouseAction::ZoomScrubby
                            | MouseAction::ZoomMarquee
                            | MouseAction::ZoomIn
                            | MouseAction::ZoomOut
                    )
                    .then_some((
                        btn,
                        pos,
                        event.viewport.to_world(pos),
                        act == MouseAction::ZoomScrubby,
                    ))
                });
            if let Some((btn, pos, press_doc, is_scrubby)) = started {
                app.tab_mut().zoom_drag = Some((btn, pos, press_doc, zoom, is_scrubby));
            }
        }
        ToolOutcome::Unchanged
    }
}
