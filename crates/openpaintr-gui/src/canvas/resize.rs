//! Resizing the canvas by dragging its edges, started from its corner.

use crate::App;
use crate::canvas::corner_zone;
use crate::canvas::overlays::paint_dashed_line;
use crate::canvas::surface::Surface;
use crate::mouse_shortcuts::{MouseAction, Scope};
use crate::session::{ActiveSession, CanvasResizeDrag, CanvasResizeSession, rectangle_outline};
use crate::view::ruler_rects;
use crate::widgets::{max_canvas_side, paint_checker};
use eframe::egui;
use eframe::egui::{Color32, PointerButton, Rect, Vec2, pos2, vec2};

impl App {
    /// The handles of a canvas resize session. Returns whether one is open.
    pub(super) fn canvas_resize(&mut self, ui: &mut egui::Ui, surface: &Surface) -> bool {
        let Surface {
            rect,
            zoom,
            viewport,
            ref painter,
            size: (width, height),
            ..
        } = *surface;
        if let Some((orig, mut preview_size, active_drag)) = self
            .tab()
            .session
            .as_ref()
            .and_then(ActiveSession::as_canvas_resize)
            .map(|cr| (cr.original, cr.preview_size, cr.dragging))
        {
            let limit = max_canvas_side(ui.ctx());
            let mut preview_rect = Rect::from_min_size(
                rect.min,
                vec2(preview_size.0 as f32, preview_size.1 as f32) * zoom,
            );
            let r_handle = pos2(preview_rect.right(), preview_rect.center().y);
            let b_handle = pos2(preview_rect.center().x, preview_rect.bottom());

            let drag_resp = ui.interact(
                ui.clip_rect(),
                ui.id().with("canvas_resize_drag"),
                egui::Sense::click_and_drag(),
            );
            let handle_hit = |pos: egui::Pos2| -> Option<CanvasResizeDrag> {
                let box_for = |c: egui::Pos2| Rect::from_center_size(c, Vec2::splat(18.0));
                if box_for(preview_rect.right_bottom()).contains(pos) {
                    Some(CanvasResizeDrag::BottomRight)
                } else if box_for(r_handle).contains(pos)
                    || ((pos.x - preview_rect.right()).abs() <= 9.0
                        && pos.y >= preview_rect.top()
                        && pos.y <= preview_rect.bottom())
                {
                    Some(CanvasResizeDrag::RightEdge)
                } else if box_for(b_handle).contains(pos)
                    || ((pos.y - preview_rect.bottom()).abs() <= 9.0
                        && pos.x >= preview_rect.left()
                        && pos.x <= preview_rect.right())
                {
                    Some(CanvasResizeDrag::BottomEdge)
                } else {
                    None
                }
            };
            let ruler_area = surface.rulers.then(|| ruler_rects(rect, ui.clip_rect()));
            let hovered_on_canvas = ui.input(|i| i.pointer.hover_pos()).filter(|p| {
                ui.clip_rect().contains(*p)
                    && !self.dock.contains(*p)
                    && ui.ctx().layer_id_at(*p) == Some(surface.response.layer_id)
                    && ruler_area.is_none_or(|(h, v)| !h.contains(*p) && !v.contains(*p))
            });
            let clicked_handle = if active_drag.is_none()
                && (drag_resp.drag_started()
                    || ui.input(|i| i.pointer.button_pressed(PointerButton::Primary)))
            {
                ui.input(|i| i.pointer.interact_pos())
                    .filter(|p| {
                        ui.clip_rect().contains(*p)
                            && !self.dock.contains(*p)
                            && ui.ctx().layer_id_at(*p) == Some(surface.response.layer_id)
                            && ruler_area.is_none_or(|(h, v)| !h.contains(*p) && !v.contains(*p))
                    })
                    .and_then(&handle_hit)
            } else {
                None
            };
            if let Some(drag_kind) = clicked_handle
                && let Some(cr) = self
                    .tab_mut()
                    .session
                    .as_mut()
                    .and_then(ActiveSession::as_canvas_resize_mut)
            {
                cr.dragging = Some(drag_kind);
            }
            let active_drag = self
                .tab()
                .session
                .as_ref()
                .and_then(ActiveSession::as_canvas_resize)
                .and_then(|cr| cr.dragging);
            if let Some(kind) = active_drag {
                ui.ctx().set_cursor_icon(kind.cursor());
                let (down, released, ptr, shift) = ui.input(|i| {
                    (
                        i.pointer.button_down(PointerButton::Primary),
                        i.pointer.button_released(PointerButton::Primary)
                            || drag_resp.drag_stopped(),
                        i.pointer.interact_pos(),
                        i.modifiers.shift,
                    )
                });
                if let Some(pos) = ptr {
                    let prev_size = preview_size;
                    let doc_px = viewport.to_world(pos);
                    let next_w = (doc_px.x.round() as i64).clamp(1, i64::from(limit)) as u32;
                    let next_h = (doc_px.y.round() as i64).clamp(1, i64::from(limit)) as u32;
                    match kind {
                        CanvasResizeDrag::RightEdge => preview_size.0 = next_w,
                        CanvasResizeDrag::BottomEdge => preview_size.1 = next_h,
                        CanvasResizeDrag::BottomRight => {
                            if shift && orig.0 > 0 && orig.1 > 0 {
                                let sx = f64::from(next_w) / f64::from(orig.0);
                                let sy = f64::from(next_h) / f64::from(orig.1);
                                let max_scale = (f64::from(limit) / f64::from(orig.0))
                                    .min(f64::from(limit) / f64::from(orig.1));
                                let scale = sx.max(sy).min(max_scale);
                                preview_size = (
                                    ((f64::from(orig.0) * scale).round() as u32).clamp(1, limit),
                                    ((f64::from(orig.1) * scale).round() as u32).clamp(1, limit),
                                );
                            } else {
                                preview_size = (next_w, next_h);
                            }
                        }
                    }
                    if preview_size != prev_size {
                        if let Some(cr) = self
                            .tab_mut()
                            .session
                            .as_mut()
                            .and_then(ActiveSession::as_canvas_resize_mut)
                        {
                            cr.preview_size = preview_size;
                        }
                        preview_rect = Rect::from_min_size(
                            rect.min,
                            vec2(preview_size.0 as f32, preview_size.1 as f32) * zoom,
                        );
                        ui.ctx().request_repaint();
                    }
                }
                if (!down || released)
                    && let Some(cr) = self
                        .tab_mut()
                        .session
                        .as_mut()
                        .and_then(ActiveSession::as_canvas_resize_mut)
                {
                    cr.dragging = None;
                }
            } else if let Some(ptr) = hovered_on_canvas
                && let Some(hit) = handle_hit(ptr)
            {
                ui.ctx().set_cursor_icon(hit.cursor());
            }

            let appearance = self.active_appearance();
            let checker_tile = appearance.settings.checker_size.tile_px();
            let overlay = ui.painter();
            let paint_checker_strip = |strip: Rect| {
                if strip.is_positive() {
                    paint_checker(
                        overlay,
                        &self.checker,
                        strip,
                        vec2(
                            (strip.width() / (checker_tile * zoom)).max(0.25),
                            (strip.height() / (checker_tile * zoom)).max(0.25),
                        ),
                    );
                }
            };
            if preview_size.0 > width {
                let right_strip = Rect::from_min_max(
                    pos2(rect.right(), rect.top()),
                    pos2(
                        preview_rect.right(),
                        preview_rect.bottom().min(rect.bottom()),
                    ),
                );
                paint_checker_strip(right_strip);
            } else if preview_size.0 < width {
                let trim_right =
                    Rect::from_min_max(pos2(preview_rect.right(), rect.top()), rect.right_bottom());
                if trim_right.is_positive() {
                    overlay.rect_filled(trim_right, 0.0, Color32::from_black_alpha(120));
                }
            }
            if preview_size.1 > height {
                let bottom_strip = Rect::from_min_max(
                    pos2(rect.left(), rect.bottom()),
                    preview_rect.right_bottom(),
                );
                paint_checker_strip(bottom_strip);
            } else if preview_size.1 < height {
                let trim_bottom = Rect::from_min_max(
                    pos2(rect.left(), preview_rect.bottom()),
                    pos2(preview_rect.right().min(rect.right()), rect.bottom()),
                );
                if trim_bottom.is_positive() {
                    overlay.rect_filled(trim_bottom, 0.0, Color32::from_black_alpha(120));
                }
            }

            paint_dashed_line(overlay, &rectangle_outline(preview_rect));
            overlay.rect_stroke(
                preview_rect,
                0.0,
                egui::Stroke::new(1.2_f32, appearance.theme.accent()),
                egui::StrokeKind::Outside,
            );
            for handle_pos in [
                pos2(preview_rect.right(), preview_rect.center().y),
                pos2(preview_rect.center().x, preview_rect.bottom()),
                preview_rect.right_bottom(),
            ] {
                overlay.rect(
                    Rect::from_center_size(handle_pos, Vec2::splat(9.0)),
                    1.0,
                    Color32::WHITE,
                    egui::Stroke::new(1.2_f32, Color32::BLACK),
                    egui::StrokeKind::Outside,
                );
            }
            let badge_galley = overlay.layout_no_wrap(
                format!("{} × {} px", preview_size.0, preview_size.1),
                egui::FontId::proportional(11.5),
                Color32::WHITE,
            );
            let badge_size = badge_galley.size() + vec2(10.0, 6.0);
            let clip = ui.clip_rect().shrink(4.0);
            let desired = preview_rect.right_bottom() + vec2(8.0, 8.0);
            let max_min = pos2(
                (clip.right() - badge_size.x).max(clip.left()),
                (clip.bottom() - badge_size.y).max(clip.top()),
            );
            let badge_pos = pos2(
                desired.x.clamp(clip.left(), max_min.x),
                desired.y.clamp(clip.top(), max_min.y),
            );
            let badge_rect = Rect::from_min_size(badge_pos, badge_size);
            overlay.rect_filled(badge_rect, 4.0, Color32::from_black_alpha(190));
            overlay.galley(badge_pos + vec2(5.0, 3.0), badge_galley, Color32::WHITE);

            self.paint_canvas_guides(ui, painter, rect, zoom, (width, height));
            return true;
        }

        false
    }

