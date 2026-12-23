//! The native Curves dialog. Channel checkboxes, pointer state, and dragging
//! belong here; the operation itself receives only its five typed parameters.

#[cfg(test)]
use std::collections::BTreeMap;

use eframe::egui;
use openpaintr_engine::operations::{CurvePoints, ParamBag, ParamValue, curves::Curve};

#[cfg(test)]
use super::mouse_shortcuts::MouseAction;
use super::{
    i18n::{format as tr_format, text as tr},
    mouse_shortcuts::{MouseBindings, Scope},
};

const GRID_SIZE: egui::Vec2 = egui::vec2(256.0, 256.0);
const CHANNELS: [&str; 3] = ["red", "green", "blue"];
const COLORS: [egui::Color32; 3] = [
    egui::Color32::from_rgb(220, 50, 47),
    egui::Color32::from_rgb(60, 170, 60),
    egui::Color32::from_rgb(50, 100, 230),
];

#[derive(Clone, Copy)]
struct Drag {
    channel: usize,
    point: usize,
}

/// Interface-only state of the Curves dialog.
pub struct CurvesState {
    channels: [bool; 3],
    drag: Option<Drag>,
    hover: Option<(u8, u8)>,
}

impl CurvesState {
    pub fn new() -> Self {
        Self {
            channels: [true; 3],
            drag: None,
            hover: None,
        }
    }

    pub fn channels(&self) -> [bool; 3] {
        self.channels
    }

    pub fn set_channels(&mut self, channels: [bool; 3]) {
        self.channels = channels;
        self.drag = None;
    }

    pub fn hover(&self) -> Option<(u8, u8)> {
        self.hover
    }

    pub fn mode(params: &ParamBag) -> u32 {
        match params.get_ref("mode") {
            Some(ParamValue::Choice(mode)) => *mode,
            _ => 0,
        }
    }

