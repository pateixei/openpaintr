//! The handles of each drawing session: what the pointer does to its content,
//! and what is painted to grab it.

use super::canvas::overlays::paint_dashed_line;
use super::gradient_tool::{GradientHandle, GradientSession, snap_if};
use super::session::{
    SessionOutcome, handle_response, paint_affine_box, paint_crosshair, rectangle_outline,
    resize_cursor, set_grab_cursor, track_handle_drag,
};
use super::text_tool::{TextAlign, TextSession};
use super::vector_tools::{CurveGrip, LineCurveSession, ShapeGrip, ShapeKind, ShapeSession};
use super::view::CanvasViewport;
use eframe::egui;
use eframe::egui::{Color32, Rect, Stroke, Vec2, pos2, vec2};

/// A session the pointer edits.
pub trait SessionHandles {
    /// Draws the handles and applies the pointer to the session.
    fn handles(&mut self, viewport: CanvasViewport, ui: &egui::Ui) -> SessionOutcome;
}

impl SessionHandles for LineCurveSession {
    fn handles(&mut self, viewport: CanvasViewport, ui: &egui::Ui) -> SessionOutcome {
        let bg_response = ui.interact(
            ui.clip_rect(),
            ui.id().with("line_curve_bg"),
            egui::Sense::click_and_drag(),
        );
        let mut changed = false;
        let screen_pts = self.points.map(|p| viewport.to_screen(p));

        for (idx, pos) in screen_pts.into_iter().enumerate() {
            let response = handle_response(ui, pos, 15.0, ("line_curve_pt", idx));
            set_grab_cursor(ui.ctx(), &response);
            let grip = CurveGrip::Point(idx);
            let points = self.points;
            if let Some((_, mut next)) =
                track_handle_drag(&mut self.dragging, grip, &response, viewport, false, || {
                    points
                })
            {
                if ui.ctx().input(|i| i.modifiers.shift) {
                    match idx {
                        0 => next = snap_if(self.points[3], next, true),
                        3 => next = snap_if(self.points[0], next, true),
                        _ => {}
                    }
                }
                if self.points[idx] != next {
                    self.points[idx] = next;
                    changed = true;
                }
            }
        }

        // Dragging the canvas away from a control handle moves the whole curve.
        let points = self.points;
        if let Some((drag, current)) = track_handle_drag(
            &mut self.dragging,
            CurveGrip::Body,
            &bg_response,
            viewport,
            true,
            || points,
        ) {
            let delta = current - drag.origin;
            let next = drag.start.map(|p| p + delta);
            if self.points != next {
                self.points = next;
                changed = true;
            }
        }

        let painter = ui.painter();
        let accent = ui.visuals().selection.stroke.color;
        paint_dashed_line(
            painter,
            &[screen_pts[0], screen_pts[1], screen_pts[2], screen_pts[3]],
        );
        for (idx, pos) in screen_pts.into_iter().enumerate() {
            let fill = if idx == 0 || idx == 3 {
                Color32::WHITE
            } else {
                accent
            };
            painter.circle(pos, 5.0, fill, Stroke::new(1.2_f32, Color32::BLACK));
        }

        SessionOutcome::from_interaction(bg_response.clicked(), self.dragging.is_none(), changed)
    }
}

