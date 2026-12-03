//! Where the image goes in the canvas: fitting, zooming, scrolling, and panning.

use crate::App;
use crate::canvas::ruler_insets;
use crate::mouse_shortcuts::{MouseAction, Scope, Trigger};
use crate::session::ActiveSession;
use crate::view::{MAX_ZOOM, MIN_ZOOM};
use crate::workspace::DocumentTab;
use eframe::egui;
use eframe::egui::{Vec2, vec2};

/// The measures that place a zoomed image in the canvas.
#[derive(Clone, Copy)]
pub(crate) struct Layout {
    /// The document's size.
    pub(crate) pixels: Vec2,
    available: Vec2,
    pub(crate) padding: f32,
    insets: Vec2,
    /// The space beside the rulers.
    pub(crate) usable: Vec2,
    overscroll: Vec2,
}

impl Layout {
    /// The scrolled space for an image shown at `scaled` size.
    fn canvas_space(&self, scaled: Vec2) -> Vec2 {
        scaled.max(self.usable) + self.overscroll * 2.0 + self.insets
    }

    /// Zooms to `next_zoom` with `doc_point` in the middle of the view.
    pub(crate) fn center_on(&self, tab: &mut DocumentTab, next_zoom: f32, doc_point: Vec2) {
        let next = next_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let scaled = self.pixels * next;
        let space = self.canvas_space(scaled);
        tab.zoom = Some(next);
        tab.view.scroll_to = Some((space - scaled) * 0.5 + doc_point * next - self.available * 0.5);
    }

    /// The scroll offset at which zooming from `from` to `to` keeps what is in
    /// the middle of the view there, so a centered image grows and shrinks
    /// evenly on all sides.
    fn anchored(&self, from: f32, to: f32, offset: Vec2) -> Vec2 {
        // The middle of the view, and where the image starts, both from the
        // corner of the panel when it is not scrolled.
        let middle = (self.available + self.insets) * 0.5;
        let start = |zoom: f32| {
            (self.canvas_space(self.pixels * zoom) - self.pixels * zoom + self.insets) * 0.5
        };
        let point = (middle - start(from) + offset) / from;
        let mut zoomed = point * to - middle + start(to);
        // A centered axis stays exactly centered: scroll offsets are rounded
        // to screen pixels, and the error would add up from zoom to zoom.
        let center = |zoom: f32| (self.canvas_space(self.pixels * zoom) - self.available) * 0.5;
        for axis in 0..2 {
            if (offset[axis] - center(from)[axis]).abs() < 1.5 {
                zoomed[axis] = center(to)[axis];
            }
        }
        zoomed
    }
}

/// A frame's layout, ready for the scrolled canvas.
pub(super) struct Placement {
    pub(super) layout: Layout,
    pub(super) modal_open: bool,
    pub(super) zoom: f32,
    pub(super) space: Vec2,
    pub(super) base_space: Vec2,
}

