//! Gestures that work with any tool: removing the selection by clicking
//! outside it, panning, and the temporary zoom.

use crate::App;
use crate::canvas::surface::Surface;
use crate::canvas::viewport::Layout;
use crate::mouse_shortcuts::{MouseAction, Scope, Trigger};
use crate::shortcuts::Command;
use crate::view::{MAX_ZOOM, MIN_ZOOM, ZOOM_IN_FACTOR, ZOOM_OUT_FACTOR, ruler_rects};
use crate::workspace::PanGesture;
use eframe::egui;

impl App {
    /// A simple click outside the selection removes it, if `deselects`. Returns
    /// whether it did.
    pub(super) fn deselect_outside_click(
        &mut self,
        ui: &mut egui::Ui,
        surface: &Surface,
        deselects: bool,
    ) -> bool {
        let Surface {
            rect,
            zoom,
            viewport,
            rulers,
            ref response,
            ref background,
            ref painter,
            size: (width, height),
            ..
        } = *surface;
        // Give a simple click outside the selection priority over drawing
        // or creating a one-pixel selection. A drag keeps its tool behavior.
        let modifiers = ui.input(|input| input.modifiers);
        // A click on a ruler is not a click beside the selection.
        let on_ruler = rulers
            && background.interact_pointer_pos().is_some_and(|pos| {
                let (horizontal, vertical) = ruler_rects(rect, ui.clip_rect());
                horizontal.contains(pos) || vertical.contains(pos)
            });
        if deselects
            && !modifiers.any()
            && (response.clicked() || background.clicked() && !on_ruler)
            && let Some(selection) = self.tab().editor.selection.as_ref()
            && let Some(pos) = response
                .interact_pointer_pos()
                .or_else(|| background.interact_pointer_pos())
        {
            let outside = !rect.contains(pos)
                || viewport
                    .to_pixel(pos, (width, height))
                    .is_none_or(|pt| selection.coverage_u8(pt) == 0);
            if outside {
                self.clear_canvas_selection();
                self.paint_canvas_guides(ui, painter, rect, zoom, (width, height));
                ui.ctx().request_repaint();
                return true;
            }
        }

        false
    }

    /// Panning by Space or middle drag, or with the Hand tool (`hand`). Returns
    /// whether the pointer is panning.
    pub(super) fn pan_canvas(&mut self, ui: &mut egui::Ui, surface: &Surface, hand: bool) -> bool {
        let Surface {
            rect,
            zoom,
            ref response,
            ref background,
            ref painter,
            size: (width, height),
            ..
        } = *surface;
        let on_canvas_area = response.hovered()
            || response.is_pointer_button_down_on()
            || background.hovered()
            || background.is_pointer_button_down_on();
        // Resolve active canvas pan (Space+drag, Middle-drag, or Hand tool)
        let pan_trigger = if self.tab().selection_gesture.is_some() {
            None
        } else if let Some(gesture) = &self.tab().pan_gesture {
            Some(gesture.button)
        } else if on_canvas_area {
            let allow_hand = hand;
            self.shortcuts
                .mouse
                .active_match(ui.ctx(), true, |mouse, input, btn| {
                    let is_canvas_pan =
                        mouse.resolve(Scope::Canvas, Trigger::Button(btn), input.modifiers, |k| {
                            input.key_down(k)
                        }) == Some(MouseAction::Pan);
                    let is_hand_pan = allow_hand
                        && mouse.resolve(Scope::Hand, Trigger::Button(btn), input.modifiers, |k| {
                            input.key_down(k)
                        }) == Some(MouseAction::Hand);
                    (is_canvas_pan || is_hand_pan).then_some(btn)
                })
        } else {
            None
        };
        let temp_pan_held = self.tab().selection_gesture.is_none()
            && self.shortcuts.held(ui.ctx(), Command::TemporaryPan);

        if pan_trigger.is_some() || hand || temp_pan_held {
            let tab = self.tab_mut();
            tab.editor.finish_stroke();
            tab.zoom_drag = None;
            tab.stroke_gesture = None;
            tab.selection_gesture = None;
            tab.selection_path.clear();
            if tab.pan_gesture.is_none()
                && let Some(button) = pan_trigger
            {
                tab.pan_gesture = Some(PanGesture {
                    button,
                    last_position: ui.input(|input| input.pointer.latest_pos()),
                });
            }
            self.paint_canvas_guides(ui, painter, rect, zoom, (width, height));
            if response.hovered() || background.hovered() || pan_trigger.is_some() {
                ui.ctx().set_cursor_icon(if pan_trigger.is_some() {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                });
            }
            return true;
        }

        false
    }

    /// A click of the temporary zoom. Returns whether it zoomed.
    pub(super) fn temporary_zoom(
        &mut self,
        ui: &mut egui::Ui,
        surface: &Surface,
        layout: &Layout,
    ) -> bool {
        let Surface {
            rect,
            zoom,
            viewport,
            ref response,
            ref painter,
            size: (width, height),
            ..
        } = *surface;
        // Temporary Zoom click (Ctrl+Space+Left / Alt+Space+Left) or Zoom tool (click / marquee / scrubby)
        let temp_zoom_click = (response.hovered() || response.is_pointer_button_down_on())
            .then(|| {
                self.shortcuts
                    .mouse
                    .pressed_in(ui.ctx(), Scope::Canvas)
                    .and_then(|(_, act)| match act {
                        MouseAction::TempZoomIn => Some(ZOOM_IN_FACTOR),
                        MouseAction::TempZoomOut => Some(ZOOM_OUT_FACTOR),
                        _ => None,
                    })
            })
            .flatten();
        if let Some(factor) = temp_zoom_click {
            if let Some(pos) = response.interact_pointer_pos() {
                layout.center_on(self.tab_mut(), zoom * factor, viewport.to_world(pos));
            } else {
                self.tab_mut().zoom = Some((zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM));
            }
            ui.ctx().request_repaint();
            self.paint_canvas_guides(ui, painter, rect, zoom, (width, height));
            return true;
        }
        false
    }
}
