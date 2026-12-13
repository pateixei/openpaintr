//! The tools that paint along a stroke: Brush, Pencil, Eraser, Recolor, and
//! Clone Stamp.

use crate::colors::paint_color_swatch;
use crate::editor::StrokeSpec;
use crate::mouse_shortcuts::{MouseAction, Scope};
use crate::tolerance::{FillPattern, StrokeBlend};
use crate::tool_options::labeled_slider;
use crate::tools::{CanvasPointerEvent, ToolContext, ToolController, ToolOutcome};
use crate::workspace::StrokeGesture;
use crate::{App, MAX_BRUSH_DIAMETER, Tool, i18n};
use eframe::egui;
use eframe::egui::{Color32, PointerButton, RichText, vec2};
use openpaintr_core::Pixel;

pub(super) struct PaintTool(pub(super) Tool);

impl ToolController for PaintTool {
    fn tool(&self) -> Tool {
        self.0
    }

    fn options_ui(&mut self, ui: &mut egui::Ui, cx: &mut ToolContext, second_row: bool) {
        let app = &mut *cx.app;
        let theme = app.active_appearance().theme;
        match self.0 {
            Tool::Pencil => {
                ui.add_space(6.0);
                labeled_slider(
                    ui,
                    theme,
                    "size-field",
                    &mut app.tool_settings.pencil_diameter,
                    1..=MAX_BRUSH_DIAMETER,
                    " px",
                );
                App::blend_selector(ui, "pencil_blend", &mut app.tool_settings.stroke_blend);
            }
            Tool::Recolor => {
                ui.add_space(4.0);
                app.brush_size_controls(ui, "short-size-field", "short-hardness-field");
                let target = app
                    .tool_settings
                    .recolor_target
                    .unwrap_or(app.palette.secondary());
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                paint_color_swatch(
                    ui.painter(),
                    Some(&app.checker),
                    r,
                    target,
                    3.0,
                    egui::Stroke::new(1.0_f32, theme.border_color()),
                );
                if !second_row {
                    app.tolerance_options(ui, "recolor_alpha");
                }
            }
            _ => {
                ui.add_space(4.0);
                app.brush_size_controls(ui, "size-field", "hardness-field");
                labeled_slider(
                    ui,
                    theme,
                    "spacing-field",
                    &mut app.tool_settings.spacing,
                    1..=200,
                    "%",
                );
                if self.0 == Tool::Brush {
                    App::pattern_selector(ui, "brush_pattern", &mut app.tool_settings.fill_pattern);
                }
                if self.0 != Tool::Eraser {
                    App::blend_selector(ui, "stroke_blend", &mut app.tool_settings.stroke_blend);
                }
                if self.0 == Tool::CloneStamp {
                    let hint = app.tab().clone_anchor.map_or_else(
                        || {
                            i18n::format(
                                "clone-source-unset",
                                &[&app.shortcuts.mouse_hint(MouseAction::CloneSetAnchor)],
                            )
                        },
                        |(x, y)| i18n::format("clone-source", &[&x, &y]),
                    );
                    ui.label(RichText::new(hint).size(11.5).color(theme.text_muted()));
                }
            }
        }
    }

    fn wraps_options(&self) -> bool {
        self.0 == Tool::Recolor
    }

    fn wrapped_options_ui(&mut self, ui: &mut egui::Ui, cx: &mut ToolContext) {
        if self.0 == Tool::Recolor {
            cx.app.tolerance_options(ui, "recolor_alpha_wrap");
        }
    }

