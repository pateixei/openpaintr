//! The Layers and History dock: a small bar of mode buttons floating over the
//! right of the canvas, and the content bar that grows out of it to the left.
//!
//! It has three states. Hidden, only the mode bar shows. While the pointer is
//! over the dock, a minimal content bar shows the layers' thumbnails or the
//! history's icons. A click on a mode opens its full panel, which stays until
//! it is closed, and, when pinned, also through clicks elsewhere.

use crate::glass::{self, Backdrop, Silhouette};
use crate::i18n::text as tr;
use crate::panels::history::history_glyph;
use crate::theme::Theme;
use crate::tool_icons::{self, ActionIcon};
use crate::widgets::paint_thumbnail;
use crate::{App, i18n};
use eframe::egui::{self, Color32, Order, Pos2, Rect, Sense, Vec2, pos2, vec2};

/// The width of the mode bar.
pub(crate) const BAR_WIDTH: f32 = 44.0;
/// The width of the minimal content bar.
pub(crate) const MINIMAL_WIDTH: f32 = 52.0;
/// The width of the full panel's content.
pub(crate) const FULL_WIDTH: f32 = 272.0;
/// The space between the dock and the canvas's edges.
const MARGIN: f32 = 10.0;
const BUTTON: f32 = 32.0;
const BAR_PADDING: f32 = 6.0;
/// The side of a cell of the minimal bar.
const CELL: f32 = 40.0;
const RADIUS: f32 = 16.0;
const FILLET: f32 = 12.0;
/// How long the minimal bar stays after the pointer leaves, in seconds.
pub(crate) const LINGER: f64 = 0.3;
/// How long the dock takes to open, and to close.
const GROW_TIME: f32 = 0.18;
const SHRINK_TIME: f32 = 0.12;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DockMode {
    #[default]
    Layers,
    History,
}

impl DockMode {
    fn icon(self) -> ActionIcon {
        match self {
            Self::Layers => ActionIcon::Layers,
            Self::History => ActionIcon::History,
        }
    }

    fn label_key(self) -> &'static str {
        match self {
            Self::Layers => "layers",
            Self::History => "history",
        }
    }
}

/// What the dock shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DockState {
    Hidden,
    Minimal(DockMode),
    Full(DockMode),
}

/// What a full panel's header asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DockRequest {
    TogglePin,
    Close,
}

/// What the dock keeps between frames.
pub(crate) struct Dock {
    /// The full panel that is open.
    pub(crate) open: Option<DockMode>,
    /// The open panel stays through clicks elsewhere.
    pub(crate) pinned: bool,
    /// The mode the minimal bar shows.
    pub(crate) peek: DockMode,
    /// When the pointer was last over the dock.
    hovered_at: Option<f64>,
    /// Where the dock was drawn last.
    pub(crate) silhouette: Option<Silhouette>,
    /// Where the image was drawn, for what shows through the glass.
    pub(crate) image: Rect,
    /// The canvas's visible area, which the dock floats over.
    pub(crate) area: Rect,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            open: None,
            pinned: false,
            peek: DockMode::default(),
            hovered_at: None,
            silhouette: None,
            image: Rect::NOTHING,
            area: Rect::NOTHING,
        }
    }
}

impl Dock {
    pub(crate) fn state(&self, now: f64) -> DockState {
        if let Some(mode) = self.open {
            DockState::Full(mode)
        } else if self
            .hovered_at
            .is_some_and(|at| now - at <= LINGER + f64::EPSILON)
        {
            DockState::Minimal(self.peek)
        } else {
            DockState::Hidden
        }
    }

    /// Opens `mode` in full, or closes it when it is open already.
    pub(crate) fn toggle(&mut self, mode: DockMode) {
        if self.open == Some(mode) {
            self.close();
        } else {
            self.open = Some(mode);
            self.peek = mode;
        }
    }

    pub(crate) fn show(&mut self, mode: DockMode) {
        self.open = Some(mode);
        self.peek = mode;
    }

    pub(crate) fn close(&mut self) {
        self.open = None;
        self.pinned = false;
    }

    pub(crate) fn apply(&mut self, request: Option<DockRequest>) {
        match request {
            Some(DockRequest::TogglePin) if self.pinned => {
                // Unpinned, the panel falls back to the minimal bar under the
                // pointer.
                self.pinned = false;
                self.open = None;
            }
            Some(DockRequest::TogglePin) => self.pinned = true,
            Some(DockRequest::Close) => self.close(),
            None => {}
        }
    }

