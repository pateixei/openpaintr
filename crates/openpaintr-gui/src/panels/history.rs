//! The history panel, the icons of its entries, and stepping through history.

use crate::editor::{Editor, HistoryLabel};
use crate::i18n::text as tr;
use crate::operations::OperationKind;
use crate::panels::dock::{self, DockMode};
use crate::plugin_text::PluginTexts;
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
            Self::Tool(tool) => {
                tool_icons::paint_tool(painter, rect, theme, enabled, current, tool);
            }
            Self::Action(icon) => {
                tool_icons::paint_icon(painter, rect, theme, icon, enabled, current);
            }
        }
    }
}

/// The glyph of a history entry: its operation kind when recorded, its tool or
/// command when it has one, and a generic mark for the rest.
pub(crate) fn history_glyph(entry: &HistoryLabel) -> HistoryGlyph {
    use HistoryGlyph::{Action, Tool as T};
    match entry.kind {
        Some(OperationKind::Adjustment) => return Action(ActionIcon::Sun),
        Some(OperationKind::Effect) => return Action(ActionIcon::Sparkle),
        None => {}
    }
    let label = entry.as_str();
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
        _ => Action(ActionIcon::Generic),
    }
}

/// Rendered row data for a single history entry, independent of the live
/// operation registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HistoryRow {
    pub(crate) state: usize,
    pub(crate) glyph: HistoryGlyph,
    pub(crate) text: String,
}

pub(crate) fn history_rows(editor: &Editor, plugin_texts: &PluginTexts) -> Vec<HistoryRow> {
    let mut entries = Vec::with_capacity(1 + editor.undo_len() + editor.redo_entries().len());
    entries.push(HistoryLabel::new("new-image"));
    entries.extend(editor.history_entries().cloned());
    entries.extend(editor.redo_entries().rev().cloned());
    entries
        .iter()
        .enumerate()
        .map(|(state, entry)| {
            let name = match entry.operation.as_deref() {
                Some(operation_id) => plugin_texts.logical(operation_id, &entry.label),
                None => i18n::logical_text(&entry.label).to_owned(),
            };
            HistoryRow {
                state,
                glyph: history_glyph(entry),
                text: i18n::display(&format!("{state}. {name}")).into_owned(),
            }
        })
        .collect()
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
        let theme = self.active_appearance().theme;
        let pinned = self.dock.pinned;
        let undo_len = self.tab().editor.undo_len();
        let mut target_state: Option<usize> = None;
        let mut request = None;
        let rows = history_rows(&self.tab().editor, &self.plugin_texts);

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
                        for row in &rows {
                            let current = row.state == undo_len;
                            let redo = row.state > undo_len;
                            let pill = theme.pill_frame(current, 8, egui::Margin::symmetric(6, 3));
                            let response = pill.show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let (glyph, _) = ui.allocate_exact_size(
                                        Vec2::splat(20.0),
                                        egui::Sense::hover(),
                                    );
                                    row.glyph.paint(ui.painter(), glyph, theme, !redo, current);
                                    let color = if current {
                                        theme.pill_active_fg()
                                    } else if redo {
                                        theme.text_muted()
                                    } else {
                                        theme.text_primary()
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&row.text).size(12.0).color(color),
                                        )
                                        .selectable(false),
                                    );
                                });
                            });
                            if response
                                .response
                                .interact(egui::Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                target_state = Some(row.state);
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
    pub(crate) fn toggle_history_panel(&mut self) {
        self.dock.toggle(DockMode::History);
    }
}

#[cfg(test)]
mod tests {
    use std::{io, sync::Arc};

    use openpaintr_core::{CancelToken, Document, Pixel};

    use super::*;
    use crate::operations::{
        DefaultShortcuts, DialogKind, Operation, OperationContext, OperationDescriptor,
        OperationId, OperationProvider, Origin, ParamBag, Registry, TileView, UiSchema,
        apply_to_editor,
    };

    #[test]
    fn history_entries_get_the_icons_of_their_tools_and_kinds() {
        assert_eq!(
            history_glyph(&HistoryLabel::new("new-image")),
            HistoryGlyph::Action(ActionIcon::NewDoc)
        );
        assert_eq!(
            history_glyph(&HistoryLabel::new("brush")),
            HistoryGlyph::Tool(Tool::Brush)
        );
        assert_eq!(
            history_glyph(&HistoryLabel::new("crop-selection")),
            HistoryGlyph::Action(ActionIcon::Crop)
        );
        assert_eq!(
            history_glyph(&HistoryLabel::operation(
                "exposure",
                OperationKind::Adjustment
            )),
            HistoryGlyph::Action(ActionIcon::Sun)
        );
        assert_eq!(
            history_glyph(&HistoryLabel::operation("brush", OperationKind::Effect)),
            HistoryGlyph::Action(ActionIcon::Sparkle)
        );
        assert_eq!(
            history_glyph(&HistoryLabel::new("something-new")),
            HistoryGlyph::Action(ActionIcon::Generic)
        );
    }

    #[test]
    fn history_rows_keep_label_and_icon_after_registry_rebuild() -> io::Result<()> {
        struct EphemeralEffect(OperationDescriptor, UiSchema);

        impl Operation for EphemeralEffect {
            fn descriptor(&self) -> &OperationDescriptor {
                &self.0
            }

            fn schema(&self) -> &UiSchema {
                &self.1
            }

            fn render_tile(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: Option<&[u8]>,
                _: &TileView<'_>,
                out: &mut [Pixel],
                _: &CancelToken,
            ) -> io::Result<()> {
                out.fill(Pixel([9, 8, 7, 255]));
                Ok(())
            }
        }

        struct EphemeralProvider;

        impl OperationProvider for EphemeralProvider {
            fn entries(&self) -> Vec<Arc<dyn Operation>> {
                vec![Arc::new(EphemeralEffect(
                    OperationDescriptor {
                        id: OperationId::new("org.example.ephemeral"),
                        label_key: "test-ephemeral".into(),
                        kind: OperationKind::Effect,
                        category_key: Some("test-category".into()),
                        shortcut_action: None,
                        shortcuts: DefaultShortcuts::default(),
                        dialog: DialogKind::None,
                        supports_repeat: true,
                        order: 0,
                    },
                    UiSchema::default(),
                ))]
            }
        }

        let (registry_a, rejected_a) =
            Registry::from_providers(&[(&EphemeralProvider, Origin::External)]);
        assert!(rejected_a.is_empty());

        let mut editor = Editor::new(Document::new(4, 4)?);
        let op = registry_a
            .get("org.example.ephemeral")
            .expect("ephemeral entry present")
            .clone();
        apply_to_editor(
            &mut editor,
            op.as_ref(),
            (Pixel::default(), Pixel::default(), 0),
            &ParamBag::new(),
            &CancelToken::default(),
        )?;

        let texts = PluginTexts::default();
        let before = history_rows(&editor, &texts);
        assert_eq!(before.len(), 2);
        assert_eq!(before[1].glyph, HistoryGlyph::Action(ActionIcon::Sparkle));
        assert_eq!(before[1].text, "1. test-ephemeral");

        let (registry_b, rejected_b) = Registry::from_providers(&[]);
        assert!(rejected_b.is_empty());
        drop(registry_a);
        assert!(registry_b.get("org.example.ephemeral").is_none());

        assert_eq!(history_rows(&editor, &texts), before);
        Ok(())
    }
}