    fn paint_overlay(&self, event: &CanvasPointerEvent, cx: &mut ToolContext) {
        let app = &mut *cx.app;
        let zoom = event.zoom;
        let viewport = event.viewport;
        let painter = event.painter;
        let pointer = event.pointer;
        let document_point = |position| event.document_point(position);
        if self.0 != Tool::Pencil
            && (event.response.hovered() || event.response.dragged())
            && !event.ui.input(|input| {
                app.shortcuts
                    .mouse
                    .wheel_chord_down(MouseAction::WheelStrokeSize, input)
            })
            && let Some(pos) = pointer
        {
            let radius = app.tool_settings.diameter as f32 * zoom * 0.5;
            if radius > 1.5 {
                painter.circle_stroke(pos, radius, egui::Stroke::new(2.0_f32, Color32::BLACK));
                painter.circle_stroke(pos, radius, egui::Stroke::new(1.0_f32, Color32::WHITE));
            }
        }
        if self.0 == Tool::CloneStamp
            && let Some(anchor) = app.tab().clone_anchor
        {
            let src_pt = if let (Some(off), Some(pos)) =
                (app.tab().clone_offset, pointer.and_then(document_point))
            {
                vec2(
                    (i64::from(pos.0) + off.0) as f32 + 0.5,
                    (i64::from(pos.1) + off.1) as f32 + 0.5,
                )
            } else {
                vec2(anchor.0 as f32 + 0.5, anchor.1 as f32 + 0.5)
            };
            let sc = viewport.to_screen(src_pt);
            let r = (app.tool_settings.diameter as f32 * 0.5 * zoom).max(4.0);
            painter.circle_stroke(sc, r, egui::Stroke::new(1.0_f32, Color32::WHITE));
            painter.line_segment(
                [sc - vec2(5.0, 0.0), sc + vec2(5.0, 0.0)],
                egui::Stroke::new(1.0_f32, Color32::BLACK),
            );
            painter.line_segment(
                [sc - vec2(0.0, 5.0), sc + vec2(0.0, 5.0)],
                egui::Stroke::new(1.0_f32, Color32::BLACK),
            );
        }
    }