    /// Whether `pos` is over the dock as it was last drawn.
    pub(crate) fn contains(&self, pos: Pos2) -> bool {
        self.silhouette.is_some_and(|s| {
            s.bar.expand(1.0).contains(pos)
                || (s.content.width() >= 1.0 && s.content.expand(1.0).contains(pos))
        })
    }
}

/// The pin and close buttons of a full panel's header, right to left.
pub(crate) fn header_buttons(ui: &mut egui::Ui, theme: Theme, pinned: bool) -> Option<DockRequest> {
    let size = vec2(22.0, 22.0);
    let mut request = None;
    if tool_icons::icon_button(
        ui,
        theme,
        ActionIcon::CloseWindow,
        true,
        false,
        size,
        tr("close-panel"),
    )
    .clicked()
    {
        request = Some(DockRequest::Close);
    }
    let pin_label = if pinned {
        tr("unpin-panel")
    } else {
        tr("pin-panel")
    };
    let pin = tool_icons::icon_button(ui, theme, ActionIcon::Pin, true, pinned, size, pin_label);
    pin.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, pinned, pin_label)
    });
    if pin.clicked() {
        request = Some(DockRequest::TogglePin);
    }
    request
}

impl App {
    /// The dock over the canvas's right side.
    pub(crate) fn dock(&mut self, ctx: &egui::Context) {
        let area = self.dock.area;
        if !area.is_positive() {
            return;
        }
        let now = ctx.input(|input| input.time);
        let theme = self.settings.theme;
        let bar = Rect::from_min_size(
            pos2(area.right() - MARGIN - BAR_WIDTH, area.top() + MARGIN),
            vec2(BAR_WIDTH, BAR_PADDING * 3.0 + BUTTON * 2.0),
        );
        let state = self.dock.state(now);
        let max_height = (area.height() - MARGIN * 2.0).max(bar.height());
        let (width, height) = match state {
            DockState::Hidden => (0.0, bar.height()),
            DockState::Minimal(mode) => (MINIMAL_WIDTH, self.minimal_height(mode, max_height)),
            // A narrow canvas keeps the whole panel inside it.
            DockState::Full(_) => (
                FULL_WIDTH
                    .min(bar.left() - area.left() - MARGIN)
                    .max(MINIMAL_WIDTH),
                max_height.min(620.0),
            ),
        };
        let shown = state != DockState::Hidden;
        let time = if shown { GROW_TIME } else { SHRINK_TIME };
        let id = egui::Id::new("glass_dock");
        let width = ctx.animate_value_with_time(id.with("width"), width, time);
        let height = ctx.animate_value_with_time(id.with("height"), height, time);
        let opacity =
            ctx.animate_value_with_time(id.with("opacity"), f32::from(u8::from(shown)), time);
        // Growing in, the content slides 12 points from the bar and scales up
        // a little; going, it slides 8 points back.
        let slide = (1.0 - opacity) * if shown { 12.0 } else { 8.0 };
        let scale = 0.98 + 0.02 * opacity;
        let content_height = (height * scale).max(bar.height());
        let content = Rect::from_min_max(
            pos2(bar.left() - width, bar.top()),
            pos2(bar.left(), bar.top() + content_height),
        );
        let silhouette = Silhouette {
            content,
            bar,
            radius: RADIUS,
            fillet: FILLET,
        };
        let backdrop = self
            .tab()
            .thumbnails
            .backdrop
            .as_ref()
            .map(|texture| Backdrop {
                texture: texture.id(),
                image: self.dock.image,
            });

        let mut hovered_mode = None;
        let mut clicked_mode = None;
        egui::Area::new(id)
            .order(Order::Middle)
            .fixed_pos(silhouette.bounds().min)
            .constrain(false)
            .sense(Sense::hover())
            .show(ctx, |ui| {
                let bounds = silhouette.bounds();
                ui.set_min_size(bounds.size());
                ui.set_max_size(bounds.size());
                let painter = ui.painter().with_clip_rect(area.expand(40.0));
                glass::paint(
                    &painter,
                    &silhouette,
                    theme,
                    glass::PANEL_OPACITY,
                    backdrop,
                    1.0,
                );
                if shown {
                    let inner = content.shrink2(vec2(6.0, 6.0)).translate(vec2(slide, 0.0));
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(inner)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    child.set_clip_rect(content.shrink(1.0));
                    child.set_opacity(opacity);
                    match state {
                        DockState::Minimal(DockMode::Layers) => self.minimal_layers(&mut child),
                        DockState::Minimal(DockMode::History) => self.minimal_history(&mut child),
                        DockState::Full(DockMode::Layers) => {
                            let height = inner.height();
                            self.layers(&mut child, height);
                        }
                        DockState::Full(DockMode::History) => self.history(&mut child),
                        DockState::Hidden => {}
                    }
                }
                // The mode buttons.
                for (index, mode) in [DockMode::Layers, DockMode::History]
                    .into_iter()
                    .enumerate()
                {
                    let top = bar.top() + BAR_PADDING + index as f32 * (BUTTON + BAR_PADDING);
                    let rect = Rect::from_min_size(
                        pos2(bar.center().x - BUTTON * 0.5, top),
                        Vec2::splat(BUTTON),
                    );
                    let active = match state {
                        DockState::Full(open) => open == mode,
                        DockState::Minimal(peek) => peek == mode,
                        DockState::Hidden => false,
                    };
                    let response = mode_button(ui, theme, rect, mode, active, &self.shortcuts);
                    if response.hovered() {
                        hovered_mode = Some(mode);
                    }
                    if response.clicked() {
                        clicked_mode = Some(mode);
                    }
                }
            });
        self.dock.silhouette = Some(silhouette);

        // Hover opens the minimal bar, which lingers briefly after the
        // pointer leaves. A drag that started elsewhere passes over it.
        let (pointer, dragging) = ctx.input(|input| {
            (
                input.pointer.hover_pos(),
                input.pointer.any_down() && input.pointer.press_origin().is_some(),
            )
        });
        let over = pointer.is_some_and(|pos| self.dock.contains(pos))
            && (!dragging
                || ctx
                    .input(|input| input.pointer.press_origin())
                    .is_some_and(|pos| self.dock.contains(pos)));
        if over {
            self.dock.hovered_at = Some(now);
            if let Some(mode) = hovered_mode
                && self.dock.open.is_none()
            {
                self.dock.peek = mode;
            }
        } else if let Some(at) = self.dock.hovered_at {
            let left = LINGER - (now - at);
            if left > 0.0 {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
            } else {
                self.dock.hovered_at = None;
                ctx.request_repaint();
            }
        }
        if let Some(mode) = clicked_mode {
            self.dock.toggle(mode);
            if self.dock.open != Some(DockMode::Layers) {
                self.release_dock_focus(ctx);
            }
            ctx.request_repaint();
        }

        // A click elsewhere closes an unpinned panel, unless it was in one
        // of the panel's own menus or in a dialog.
        if self.dock.open.is_some() && !self.dock.pinned && clicked_mode.is_none() {
            let pressed = ctx.input(|input| {
                input
                    .pointer
                    .press_origin()
                    .filter(|_| input.pointer.any_pressed())
            });
            if let Some(pos) = pressed
                && !self.dock.contains(pos)
                && ctx
                    .layer_id_at(pos)
                    .is_none_or(|layer| layer.order == Order::Background)
                && !self.has_modal_open()
            {
                self.dock.close();
                self.release_dock_focus(ctx);
            }
        }
    }