impl App {
    /// Applies zooming, panning, and recentering, and lays the canvas out.
    pub(super) fn place_canvas(&mut self, ui: &mut egui::Ui) -> (Placement, egui::ScrollArea) {
        let (width, height) = self.tab().editor.document.dimensions();
        let pixels = vec2(width as f32, height as f32);
        let available = ui.available_size();
        let padding = 24.0;
        let rulers = self.tab().view.rulers;
        let insets = ruler_insets(rulers);
        let usable = (available - insets).max(Vec2::splat(1.0));
        let fit = ((usable.x - padding) / pixels.x)
            .min((usable.y - padding) / pixels.y)
            .clamp(MIN_ZOOM, 1.0);
        let overscroll = (usable * 0.35).max(Vec2::splat(padding));
        let geometry = Layout {
            pixels,
            available,
            padding,
            insets,
            usable,
            overscroll,
        };
        let fit_selection = std::mem::take(&mut self.tab_mut().view.fit_selection);
        if fit_selection
            && let Some((min, max)) = self
                .tab()
                .editor
                .selection
                .as_ref()
                .and_then(|s| s.bounds((width, height)))
        {
            let region = vec2((max.0 - min.0 + 1) as f32, (max.1 - min.1 + 1) as f32);
            let next = ((usable.x - padding) / region.x).min((usable.y - padding) / region.y);
            let center = vec2(min.0 as f32, min.1 as f32) + region * 0.5;
            geometry.center_on(self.tab_mut(), next, center);
        }

        let modal_open = self.has_modal_open() || self.colors_open;
        let panel_rect = ui.available_rect_before_wrap();
        if !modal_open && !egui::Popup::is_any_open(ui.ctx()) {
            let hover_pos = ui.input(|input| input.pointer.hover_pos());
            // The wheel over the dock or another floating layer scrolls it, not the image.
            if hover_pos.is_some_and(|pos| {
                panel_rect.contains(pos)
                    && !self.dock.contains(pos)
                    && ui.ctx().layer_id_at(pos) == Some(ui.layer_id())
            }) {
                let line_scroll_speed = ui
                    .ctx()
                    .options(|options| options.input_options.line_scroll_speed);
                let (scroll, magnify, size_delta) = ui.input(|input| {
                    let mut scroll = Vec2::ZERO;
                    let mut magnify = 0.0;
                    let mut size_delta = 0i32;
                    // Use the event axes before egui folds Shift+vertical wheel into horizontal scroll.
                    for event in &input.events {
                        let egui::Event::MouseWheel {
                            unit,
                            delta,
                            modifiers,
                        } = *event
                        else {
                            continue;
                        };
                        let scale = match unit {
                            egui::MouseWheelUnit::Point => 1.0,
                            egui::MouseWheelUnit::Line => line_scroll_speed,
                            egui::MouseWheelUnit::Page => input.viewport_rect().height(),
                        };
                        for (trigger, amount) in
                            [(Trigger::Wheel, delta.y), (Trigger::WheelX, delta.x)]
                        {
                            if amount == 0.0 || !amount.is_finite() {
                                continue;
                            }
                            match self.shortcuts.mouse.resolve(
                                Scope::Canvas,
                                trigger,
                                modifiers,
                                |key| input.key_down(key),
                            ) {
                                Some(MouseAction::WheelVertical) => scroll.y += amount * scale,
                                Some(MouseAction::WheelHorizontal) => scroll.x += amount * scale,
                                Some(MouseAction::WheelZoom) => magnify += amount * scale,
                                Some(MouseAction::WheelStrokeSize) => {
                                    let steps = match unit {
                                        egui::MouseWheelUnit::Line => amount.abs().round().max(1.0),
                                        _ => 1.0,
                                    };
                                    size_delta =
                                        size_delta.saturating_add((steps * amount.signum()) as i32);
                                }
                                _ => {}
                            }
                        }
                    }
                    (scroll, magnify, size_delta)
                });
                if size_delta != 0
                    && self.adjust_stroke_size(size_delta) == super::SizeAdjust::Adjusted
                {
                    ui.ctx().request_repaint();
                }
                if scroll != Vec2::ZERO || magnify != 0.0 {
                    let current = self.tab().zoom.unwrap_or(fit);
                    let next = (current * 1.0025_f32.powf(magnify).clamp(0.5, 2.0))
                        .clamp(MIN_ZOOM, MAX_ZOOM);
                    let tab = self.tab_mut();
                    let mut offset = tab.view.scroll_to.unwrap_or(tab.view.offset);
                    if magnify != 0.0 {
                        offset = geometry.anchored(current, next, offset);
                        tab.zoom = Some(next);
                    }
                    let target_zoom = tab.zoom.unwrap_or(fit);
                    let target_max =
                        (geometry.canvas_space(pixels * target_zoom) - available).max(Vec2::ZERO);
                    let next_offset = (offset - scroll).clamp(Vec2::ZERO, target_max);
                    if magnify != 0.0 || (next_offset - tab.view.offset).length_sq() > 1e-4 {
                        tab.view.scroll_to = Some(next_offset);
                        ui.ctx().request_repaint();
                    }
                }
            }
        }

        // A resized window shows the image centered again, at the zoom it had.
        let window = ui.ctx().content_rect().size();
        let tab = self.tab_mut();
        if tab.view.window.is_some_and(|previous| previous != window) {
            tab.zoom.get_or_insert(tab.display_zoom);
            tab.view.centered = false;
            tab.view.scroll_to = None;
        }
        tab.view.window = Some(window);
        let zoom = self.tab().zoom.unwrap_or(fit);
        let size = pixels * zoom;
        let base_space = geometry.canvas_space(size);
        let mut space = base_space;
        if let Some(cr) = self
            .tab()
            .session
            .as_ref()
            .and_then(ActiveSession::as_canvas_resize)
        {
            let preview_px = vec2(cr.preview_size.0 as f32, cr.preview_size.1 as f32) * zoom;
            space = space.max(geometry.canvas_space(preview_px));
        }
        let max_offset = (space - available).max(Vec2::ZERO);
        // Zooming from a menu, a shortcut, or the status bar. Zooming that aims
        // at a point has set where to scroll already.
        let tab = self.tab_mut();
        if tab.view.centered && tab.view.scroll_to.is_none() && zoom != tab.display_zoom {
            let offset = geometry.anchored(tab.display_zoom, zoom, tab.view.offset);
            tab.view.scroll_to = Some(offset.clamp(Vec2::ZERO, max_offset));
        }
        if !self.tab().view.centered {
            let tab = self.tab_mut();
            tab.view.centered = true;
            tab.view.scroll_to.get_or_insert(max_offset * 0.5);
        }
        // Apply active pan movement before laying out and painting the scroll area.
        let can_pan = !modal_open && !self.has_active_session();
        let tab = self.tab_mut();
        if let Some(gesture) = tab.pan_gesture.as_mut() {
            let (position, down, released) = ui.input(|input| {
                (
                    input.pointer.latest_pos(),
                    input.pointer.button_down(gesture.button),
                    input.pointer.button_released(gesture.button),
                )
            });
            if can_pan
                && (down || released)
                && let Some((previous, current)) = gesture.last_position.zip(position)
                && current != previous
            {
                let offset = tab.view.scroll_to.unwrap_or(tab.view.offset);
                tab.view.scroll_to =
                    Some((offset - (current - previous)).clamp(Vec2::ZERO, max_offset));
            }
            gesture.last_position = position;
            if !can_pan || !down {
                tab.pan_gesture = None;
            }
        }
        let mut scroll = egui::ScrollArea::both()
            .auto_shrink([false; 2])
            .scroll_source(egui::scroll_area::ScrollSource {
                drag: false,
                mouse_wheel: false,
                ..Default::default()
            });
        if let Some(offset) = self.tab_mut().view.scroll_to.take() {
            scroll = scroll.scroll_offset(offset.clamp(Vec2::ZERO, max_offset));
        }

        let placement = Placement {
            layout: geometry,
            modal_open,
            zoom,
            space,
            base_space,
        };
        (placement, scroll)
    }
}