    fn on_pointer(&mut self, event: &CanvasPointerEvent, cx: &mut ToolContext) -> ToolOutcome {
        let app = &mut *cx.app;
        let ui = event.ui;
        let response = event.response;
        let pointer = event.pointer;
        let document_point = |position| event.document_point(position);
        let can_begin = event.can_begin();
        let start = event.start();
        app.tab_mut().selection_gesture = None;
        if can_begin
            && app.tab().stroke_gesture.is_none()
            && let Some(start_pt) = start
        {
            let scope = match self.0 {
                Tool::Eraser => Scope::Eraser,
                Tool::Pencil => Scope::Pencil,
                Tool::Recolor => Scope::Recolor,
                Tool::CloneStamp => Scope::CloneStamp,
                _ => Scope::Brush,
            };
            let pressed = app.shortcuts.mouse.pressed_in(ui.ctx(), scope);
            if let Some((btn, action)) = pressed {
                match action {
                    MouseAction::BrushOptions | MouseAction::EraserOptions => {
                        app.tool_size_popup = true;
                    }
                    MouseAction::BrushSampleColor => {
                        let px = app.tab().editor.sample_pixel(start_pt, false);
                        if btn == PointerButton::Secondary {
                            app.palette.set_secondary(px);
                        } else {
                            app.palette.set_primary(px);
                        }
                    }
                    MouseAction::RecolorSample => {
                        let px = app.tab().editor.sample_pixel(start_pt, false);
                        app.tool_settings.recolor_target = Some(px);
                    }
                    MouseAction::CloneSetAnchor => {
                        let tab = app.tab_mut();
                        tab.clone_anchor = Some(start_pt);
                        tab.clone_offset = None;
                        ui.ctx().request_repaint();
                    }
                    MouseAction::DrawPrimary
                    | MouseAction::DrawSecondary
                    | MouseAction::PencilPrimary
                    | MouseAction::PencilSecondary
                    | MouseAction::Erase
                    | MouseAction::RecolorPrimary
                    | MouseAction::RecolorSecondary
                    | MouseAction::ClonePaint => {
                        let spec_and_size = match action {
                            MouseAction::Erase => Some((
                                StrokeSpec::Paint {
                                    primary: Pixel::default(),
                                    secondary: Pixel::default(),
                                    pattern: FillPattern::Solid,
                                    blend: StrokeBlend::Normal,
                                    hardness: app.tool_settings.hardness,
                                    spacing: app.tool_settings.spacing,
                                    is_eraser: true,
                                },
                                app.tool_settings.diameter,
                            )),
                            MouseAction::PencilPrimary | MouseAction::PencilSecondary => {
                                let primary =
                                    app.palette.color(action == MouseAction::PencilSecondary);
                                Some((
                                    StrokeSpec::Paint {
                                        primary,
                                        secondary: app.palette.secondary(),
                                        pattern: FillPattern::Solid,
                                        blend: app.tool_settings.stroke_blend,
                                        hardness: 100,
                                        spacing: 15,
                                        is_eraser: false,
                                    },
                                    app.tool_settings.pencil_diameter,
                                ))
                            }
                            MouseAction::DrawPrimary | MouseAction::DrawSecondary => {
                                let (primary, secondary) =
                                    app.palette.pair(action == MouseAction::DrawSecondary);
                                Some((
                                    StrokeSpec::Paint {
                                        primary,
                                        secondary,
                                        pattern: app.tool_settings.fill_pattern,
                                        blend: app.tool_settings.stroke_blend,
                                        hardness: app.tool_settings.hardness,
                                        spacing: app.tool_settings.spacing,
                                        is_eraser: false,
                                    },
                                    app.tool_settings.diameter,
                                ))
                            }
                            MouseAction::RecolorPrimary | MouseAction::RecolorSecondary => {
                                let replacement =
                                    app.palette.color(action == MouseAction::RecolorSecondary);
                                let target = app
                                    .tool_settings
                                    .recolor_target
                                    .unwrap_or(app.palette.secondary());
                                Some((
                                    StrokeSpec::Recolor {
                                        target,
                                        replacement,
                                        tolerance_pct: app.tool_settings.color_tolerance,
                                        alpha_mode: app.tool_settings.alpha_match,
                                        hardness: app.tool_settings.hardness,
                                        spacing: app.tool_settings.spacing,
                                    },
                                    app.tool_settings.diameter,
                                ))
                            }
                            MouseAction::ClonePaint => {
                                if let Some(anchor) = app.tab().clone_anchor {
                                    let offset = app.tab().clone_offset.unwrap_or((
                                        i64::from(anchor.0) - i64::from(start_pt.0),
                                        i64::from(anchor.1) - i64::from(start_pt.1),
                                    ));
                                    app.tab_mut().clone_offset = Some(offset);
                                    Some((
                                        StrokeSpec::Clone {
                                            offset,
                                            blend: app.tool_settings.stroke_blend,
                                            hardness: app.tool_settings.hardness,
                                            spacing: app.tool_settings.spacing,
                                        },
                                        app.tool_settings.diameter,
                                    ))
                                } else {
                                    app.show_notice(
                                        i18n::format(
                                            "clone-source-hint",
                                            &[&app
                                                .shortcuts
                                                .mouse_hint(MouseAction::CloneSetAnchor)],
                                        ),
                                        false,
                                        None,
                                    );
                                    None
                                }
                            }
                            _ => None,
                        };
                        // A layer that shares its pixels is copied now, which
                        // may run out of memory.
                        let spec_and_size = spec_and_size.filter(|_| {
                            let writable = app.tab_mut().editor.prepare_stroke();
                            let ready = writable.is_ok();
                            if !ready {
                                app.report(writable, "");
                            }
                            ready
                        });
                        if let Some((spec, diameter)) = spec_and_size {
                            app.finish_opacity();
                            let aa_mode = app.settings.antialiasing;
                            let tab = app.tab_mut();
                            let waiting_for_drag = tab
                                .editor
                                .selection
                                .as_ref()
                                .is_some_and(|selection| selection.coverage_u8(start_pt) == 0);
                            tab.stroke_gesture = Some(StrokeGesture {
                                button: btn,
                                waiting_for_drag,
                            });
                            tab.editor.begin_stroke_with(spec, diameter, aa_mode);
                            if !waiting_for_drag {
                                tab.editor.draw_to(Some(start_pt));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(StrokeGesture {
            button,
            waiting_for_drag,
        }) = app.tab().stroke_gesture
        {
            let (down, released) = ui.input(|input| {
                (
                    input.pointer.button_down(button),
                    input.pointer.button_released(button),
                )
            });
            if (down || released)
                && (!waiting_for_drag
                    || response.dragged_by(button)
                    || response.drag_stopped_by(button))
            {
                let tab = app.tab_mut();
                tab.stroke_gesture.as_mut().unwrap().waiting_for_drag = false;
                tab.editor.draw_to(pointer.and_then(document_point));
            }
            if !down || released {
                app.tab_mut().editor.finish_stroke();
                app.tab_mut().stroke_gesture = None;
                if released {
                    ui.ctx().request_repaint();
                }
            }
        }
        ToolOutcome::Unchanged
    }
}
