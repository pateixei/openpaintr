//! The canvas: it places the image, handles what every tool shares, and hands
//! the rest of the pointer to the active tool's controller.

mod navigation;
pub(super) mod overlays;
pub(super) mod refresh;
mod resize;
mod sessions;
mod surface;
pub(super) mod viewport;

use super::canvas::overlays::paint_selection_overlay;
use super::canvas::refresh::{canvas_uv_rect, sanitize_scale_factor};
use super::canvas::viewport::Placement;
use super::mouse_shortcuts::MouseAction;
use super::tools::{CanvasPointerEvent, ToolContext, ToolOutcome};
use super::view::{RULER_GAP, RULER_HEIGHT, RULER_WIDTH, ruler_rects};
use super::{App, MAX_BRUSH_DIAMETER, MAX_OUTLINE_THICKNESS, Tool, tools};
use eframe::egui;
use eframe::egui::{Color32, Rect, Vec2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SizeAdjust {
    NoTarget,
    AtLimit,
    Adjusted,
}

impl App {
    pub(crate) fn stroke_size_target(&mut self) -> Option<(&mut u32, u32)> {
        if self.has_active_session() {
            let size = self.tab_mut().session.as_mut()?.stroke_size_target()?;
            return Some((size, MAX_OUTLINE_THICKNESS));
        }
        Some(match self.tool {
            Tool::Brush | Tool::Eraser | Tool::CloneStamp | Tool::Recolor => {
                (&mut self.tool_settings.diameter, MAX_BRUSH_DIAMETER)
            }
            Tool::Pencil => (&mut self.tool_settings.pencil_diameter, MAX_BRUSH_DIAMETER),
            Tool::LineCurve | Tool::DrawShape => (
                &mut self.tool_settings.shape_thickness,
                MAX_OUTLINE_THICKNESS,
            ),
            _ => return None,
        })
    }

    pub(crate) fn adjust_stroke_size(&mut self, delta: i32) -> SizeAdjust {
        let active_session = self.has_active_session();
        let Some((size, max)) = self.stroke_size_target() else {
            return SizeAdjust::NoTarget;
        };
        let next = size.saturating_add_signed(delta).clamp(1, max);
        if *size == next {
            return SizeAdjust::AtLimit;
        }
        *size = next;
        if active_session {
            self.tab_mut().editor.mark_full_refresh();
            self.tool_settings.shape_thickness = next;
        }
        SizeAdjust::Adjusted
    }

    pub(crate) fn paint_stroke_size_cursor(
        &mut self,
        response: &egui::Response,
        painter: &egui::Painter,
        zoom: f32,
    ) {
        let ctx = &response.ctx;
        // Vector handles can cover the canvas widget while remaining on its layer.
        if ctx.input(|input| {
            self.shortcuts
                .mouse
                .wheel_chord_down(MouseAction::WheelStrokeSize, input)
        }) && ctx.rect_contains_pointer(response.layer_id, response.interact_rect)
            && let Some(center) = ctx.input(|input| input.pointer.hover_pos())
            && let Some((size, _)) = self.stroke_size_target()
        {
            let radius = *size as f32 * zoom * 0.5;
            ctx.set_cursor_icon(egui::CursorIcon::None);
            let white = egui::Stroke::new(1.0_f32, Color32::WHITE);
            let dot_radius = if radius > 1.5 {
                painter.circle_stroke(center, radius, egui::Stroke::new(2.5_f32, Color32::BLACK));
                painter.circle_stroke(center, radius, white);
                1.0
            } else {
                radius.max(0.5)
            };
            painter.circle(center, dot_radius, Color32::BLACK, white);
        }
    }

    pub(crate) fn canvas(&mut self, ui: &mut egui::Ui) -> f32 {
        let (placement, scroll) = self.place_canvas(ui);
        let output = scroll.show(ui, |ui| self.canvas_content(ui, &placement));
        self.tab_mut().view.offset = output.state.offset;
        placement.zoom
    }

    /// The image and the gestures on it. Whatever handles the pointer first
    /// ends the interaction step, then the canvas texture is refreshed in the
    /// same frame and written into its reserved z-order slot below handles and
    /// overlays.
    fn canvas_content(&mut self, ui: &mut egui::Ui, placement: &Placement) {
        let surface = self.canvas_surface(ui, placement);
        self.canvas_interactions(ui, placement, &surface);
        let physical_scale = surface.zoom * sanitize_scale_factor(ui.ctx().pixels_per_point());
        self.refresh_image(ui.ctx(), physical_scale);
        let tab = self.tab();
        if let Some(image) = tab.image.as_ref() {
            let uv = canvas_uv_rect(tab.image_source_size, image.size(), tab.image_mip_level);
            surface.painter.set(
                surface.image_slot,
                egui::Shape::image(image.id(), surface.rect, uv, Color32::WHITE),
            );
        }
    }

    fn canvas_interactions(
        &mut self,
        ui: &mut egui::Ui,
        placement: &Placement,
        surface: &surface::Surface,
    ) {
        let modal_open = placement.modal_open;
        let mut tool = tools::controller(self.tool);
        let mut corner_hovered = false;
        let mut suppress_corner_click = false;
        if modal_open {
            let tab = self.tab_mut();
            tab.zoom_drag = None;
            tab.stroke_gesture = None;
            tab.selection_gesture = None;
            tab.selection_path.clear();
            tab.editor.finish_stroke();
        } else {
            if self.transform_session(ui, surface)
                || self.canvas_resize(ui, surface)
                || self.drawing_session(ui, surface)
            {
                return;
            }
            let corner = corner_zone(surface.rect);
            let ruler_area = surface
                .rulers
                .then(|| ruler_rects(surface.rect, ui.clip_rect()));
            let corner_mods = ui.input(|input| {
                self.shortcuts
                    .mouse
                    .action_modifiers_down(MouseAction::CanvasCornerResize, input)
            });
            let corner_hit = |pos: egui::Pos2| {
                corner.contains(pos)
                    && !self.dock.contains(pos)
                    && ui.ctx().layer_id_at(pos) == Some(surface.response.layer_id)
                    && ruler_area.is_none_or(|(h, v)| !h.contains(pos) && !v.contains(pos))
            };
            corner_hovered = corner_mods
                && ui
                    .input(|input| input.pointer.hover_pos())
                    .is_some_and(corner_hit);
            suppress_corner_click = corner_mods
                && ui
                    .ctx()
                    .input(|input| input.pointer.interact_pos())
                    .is_some_and(corner_hit);
            if self.start_canvas_resize(ui, surface) {
                return;
            }
            if corner_hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            }
            let deselects = tool.deselects_outside()
                && !(self.tool == Tool::Wand
                    && self.tool_settings.selection_combine != super::selection::Combine::Replace);
            if self.deselect_outside_click(ui, surface, deselects)
                || self.pan_canvas(ui, surface, tool.pans())
                || self.temporary_zoom(ui, surface, &placement.layout)
            {
                return;
            }
        }

        let (origin, pointer, modifiers) = ui.input(|input| {
            (
                input.pointer.press_origin(),
                input.pointer.interact_pos(),
                input.modifiers,
            )
        });
        let event = CanvasPointerEvent {
            ui,
            response: &surface.response,
            layout: &placement.layout,
            viewport: surface.viewport,
            zoom: surface.zoom,
            size: surface.size,
            painter: &surface.painter,
            origin,
            pointer,
            modifiers,
        };
        // A navigating tool answers the pointer on its own, ahead of the others.
        if !modal_open && tool.navigates() {
            if let Some(icon) = tool.cursor(&event, &self.shortcuts.mouse) {
                ui.ctx().set_cursor_icon(icon);
            }
            tool.on_pointer(&event, &mut ToolContext { app: self });
            self.paint_canvas_guides(
                ui,
                &surface.painter,
                surface.rect,
                surface.zoom,
                surface.size,
            );
            return;
        }
        let cursor = if corner_hovered {
            Some(egui::CursorIcon::ResizeNwSe)
        } else if modal_open {
            event.crosshair()
        } else {
            tool.cursor(&event, &self.shortcuts.mouse)
        };
        if let Some(icon) = cursor {
            ui.ctx().set_cursor_icon(icon);
        }
        let mut preview = self.tab().editor.selection.clone();
        if !modal_open && !suppress_corner_click {
            let cx = &mut ToolContext { app: self };
            tool.paint_overlay(&event, cx);
            if let ToolOutcome::Preview(selection) = tool.on_pointer(&event, cx) {
                preview = selection;
            }
        }
        if let Some(selection) = preview {
            paint_selection_overlay(
                &surface.painter,
                surface.rect,
                surface.zoom,
                surface.size,
                &selection,
            );
        }
        let dpi = self.tab().editor.document.resolution_dpi();
        self.tab().view.guides(ui, surface.rect, surface.zoom, dpi);
        if !modal_open {
            self.paint_stroke_size_cursor(&surface.response, &surface.canvas_overlay, surface.zoom);
        }
    }
}

/// The area around the image's bottom right corner, where resizing starts.
fn corner_zone(rect: Rect) -> Rect {
    Rect::from_center_size(rect.right_bottom(), vec2(28.0, 28.0))
}

fn ruler_insets(rulers: bool) -> Vec2 {
    if rulers {
        vec2(RULER_WIDTH + RULER_GAP, RULER_HEIGHT + RULER_GAP)
    } else {
        Vec2::ZERO
    }
}