impl SessionHandles for ShapeSession {
    fn handles(&mut self, viewport: CanvasViewport, ui: &egui::Ui) -> SessionOutcome {
        if self.params.kind == ShapeKind::Freeform {
            let bg_response = ui.interact(
                ui.clip_rect(),
                ui.id().with("shape_freeform_bg"),
                egui::Sense::click(),
            );
            let painter = ui.painter();
            if self.freeform_pts.len() >= 2 {
                let mut pts: Vec<_> = self
                    .freeform_pts
                    .iter()
                    .map(|&p| viewport.to_screen(p))
                    .collect();
                pts.push(pts[0]);
                paint_dashed_line(painter, &pts);
            }
            return SessionOutcome::from_interaction(bg_response.clicked(), true, false);
        }

        let (min, max) = self.bounds;
        let corners = [min, vec2(max.x, min.y), max, vec2(min.x, max.y)];
        let points = corners.map(|p| viewport.project(self.affine, p));
        let top = points[0].lerp(points[1], 0.5);
        let box_center = points[0].lerp(points[2], 0.5);
        let top_dir = top - box_center;
        let rotation = if top_dir.length_sq() > 1e-4 {
            top + top_dir.normalized() * 20.0
        } else {
            top + vec2(0.0, -20.0)
        };

        let bg_response = ui.interact(
            ui.clip_rect(),
            ui.id().with("shape_bg"),
            egui::Sense::click_and_drag(),
        );
        let mut changed = false;

        let targets = [
            (ShapeGrip::Corner(0), points[0]),
            (ShapeGrip::Corner(1), points[1]),
            (ShapeGrip::Corner(2), points[2]),
            (ShapeGrip::Corner(3), points[3]),
            (ShapeGrip::Rotate, rotation),
        ];
        let world = |v: Vec2| (f64::from(v.x), f64::from(v.y));

        for (grip, pos) in targets {
            let resp = handle_response(ui, pos, 14.0, ("shape_handle", grip));
            match grip {
                ShapeGrip::Corner(idx) if resp.hovered() || resp.dragged() => {
                    let base_deg = if idx.is_multiple_of(2) { 45.0 } else { 135.0 };
                    ui.ctx()
                        .set_cursor_icon(resize_cursor(self.affine.degrees as f32 + base_deg));
                }
                ShapeGrip::Rotate => set_grab_cursor(ui.ctx(), &resp),
                _ => {}
            }
            let affine = self.affine;
            let Some((drag, current)) =
                track_handle_drag(&mut self.dragging, grip, &resp, viewport, false, || affine)
            else {
                continue;
            };
            let shift = ui.ctx().input(|i| i.modifiers.shift);
            let next = match grip {
                ShapeGrip::Corner(idx) => drag.start.scale_from_anchor(
                    world(drag.origin),
                    world(current),
                    world(corners[(idx + 2) % 4]),
                    true,
                    true,
                    false,
                    shift,
                    0.02,
                ),
                // `Body` is only dragged through the background response below.
                ShapeGrip::Rotate | ShapeGrip::Body => {
                    drag.start
                        .rotate_from_drag(world(drag.origin), world(current), shift)
                }
            };
            if self.affine != next {
                self.affine = next;
                changed = true;
            }
        }

        let affine = self.affine;
        if let Some((drag, current)) = track_handle_drag(
            &mut self.dragging,
            ShapeGrip::Body,
            &bg_response,
            viewport,
            true,
            || affine,
        ) {
            let d = current - drag.origin;
            let next_shift = (
                drag.start.shift.0 + f64::from(d.x),
                drag.start.shift.1 + f64::from(d.y),
            );
            if self.affine.shift != next_shift {
                self.affine.shift = next_shift;
                changed = true;
            }
        }

        paint_affine_box(ui.painter(), points, &[], top, rotation);

        SessionOutcome::from_interaction(bg_response.clicked(), self.dragging.is_none(), changed)
    }
}