    fn key(channel: usize) -> Option<&'static str> {
        match channel {
            0 => Some("luminosity"),
            1 => Some("red"),
            2 => Some("green"),
            3 => Some("blue"),
            _ => None,
        }
    }

    fn active_channels(mode: u32, channels: [bool; 3]) -> Vec<usize> {
        if mode == 0 {
            vec![0]
        } else {
            channels
                .iter()
                .enumerate()
                .filter_map(|(index, checked)| checked.then_some(index + 1))
                .collect()
        }
    }

    fn read(params: &ParamBag, channel: usize) -> CurvePoints {
        Self::key(channel)
            .and_then(|key| params.curve(key))
            .unwrap_or_default()
    }

    fn update(
        &self,
        params: &mut ParamBag,
        mode: u32,
        source: usize,
        edit: impl FnOnce(&mut Vec<(u8, u8)>) -> bool,
    ) -> bool {
        if !Self::active_channels(mode, self.channels).contains(&source) {
            return false;
        }
        if Self::key(source).is_none() {
            return false;
        }
        let mut points = Self::read(params, source).points().to_vec();
        if !edit(&mut points) {
            return false;
        }
        let Some(curve) = CurvePoints::new(&points) else {
            return false;
        };
        for channel in Self::active_channels(mode, self.channels) {
            if let Some(key) = Self::key(channel) {
                params.set(key, ParamValue::Curve(curve.clone()));
            }
        }
        true
    }

    /// Adds an interior point to the source curve and to every checked RGB
    /// channel. Endpoints and duplicate x coordinates are rejected.
    pub fn add_point(&self, params: &mut ParamBag, source: usize, point: (u8, u8)) -> bool {
        self.update(params, Self::mode(params), source, |points| {
            if point.0 == 0 || point.0 == 255 || points.iter().any(|existing| existing.0 == point.0)
            {
                return false;
            }
            let index = points
                .binary_search_by_key(&point.0, |existing| existing.0)
                .unwrap_or_else(|index| index);
            points.insert(index, point);
            true
        })
    }

    /// Moves a point, keeping endpoints on their fixed x coordinate and
    /// interior points strictly between their neighbors.
    pub fn move_point(
        &self,
        params: &mut ParamBag,
        source: usize,
        index: usize,
        point: (u8, u8),
    ) -> bool {
        self.update(params, Self::mode(params), source, |points| {
            if index >= points.len() {
                return false;
            }
            if index == 0 || index + 1 == points.len() {
                points[index].1 = point.1;
                return true;
            }
            let low = points[index - 1].0.saturating_add(1);
            let high = points[index + 1].0.saturating_sub(1);
            if low > high {
                return false;
            }
            points[index] = (point.0.clamp(low, high), point.1);
            true
        })
    }

    /// Removes an interior point; the two endpoints cannot be removed.
    pub fn remove_point(&self, params: &mut ParamBag, source: usize, index: usize) -> bool {
        self.update(params, Self::mode(params), source, |points| {
            if index == 0 || index + 1 >= points.len() {
                return false;
            }
            points.remove(index);
            true
        })
    }

    /// Resets only the active mode and, in RGB mode, checked channels.
    pub fn reset(&self, params: &mut ParamBag) -> bool {
        let before = params.clone();
        let mode = Self::mode(params);
        for channel in Self::active_channels(mode, self.channels) {
            if let Some(key) = Self::key(channel) {
                params.set(key, ParamValue::Curve(CurvePoints::default()));
            }
        }
        before != *params
    }

    /// Draws the dialog with the default right-click removal gesture. The
    /// application uses [`Self::ui_with_mouse`] with its configured bindings.
    #[cfg(test)]
    pub fn ui(&mut self, ui: &mut egui::Ui, params: &mut ParamBag) -> bool {
        let values = BTreeMap::from([(
            MouseAction::RemoveCurvePoint.id().to_owned(),
            vec!["Right".to_owned()],
        )]);
        let mouse = MouseBindings::compile(&values).unwrap_or_default();
        self.ui_with_mouse(ui, params, &mouse)
    }

    pub fn ui_with_mouse(
        &mut self,
        ui: &mut egui::Ui,
        params: &mut ParamBag,
        mouse: &MouseBindings,
    ) -> bool {
        let before = params.clone();
        let mut mode = Self::mode(params);
        ui.horizontal(|ui| {
            ui.label(tr("curves-mode"));
            egui::ComboBox::from_id_salt("curves-transfer-map")
                .selected_text(tr(if mode == 0 {
                    "curves-luminosity"
                } else {
                    "curves-rgb"
                }))
                .show_ui(ui, |ui| {
                    for (value, key) in [(0, "curves-luminosity"), (1, "curves-rgb")] {
                        ui.selectable_value(&mut mode, value, tr(key));
                    }
                });
        });
        if mode != Self::mode(params) {
            params.set("mode", ParamValue::Choice(mode));
            self.drag = None;
        }
        if mode == 1 {
            let mut channels = self.channels();
            let mut changed = false;
            ui.horizontal(|ui| {
                for (index, channel) in CHANNELS.iter().enumerate() {
                    changed |= ui.checkbox(&mut channels[index], tr(channel)).changed();
                }
            });
            if changed {
                self.set_channels(channels);
            }
        }
        let (rect, response) = ui.allocate_exact_size(GRID_SIZE, egui::Sense::click_and_drag());
        draw_grid(ui, rect, params, mode, self.channels());
        self.interact(ui, rect, &response, params, mouse, mode);
        if let Some((x, y)) = self.hover() {
            ui.label(tr_format(
                "curves-coordinates",
                &[&x.to_string(), &y.to_string()],
            ));
        }
        before != *params
    }

    fn interact(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        response: &egui::Response,
        params: &mut ParamBag,
        mouse: &MouseBindings,
        mode: u32,
    ) {
        let pointer = ui.ctx().input(|input| input.pointer.hover_pos());
        if pointer.is_some_and(|point| rect.contains(point)) || self.drag.is_some() {
            self.hover = pointer.map(|point| pointer_point(rect, point));
        } else {
            self.hover = None;
        }
        if mouse.click(response, Scope::CurvesGrid, false).is_some() {
            if let Some(point) = pointer
                && let Some((channel, index)) = hit_point(rect, params, mode, self.channels, point)
            {
                self.remove_point(params, channel, index);
            }
            self.drag = None;
            return;
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.start_drag(rect, params, mode, pointer);
        } else if response.dragged_by(egui::PointerButton::Primary) {
            self.continue_drag(rect, params, pointer);
        } else if response.clicked_by(egui::PointerButton::Primary) {
            self.click(rect, params, mode, pointer);
        }
    }

    fn start_drag(
        &mut self,
        rect: egui::Rect,
        params: &mut ParamBag,
        mode: u32,
        pointer: Option<egui::Pos2>,
    ) {
        let Some(pointer) = pointer else { return };
        if let Some((channel, index)) = hit_point(rect, params, mode, self.channels, pointer) {
            self.drag = Some(Drag {
                channel,
                point: index,
            });
            return;
        }
        let point = pointer_point(rect, pointer);
        let source = Self::active_channels(mode, self.channels).first().copied();
        if let Some(source) = source
            && self.add_point(params, source, point)
        {
            let index = Self::read(params, source)
                .points()
                .iter()
                .position(|existing| *existing == point)
                .unwrap_or(0);
            self.drag = Some(Drag {
                channel: source,
                point: index,
            });
        }
    }

    fn continue_drag(
        &mut self,
        rect: egui::Rect,
        params: &mut ParamBag,
        pointer: Option<egui::Pos2>,
    ) {
        let (Some(drag), Some(pointer)) = (self.drag, pointer) else {
            return;
        };
        self.move_point(
            params,
            drag.channel,
            drag.point,
            pointer_point(rect, pointer),
        );
    }

    fn click(
        &mut self,
        rect: egui::Rect,
        params: &mut ParamBag,
        mode: u32,
        pointer: Option<egui::Pos2>,
    ) {
        let Some(pointer) = pointer else { return };
        if hit_point(rect, params, mode, self.channels, pointer).is_some() {
            return;
        }
        let point = pointer_point(rect, pointer);
        if let Some(source) = Self::active_channels(mode, self.channels).first().copied() {
            self.add_point(params, source, point);
        }
    }
}