    /// Starts resizing on a gesture at the corner. Returns whether it did.
    pub(super) fn start_canvas_resize(&mut self, ui: &mut egui::Ui, surface: &Surface) -> bool {
        let Surface {
            rect,
            zoom,
            ref painter,
            size: (width, height),
            ..
        } = *surface;
        let corner_zone = corner_zone(rect);
        let ruler_area = surface.rulers.then(|| ruler_rects(rect, ui.clip_rect()));
        let trigger_corner_resize = if !self.has_active_session()
            && ui
                .ctx()
                .input(|input| input.pointer.interact_pos())
                .is_some_and(|pos| {
                    corner_zone.contains(pos)
                        && !self.dock.contains(pos)
                        && ui.ctx().layer_id_at(pos) == Some(surface.response.layer_id)
                        && ruler_area.is_none_or(|(h, v)| !h.contains(pos) && !v.contains(pos))
                }) {
            self.shortcuts
                .mouse
                .double_clicked_in(ui.ctx(), Scope::CanvasCorner)
                .and_then(|(_, act)| {
                    (act == MouseAction::CanvasCornerResize)
                        .then(|| ui.input(|input| input.modifiers.ctrl || input.modifiers.command))
                })
        } else {
            None
        };
        if let Some(ctrl_down) = trigger_corner_resize {
            self.finish_opacity();
            let tab = self.tab_mut();
            tab.clear_gestures();
            tab.session = Some(ActiveSession::CanvasResize(CanvasResizeSession {
                original: (width, height),
                preview_size: (width, height),
                dragging: None,
                prev_ctrl: ctrl_down,
            }));
            ui.ctx().request_repaint();
            self.paint_canvas_guides(ui, painter, rect, zoom, (width, height));
            return true;
        }
        false
    }
}
