//! Editing sessions open on the canvas: transforms and drawing sessions.

use crate::App;
use crate::canvas::surface::Surface;
use crate::gradient_tool::snap_if;
use crate::session::{ActiveSession, SessionOutcome};
use crate::session_handles::SessionHandles;
use eframe::egui;

impl App {
    /// The handles of a transform session. Returns whether one is open.
    pub(super) fn transform_session(&mut self, ui: &mut egui::Ui, surface: &Surface) -> bool {
        let Surface {
            rect,
            zoom,
            viewport,
            ..
        } = *surface;
        let transform_outcome = match self.tab_mut().session.take() {
            Some(ActiveSession::Transform(mut transform)) => {
                let outcome = transform.handles(viewport, &self.shortcuts.mouse, ui);
                if outcome == SessionOutcome::Commit {
                    self.commit_transform(transform);
                } else {
                    self.tab_mut().session = Some(ActiveSession::Transform(transform));
                }
                Some(outcome)
            }
            other => {
                self.tab_mut().session = other;
                None
            }
        };
        if let Some(outcome) = transform_outcome {
            match outcome {
                SessionOutcome::Changed => {
                    self.tab_mut().editor.mark_full_refresh();
                    ui.ctx().request_repaint();
                }
                SessionOutcome::Commit => {
                    ui.ctx().request_repaint();
                }
                SessionOutcome::None => {}
            }
            let dpi = self.tab().editor.document.resolution_dpi();
            self.tab().view.guides(ui, rect, zoom, dpi);
            return true;
        }

        false
    }

    /// Creating or editing a drawing session. Returns whether one is open.
    pub(super) fn drawing_session(&mut self, ui: &mut egui::Ui, surface: &Surface) -> bool {
        let Surface {
            rect,
            zoom,
            viewport,
            ref response,
            ref painter,
            ref canvas_overlay,
            size: (width, height),
            ..
        } = *surface;
        if self.tab().session.is_some() {
            if let Some((btn, anchor)) = self.tab().session_creation {
                let (down, released, ptr, modifiers) = ui.input(|i| {
                    (
                        i.pointer.button_down(btn),
                        i.pointer.button_released(btn),
                        i.pointer.interact_pos(),
                        i.modifiers,
                    )
                });
                if let Some(pos) = ptr {
                    let cur = viewport.to_world(pos);
                    let tab = self.tab_mut();
                    let changed = match tab.session.as_mut() {
                        Some(ActiveSession::Gradient(g)) => {
                            let next = snap_if(anchor, cur, modifiers.shift);
                            let diff = g.end != next;
                            g.end = next;
                            diff
                        }
                        Some(ActiveSession::LineCurve(lc)) => {
                            let prev = lc.points;
                            lc.set_end(anchor, cur, modifiers.shift);
                            lc.points != prev
                        }
                        Some(ActiveSession::Shape(s)) => {
                            let prev = (s.bounds, s.freeform_pts.len());
                            s.set_creation_bounds(anchor, cur, modifiers.shift);
                            (s.bounds, s.freeform_pts.len()) != prev
                        }
                        _ => false,
                    };
                    if changed {
                        tab.editor.mark_full_refresh();
                        ui.ctx().request_repaint();
                    }
                }
                if !down || released {
                    self.tab_mut().session_creation = None;
                    ui.ctx().request_repaint();
                }
            } else {
                let outcome = if let Some(mut session) = self.tab_mut().session.take() {
                    let outcome = match &mut session {
                        ActiveSession::Gradient(g) => g.handles(viewport, ui),
                        ActiveSession::LineCurve(lc) => lc.handles(viewport, ui),
                        ActiveSession::Shape(s) => s.handles(viewport, ui),
                        ActiveSession::Text(t) => t.handles(viewport, ui),
                        ActiveSession::Transform(_)
                        | ActiveSession::CanvasResize(_)
                        | ActiveSession::Operation(_) => SessionOutcome::None,
                    };
                    self.tab_mut().session = Some(session);
                    outcome
                } else {
                    SessionOutcome::None
                };
                match outcome {
                    SessionOutcome::Commit => {
                        self.commit_active_session();
                        ui.ctx().request_repaint();
                    }
                    SessionOutcome::Changed => {
                        self.tab_mut().editor.mark_full_refresh();
                        ui.ctx().request_repaint();
                    }
                    SessionOutcome::None => {}
                }
            }
            self.paint_canvas_guides(ui, painter, rect, zoom, (width, height));
            self.paint_stroke_size_cursor(response, canvas_overlay, zoom);
            return true;
        }

        false
    }
}