impl Default for CurvesState {
    fn default() -> Self {
        Self::new()
    }
}

fn grid_position(rect: egui::Rect, point: (u8, u8)) -> egui::Pos2 {
    egui::pos2(
        rect.left() + f32::from(point.0) / 255.0 * rect.width(),
        rect.bottom() - f32::from(point.1) / 255.0 * rect.height(),
    )
}

fn pointer_point(rect: egui::Rect, pointer: egui::Pos2) -> (u8, u8) {
    let x = ((pointer.x - rect.left()) / rect.width().max(1.0) * 255.0)
        .round()
        .clamp(0.0, 255.0) as u8;
    let y = ((rect.bottom() - pointer.y) / rect.height().max(1.0) * 255.0)
        .round()
        .clamp(0.0, 255.0) as u8;
    (x, y)
}

fn draw_grid(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    params: &ParamBag,
    mode: u32,
    channels: [bool; 3],
) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
    let guide = egui::Color32::from_gray(70);
    for part in 1..4 {
        let x = rect.left() + rect.width() * part as f32 / 4.0;
        let y = rect.top() + rect.height() * part as f32 / 4.0;
        painter.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            egui::Stroke::new(1.0_f32, guide),
        );
        painter.line_segment(
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            egui::Stroke::new(1.0_f32, guide),
        );
    }
    painter.line_segment(
        [grid_position(rect, (0, 0)), grid_position(rect, (255, 255))],
        egui::Stroke::new(1.0_f32, egui::Color32::from_gray(100)),
    );
    let visible: Vec<usize> = if mode == 0 { vec![0] } else { vec![1, 2, 3] };
    for channel in visible {
        let points = CurvesState::read(params, channel);
        let checked = channel == 0 || channels[channel - 1];
        let color = if channel == 0 {
            ui.visuals().text_color()
        } else {
            let color = COLORS[channel - 1];
            if checked {
                color
            } else {
                color.gamma_multiply(0.35)
            }
        };
        draw_curve(&painter, rect, &points, color, checked);
    }
}

