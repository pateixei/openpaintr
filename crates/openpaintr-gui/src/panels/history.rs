//! The history panel, the icons of its entries, and stepping through history.

use crate::i18n::text as tr;
use crate::operations::{self, OperationKind};
use crate::panels::dock::{self, DockMode};
use crate::selection::Shape;
use crate::theme::Theme;
use crate::tool_icons::{self, ActionIcon};
use crate::{App, Tool, i18n};
use eframe::egui::{self, Painter, Rect, RichText, Vec2};

/// What stands for a history entry in the minimal bar and beside its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryGlyph {
    Tool(Tool),
    Action(ActionIcon),
}

impl HistoryGlyph {
    pub(crate) fn paint(
        self,
        painter: &Painter,
        rect: Rect,
        theme: Theme,
        enabled: bool,
        current: bool,
    ) {
        match self {
            Self::Tool(tool) => tool_icons::paint_tool(painter, rect, theme, enabled, tool),
            Self::Action(icon) => {
                tool_icons::paint_icon(painter, rect, theme, icon, enabled, current);
            }
        }
    }
}

/// The glyph of the history entry `label`: its tool or command when it has
/// one, a sun for adjustments, a sparkle for effects, and a generic mark for
/// the rest.
pub(crate) fn history_glyph(label: &str, registry: &operations::Registry) -> HistoryGlyph {
    use HistoryGlyph::{Action, Tool as T};
    match label {
        "new-image" => Action(ActionIcon::NewDoc),
        "brush" | "stroke" => T(Tool::Brush),
        "pencil" => T(Tool::Pencil),
        "eraser" | "erase-selection" => T(Tool::Eraser),
        "bucket" | "fill-selection" => T(Tool::Bucket),
        "gradient" => T(Tool::Gradient),
        "clone-stamp" => T(Tool::CloneStamp),
        "recolor" => T(Tool::Recolor),
        "text" => T(Tool::Text),
        "line-curve" => T(Tool::LineCurve),
        "shape" => T(Tool::DrawShape),
        "select-all" | "deselect" | "invert-selection" | "selection" => {
            T(Tool::Select(Shape::Rectangle))
        }
        "crop-selection" => Action(ActionIcon::Crop),
        "cut" => Action(ActionIcon::Cut),
        "paste" | "paste-mask" | "paste-new-layer" => Action(ActionIcon::Paste),
        "transform-pixels" | "transform-selection" | "layer-rotate-zoom" => {
            Action(ActionIcon::Move)
        }
        "add-layer" | "import-layer" => Action(ActionIcon::NewLayer),
        "delete-layer" => Action(ActionIcon::Trash),
        "duplicate-layer" => Action(ActionIcon::Duplicate),
        "merge-layer-down" | "flatten" => Action(ActionIcon::MergeDown),
        "layer-up" | "layer-to-top" | "reorder-layer" | "move-layer" => Action(ActionIcon::ArrowUp),
        "layer-down" | "layer-to-bottom" => Action(ActionIcon::ArrowDown),
        "visibility" => Action(ActionIcon::EyeOpen),
        "layer" | "rename-layer" | "opacity" | "blend-mode" => Action(ActionIcon::Layers),
        _ if label.starts_with("flip") || label.starts_with("rotate") => {
            Action(ActionIcon::LayerGeometry)
        }
        _ => match registry
            .entries()
            .find(|entry| entry.descriptor().label_key == label)
            .map(|entry| entry.descriptor().kind)
        {
            Some(OperationKind::Adjustment) => Action(ActionIcon::Sun),
            Some(OperationKind::Effect) => Action(ActionIcon::Sparkle),
            None => Action(ActionIcon::Generic),
        },
    }
}

impl App {
    pub(crate) fn step_history(&mut self, redo: bool) {
        self.finish_opacity();
        self.commit_active_session();
        let result = if redo {
            self.tab_mut().editor.redo()
        } else {
            self.tab_mut().editor.undo()
        };
        self.finish_change(result);
    }

    pub(crate) fn jump_to_history_state(&mut self, state: usize) {
        self.finish_opacity();
        self.commit_active_session();
        let result = self.tab_mut().editor.jump_to_state(state);
        self.finish_change(result);
    }

    /// The full history panel: every entry with its icon and name.
    pub(crate) fn history(&mut self, ui: &mut egui::Ui) {
        let theme = self.settings.theme;
        let pinned = self.dock.pinned;
        let undo_len = self.tab().editor.undo_len();
        let mut target_state: Option<usize> = None;
        let mut request = None;
        let mut entries: Vec<String> = vec!["new-image".to_owned()];
        entries.extend(self.tab().editor.history().map(str::to_owned));
        entries.extend(self.tab().editor.redo_history().rev().map(str::to_owned));
        let operations = self.operations.clone();

        theme.glass_card(
            ui,
            tr("history"),
            |ui| request = dock::header_buttons(ui, theme, pinned),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("history")
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (state, label) in entries.iter().enumerate() {
                            let current = state == undo_len;
                            let redo = state > undo_len;
                            let pill = theme.pill_frame(current, 8, egui::Margin::symmetric(6, 3));
                            let clicked = pill
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        let (glyph, _) = ui.allocate_exact_size(
                                            Vec2::splat(20.0),
                                            egui::Sense::hover(),
                                        );
                                        history_glyph(label, &operations).paint(
                                            ui.painter(),
                                            glyph,
                                            theme,
                                            !redo,
                                            current,
                                        );
                                        let color = if current {
                                            theme.pill_active_fg()
                                        } else if redo {
                                            theme.text_muted()
                                        } else {
                                            theme.text_primary()
                                        };
                                        let text = i18n::display(&format!(
                                            "{state}. {}",
                                            i18n::logical_text(label)
                                        ))
                                        .into_owned();
                                        ui.add(
                                            egui::Button::new(
                                                RichText::new(text).size(12.0).color(color),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    })
                                    .inner
                                })
                                .inner;
                            if clicked {
                                target_state = Some(state);
                            }
                        }
                    });
            },
        );
        self.dock.apply(request);
        if request.is_some() && self.dock.open.is_none() {
            self.release_dock_focus(ui.ctx());
        }
        if let Some(target) = target_state {
            self.jump_to_history_state(target);
        }
    }

    /// Opens the history panel, or closes it when it is open.
    pub(crate) fn toggle_history_panel(&mut self, ctx: &egui::Context) {
        self.dock.toggle(DockMode::History);
        if self.dock.open != Some(DockMode::Layers) {
            self.release_dock_focus(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_entries_get_the_icons_of_their_tools_and_kinds() {
        let registry = operations::Registry::builtin();
        assert_eq!(
            history_glyph("new-image", &registry),
            HistoryGlyph::Action(ActionIcon::NewDoc)
        );
        assert_eq!(
            history_glyph("brush", &registry),
            HistoryGlyph::Tool(Tool::Brush)
        );
        assert_eq!(
            history_glyph("crop-selection", &registry),
            HistoryGlyph::Action(ActionIcon::Crop)
        );
        let exposure = registry
            .entries()
            .find(|entry| entry.descriptor().id.as_str() == "openpaintr.exposure")
            .unwrap()
            .descriptor()
            .label_key;
        assert_eq!(
            history_glyph(exposure, &registry),
            HistoryGlyph::Action(ActionIcon::Sun)
        );
        assert_eq!(
            history_glyph("something-new", &registry),
            HistoryGlyph::Action(ActionIcon::Generic)
        );
    }
}