impl SessionHandles for GradientSession {
    fn handles(&mut self, viewport: CanvasViewport, ui: &egui::Ui) -> SessionOutcome {
        let start_pos = viewport.to_screen(self.start);
        let end_pos = viewport.to_screen(self.end);
        let mid_pos = start_pos.lerp(end_pos, 0.5);

        let bg_response = ui.interact(
            ui.clip_rect(),
            ui.id().with("gradient_bg"),
            egui::Sense::click_and_drag(),
        );

        let mut changed = false;
        let handles = [
            (GradientHandle::Mid, mid_pos, "gradient_mid", 14.0),
            (GradientHandle::Start, start_pos, "gradient_start", 16.0),
            (GradientHandle::End, end_pos, "gradient_end", 16.0),
        ];

        for (handle, pos, id, size) in handles {
            let response = handle_response(ui, pos, size, id);
            set_grab_cursor(ui.ctx(), &response);
            let Some((drag, current)) = track_handle_drag(
                &mut self.dragging,
                handle,
                &response,
                viewport,
                false,
                || (self.start, self.end),
            ) else {
                continue;
            };
            let constrain = ui.ctx().input(|i| i.modifiers.shift);
            let before = (self.start, self.end);
            match handle {
                GradientHandle::Start => self.start = snap_if(self.end, current, constrain),
                GradientHandle::End => self.end = snap_if(self.start, current, constrain),
                GradientHandle::Mid => {
                    let (orig_start, orig_end) = drag.start;
                    let delta = current - drag.origin;
                    self.start = orig_start + delta;
                    self.end = orig_end + delta;
                }
            }
            if (self.start, self.end) != before {
                changed = true;
            }
        }

        let painter = ui.painter();
        let accent = ui.visuals().selection.stroke.color;
        paint_dashed_line(painter, &[start_pos, end_pos]);
        for (pos, fill) in [
            (mid_pos, Color32::from_gray(220)),
            (start_pos, Color32::WHITE),
            (end_pos, accent),
        ] {
            painter.circle(pos, 5.5, fill, Stroke::new(1.2_f32, Color32::BLACK));
        }

        SessionOutcome::from_interaction(bg_response.clicked(), self.dragging.is_none(), changed)
    }
}

impl SessionHandles for TextSession {
    fn handles(&mut self, viewport: CanvasViewport, ui: &egui::Ui) -> SessionOutcome {
        let anchor_screen = viewport.to_screen(self.anchor);

        let left_offset = match self.params.align {
            TextAlign::Left => 0.0,
            TextAlign::Center => -self.last_bounds.x * 0.5,
            TextAlign::Right => -self.last_bounds.x,
        };
        let box_min = self.anchor + vec2(left_offset, 0.0);
        let box_rect = Rect::from_min_size(
            viewport.to_screen(box_min),
            self.last_bounds * viewport.zoom,
        );

        let bg_response = ui.interact(
            ui.clip_rect(),
            ui.id().with("text_bg"),
            egui::Sense::click(),
        );
        let anchor_resp = handle_response(ui, anchor_screen, 16.0, "text_anchor");
        let mut changed = false;
        set_grab_cursor(ui.ctx(), &anchor_resp);
        let anchor = self.anchor;
        if let Some((drag, current)) = track_handle_drag(
            &mut self.dragging_anchor,
            (),
            &anchor_resp,
            viewport,
            false,
            || anchor,
        ) {
            let next = drag.start + (current - drag.origin);
            if self.anchor != next {
                self.anchor = next;
                changed = true;
            }
        }

        let painter = ui.painter();
        let accent = ui.visuals().selection.stroke.color;
        paint_dashed_line(painter, &rectangle_outline(box_rect));
        paint_crosshair(painter, anchor_screen, 5.5, 210, 4.0);
        // Blinking caret hint at top-right / cursor end when editing
        if ((ui.input(|i| i.time) * 2.0) as u64).is_multiple_of(2) {
            let caret_x = match self.params.align {
                TextAlign::Left => box_rect
                    .right()
                    .min(box_rect.left() + self.last_bounds.x * viewport.zoom),
                TextAlign::Center => box_rect.center().x + self.last_bounds.x * viewport.zoom * 0.5,
                TextAlign::Right => box_rect.right(),
            };
            painter.line_segment(
                [
                    pos2(caret_x, box_rect.top()),
                    pos2(caret_x, box_rect.bottom()),
                ],
                Stroke::new(1.4_f32, accent),
            );
        }

        SessionOutcome::from_interaction(
            bg_response.clicked(),
            self.dragging_anchor.is_none(),
            changed,
        )
    }
}
