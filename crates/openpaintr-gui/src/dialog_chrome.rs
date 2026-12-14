//! The header and footer that every dialog shares: a title with a close
//! button, dividers, and the dialog's buttons at the right with the main one
//! in the accent color.
//!
//! A modal dialog has no width of its own: anything that fills the width there
//! is would make it grow on every frame. The header and footer take the width
//! the dialog's contents had on the frame before, which settles at once.

use eframe::egui::{self, Align, Color32, Layout, RichText, Stroke, vec2};

use super::dialogs::drag;
use super::i18n::text as tr;
use super::theme::Theme;
use super::tool_icons::{ActionIcon, icon_button};

/// The height of the dialogs' buttons.
const BUTTON_HEIGHT: f32 = 28.0;
/// The narrowest a dialog's buttons may be.
const BUTTON_WIDTH: f32 = 84.0;

/// A dialog's header and footer, for the dialog `id`.
pub(super) struct Chrome {
    id: egui::Id,
    name: &'static str,
    width: f32,
    min_width: f32,
    theme: Theme,
    had_focus: bool,
}

/// A button of the footer.
#[derive(Clone, Copy)]
pub(super) struct Button<'a> {
    pub label: &'a str,
    /// The dialog's main action, in the accent color.
    pub primary: bool,
    pub enabled: bool,
}

impl<'a> Button<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            primary: false,
            enabled: true,
        }
    }

    pub fn primary(label: &'a str) -> Self {
        Self {
            primary: true,
            ..Self::new(label)
        }
    }

    pub fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }
}

fn focus_blocks_enter(ctx: &egui::Context) -> bool {
    ctx.memory(|memory| {
        memory.focused().is_some_and(|id| {
            id != egui::Id::new(super::LAYERS_ID) && id != egui::Id::new(super::CANVAS_ID)
        })
    })
}

impl Chrome {
    /// Starts the dialog `name`, at least `min_width` wide.
    pub fn new(ui: &mut egui::Ui, name: &'static str, min_width: f32) -> Self {
        Self::with_width_salt(ui, name, (), min_width)
    }

    /// Starts the dialog `name` with an extra salt for remembering its width.
    pub fn with_width_salt(
        ui: &mut egui::Ui,
        name: &'static str,
        width_salt: impl std::hash::Hash,
        min_width: f32,
    ) -> Self {
        let id = egui::Id::new(name).with("chrome-width").with(width_salt);
        let max_width = (ui.ctx().content_rect().width() - 32.0).max(min_width);
        let width = ui
            .ctx()
            .data(|data| data.get_temp::<f32>(id))
            .unwrap_or(0.0)
            .clamp(min_width, max_width);
        ui.set_min_width(width);
        ui.spacing_mut().item_spacing.y = 8.0;
        let theme = if ui.visuals().dark_mode {
            Theme::Dark
        } else {
            Theme::Light
        };
        let had_focus = focus_blocks_enter(ui.ctx());
        Self {
            id,
            name,
            width,
            min_width,
            theme,
            had_focus,
        }
    }

    /// The title and a close button; returns whether that was clicked.
    /// Dragging anywhere else on the header moves the dialog.
    pub fn header(&self, ui: &mut egui::Ui, title: &str) -> bool {
        // Registered before what the header holds, so that the close button
        // gets its clicks and the rest of the row the drags.
        // Like a window's title bar, it keeps the ordinary pointer.
        let (rect, handle) =
            ui.allocate_exact_size(vec2(self.width, BUTTON_HEIGHT), egui::Sense::drag());
        // The frame a drag starts counts the pointer's move from wherever it
        // was before; the dialog follows only moves made while dragging.
        if !handle.drag_started() {
            drag(ui.ctx(), self.name, handle.drag_delta());
        }
        let close = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.add(egui::Label::new(RichText::new(title).heading()).selectable(false));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        icon_button(
                            ui,
                            self.theme,
                            ActionIcon::CloseWindow,
                            true,
                            false,
                            vec2(28.0, 24.0),
                            tr("cancel"),
                        )
                        .clicked()
                    })
                    .inner
                },
            )
            .inner;
        self.divider(ui);
        close
    }

    /// A line across the dialog.
    pub fn divider(&self, ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(self.width, 1.0), egui::Sense::hover());
        ui.painter().hline(
            rect.x_range(),
            rect.center().y,
            Stroke::new(1.0_f32, self.theme.border_color()),
        );
    }

    /// A divider, then what `left` adds at the left and `buttons` at the
    /// right, in order; returns the index of the button clicked.
    pub fn footer(
        &self,
        ui: &mut egui::Ui,
        left: impl FnOnce(&mut egui::Ui),
        buttons: &[Button<'_>],
    ) -> Option<usize> {
        self.divider(ui);
        ui.allocate_ui_with_layout(
            vec2(self.width, BUTTON_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                left(ui);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut clicked = None;
                    for (index, button) in buttons.iter().enumerate().rev() {
                        if self.button(ui, *button).clicked() {
                            clicked = Some(index);
                        }
                    }
                    let seen_id = self.id.with("footer_seen_frame");
                    let frame = ui.ctx().cumulative_frame_nr();
                    let armed = ui.ctx().data_mut(|data| {
                        let prev = data.get_temp::<u64>(seen_id);
                        data.insert_temp(seen_id, frame);
                        prev.is_some_and(|p| p + 1 == frame)
                    });
                    if clicked.is_none()
                        && armed
                        && !self.had_focus
                        && !focus_blocks_enter(ui.ctx())
                        && !egui::Popup::is_any_open(ui.ctx())
                        && let Some(primary) = buttons
                            .iter()
                            .position(|button| button.primary && button.enabled)
                        && ui
                            .ctx()
                            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
                    {
                        clicked = Some(primary);
                    }
                    clicked
                })
                .inner
            },
        )
        .inner
    }

    fn button(&self, ui: &mut egui::Ui, button: Button<'_>) -> egui::Response {
        let mut widget = if button.primary {
            egui::Button::new(RichText::new(button.label).color(Color32::WHITE))
                .fill(self.theme.primary_fill())
        } else {
            egui::Button::new(button.label)
        };
        widget = widget.min_size(vec2(BUTTON_WIDTH, BUTTON_HEIGHT));
        ui.add_enabled(button.enabled, widget)
    }

    /// Records the dialog's width for the next frame.
    pub fn end(self, ui: &egui::Ui) {
        let max_width = (ui.ctx().content_rect().width() - 32.0).max(self.min_width);
        let width = ui.min_rect().width().clamp(self.min_width, max_width);
        ui.ctx().data_mut(|data| data.insert_temp(self.id, width));
    }
}