fn draw_curve(
    painter: &egui::Painter,
    rect: egui::Rect,
    points: &CurvePoints,
    color: egui::Color32,
    checked: bool,
) {
    let Some(curve) = Curve::from_points(points) else {
        return;
    };
    let stroke = egui::Stroke::new(if checked { 2.0_f32 } else { 1.0_f32 }, color);
    for x in 0..255 {
        let from = grid_position(
            rect,
            (x, curve.eval(f64::from(x)).round().clamp(0.0, 255.0) as u8),
        );
        let to = grid_position(
            rect,
            (
                x + 1,
                curve.eval(f64::from(x + 1)).round().clamp(0.0, 255.0) as u8,
            ),
        );
        painter.line_segment([from, to], stroke);
    }
    for &point in points.points() {
        painter.circle_filled(
            grid_position(rect, point),
            if checked { 3.0 } else { 2.0 },
            color,
        );
    }
}

fn hit_point(
    rect: egui::Rect,
    params: &ParamBag,
    mode: u32,
    channels: [bool; 3],
    pointer: egui::Pos2,
) -> Option<(usize, usize)> {
    let active = CurvesState::active_channels(mode, channels);
    let mut best: Option<(f32, usize, usize)> = None;
    for channel in active {
        for (index, &point) in CurvesState::read(params, channel)
            .points()
            .iter()
            .enumerate()
        {
            let distance = (grid_position(rect, point) - pointer).length_sq();
            if distance <= 49.0 && best.is_none_or(|(best, _, _)| distance < best) {
                best = Some((distance, channel, index));
            }
        }
    }
    best.map(|(_, channel, index)| (channel, index))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openpaintr_engine::operations::Registry;

    fn params(mode: u32) -> ParamBag {
        let registry = Registry::builtin();
        let entry = registry.get("openpaintr.curves").expect("curves");
        let mut params = entry.schema().defaults();
        params.set("mode", ParamValue::Choice(mode));
        params
    }

    fn curve(points: &[(u8, u8)]) -> CurvePoints {
        CurvePoints::new(points).expect("valid curve")
    }

    #[test]
    fn rgb_editing_preserves_unchecked_curves_and_reset_is_active_only() {
        let mut state = CurvesState::new();
        state.set_channels([true, true, false]);
        let mut params = params(1);
        let blue = curve(&[(0, 20), (255, 220)]);
        params.set("blue", ParamValue::Curve(blue.clone()));
        assert!(state.add_point(&mut params, 1, (128, 64)));
        assert_eq!(params.curve("red"), params.curve("green"));
        assert_eq!(params.curve("blue"), Some(blue.clone()));

        let green = curve(&[(0, 30), (255, 210)]);
        let luminosity = curve(&[(0, 40), (255, 200)]);
        params.set("green", ParamValue::Curve(green.clone()));
        params.set("luminosity", ParamValue::Curve(luminosity.clone()));
        state.set_channels([true, false, false]);
        assert!(state.reset(&mut params));
        assert_eq!(params.curve("red"), Some(CurvePoints::default()));
        assert_eq!(params.curve("green"), Some(green));
        assert_eq!(params.curve("blue"), Some(blue));
        assert_eq!(params.curve("luminosity"), Some(luminosity));
    }

    #[test]
    fn drawing_without_pointer_input_does_not_change_parameters() {
        let registry = Registry::builtin();
        let entry = registry.get("openpaintr.curves").expect("curves");
        let mut params = entry.schema().defaults();
        let before = params.clone();
        let mut state = CurvesState::new();
        let ctx = egui::Context::default();
        let mut changed = true;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                changed = state.ui(ui, &mut params);
            });
        });
        assert!(!changed);
        assert_eq!(params, before);
    }

    #[test]
    fn endpoints_move_only_vertically_and_cannot_be_removed() {
        let state = CurvesState::new();
        let mut params = params(0);
        assert!(state.add_point(&mut params, 0, (128, 64)));
        assert!(state.move_point(&mut params, 0, 0, (200, 20)));
        assert_eq!(params.curve("luminosity").unwrap().points()[0], (0, 20));
        assert!(!state.remove_point(&mut params, 0, 0));
        assert!(!state.remove_point(&mut params, 0, 2));
    }
}