    /// The keyboard leaves the layers card when its panel closes.
    pub(crate) fn release_dock_focus(&mut self, ctx: &egui::Context) {
        self.finish_opacity();
        self.release_layers_card(ctx);
        self.layer_card = Default::default();
        self.layer_drag = None;
    }

    /// The height of the minimal bar's content, up to `max`.
    fn minimal_height(&self, mode: DockMode, max: f32) -> f32 {
        let editor = &self.tab().editor;
        let count = match mode {
            DockMode::Layers => editor.document.layer_count(),
            DockMode::History => 1 + editor.undo_len() + editor.redo_history().count(),
        };
        (count as f32 * CELL + 12.0).clamp(BAR_PADDING * 3.0 + BUTTON * 2.0, max)
    }

    /// The layers' thumbnails, top layer first, the active one ringed.
    fn minimal_layers(&mut self, ui: &mut egui::Ui) {
        let theme = self.settings.theme;
        let count = self.tab().editor.document.layer_count();
        let selected = self.tab().editor.selected;
        let mut chosen = None;
        egui::ScrollArea::vertical()
            .id_salt("dock_minimal_layers")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                for layer in (0..count).rev() {
                    let (cell, response) =
                        ui.allocate_exact_size(vec2(ui.available_width(), CELL), Sense::click());
                    let thumb = Rect::from_center_size(cell.center(), Vec2::splat(CELL - 8.0));
                    let active = layer == selected;
                    if active {
                        ui.painter()
                            .rect_filled(thumb.expand(3.0), 8.0, theme.pill_active_fill());
                    } else if response.hovered() {
                        ui.painter()
                            .rect_filled(thumb.expand(3.0), 8.0, theme.hover_fill());
                    }
                    let tab = self.tab();
                    let texture = tab.thumbnails.layers.get(layer).and_then(Option::as_ref);
                    if let Some(texture) = texture {
                        let size = texture.size_vec2();
                        let aspect = (size.x / size.y.max(1.0)).clamp(0.5, 2.0);
                        let fitted = if aspect >= 1.0 {
                            vec2(thumb.width(), thumb.width() / aspect)
                        } else {
                            vec2(thumb.height() * aspect, thumb.height())
                        };
                        let rect = Rect::from_center_size(thumb.center(), fitted);
                        paint_thumbnail(
                            &ui.painter_at(rect),
                            &self.checker,
                            texture.id(),
                            rect,
                            4.0,
                            Some(egui::Stroke::new(
                                1.0_f32,
                                glass::Material::of(theme).border,
                            )),
                            8.0,
                        );
                    }
                    if active {
                        ui.painter().rect_stroke(
                            thumb.expand(2.0),
                            7.0,
                            egui::Stroke::new(1.5_f32, theme.accent()),
                            egui::StrokeKind::Middle,
                        );
                    }
                    let name = tab.editor.document.layer_name(layer).unwrap_or_default();
                    let name = i18n::display(name).into_owned();
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::SelectableLabel,
                            true,
                            active,
                            &name,
                        )
                    });
                    if response.on_hover_text(name).clicked() {
                        chosen = Some(layer);
                    }
                }
            });
        if let Some(layer) = chosen {
            self.select_layer(layer);
        }
    }

    /// The history's icons, oldest first, the current state ringed and the
    /// states that can be redone dimmed.
    fn minimal_history(&mut self, ui: &mut egui::Ui) {
        let theme = self.settings.theme;
        let editor = &self.tab().editor;
        let undo_len = editor.undo_len();
        let mut entries: Vec<String> = vec!["new-image".to_owned()];
        entries.extend(editor.history().map(str::to_owned));
        entries.extend(editor.redo_history().rev().map(str::to_owned));
        let mut target = None;
        egui::ScrollArea::vertical()
            .id_salt("dock_minimal_history")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                for (state, label) in entries.iter().enumerate() {
                    let (cell, response) =
                        ui.allocate_exact_size(vec2(ui.available_width(), CELL), Sense::click());
                    let spot = Rect::from_center_size(cell.center(), Vec2::splat(CELL - 6.0));
                    let current = state == undo_len;
                    if current {
                        ui.painter()
                            .rect_filled(spot, 9.0, theme.pill_active_fill());
                    } else if response.hovered() {
                        ui.painter().rect_filled(spot, 9.0, theme.hover_fill());
                    }
                    let glyph = Rect::from_center_size(cell.center(), Vec2::splat(22.0));
                    let redo = state > undo_len;
                    history_glyph(label, &self.operations).paint(
                        ui.painter(),
                        glyph,
                        theme,
                        !redo,
                        current,
                    );
                    let text = i18n::display(&format!("{state}. {}", i18n::logical_text(label)))
                        .into_owned();
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::SelectableLabel,
                            true,
                            current,
                            &text,
                        )
                    });
                    if response.on_hover_text(text).clicked() {
                        target = Some(state);
                    }
                }
            });
        if let Some(state) = target {
            self.jump_to_history_state(state);
        }
    }
}

/// A button of the mode bar, with its shortcut in the tooltip.
fn mode_button(
    ui: &mut egui::Ui,
    theme: Theme,
    rect: Rect,
    mode: DockMode,
    active: bool,
    shortcuts: &crate::shortcuts::Shortcuts,
) -> egui::Response {
    let response = ui.interact(
        rect,
        egui::Id::new(("dock_mode", mode.label_key())),
        Sense::click(),
    );
    let fill = if active {
        theme.primary_fill()
    } else if response.hovered() {
        theme.hover_fill()
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 10.0, fill);
    let color = if active {
        Color32::WHITE
    } else {
        theme.text_primary()
    };
    tool_icons::paint_action_icon(ui.painter(), rect, color, mode.icon());
    let command = match mode {
        DockMode::Layers => crate::shortcuts::Command::FocusLayers,
        DockMode::History => crate::shortcuts::Command::ToggleHistory,
    };
    let label = tr(mode.label_key());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, label)
    });
    response.on_hover_text(shortcuts.tooltip(mode.label_key(), command))
}
