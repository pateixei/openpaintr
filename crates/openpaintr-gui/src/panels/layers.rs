//! The layers card: the layer list, whose rows can be dragged to reorder the
//! layers, the menus with every layer command, and renaming in place.

use crate::dialogs::LayerPropertiesDialog;
use crate::i18n::text as tr;
use crate::mouse_shortcuts::{MouseAction, Scope};
use crate::panels::dock;
use crate::shortcuts::Command;
use crate::theme::CARD_CORNER_RADIUS;
use crate::widgets::{blend_mode_combo, opacity_slider, paint_thumbnail};
use crate::{App, LAYERS_ID, i18n, tool_icons};
use eframe::egui;
use eframe::egui::{Align, Color32, PointerButton, Rect, RichText, Vec2, pos2, vec2};
use openpaintr_core::{BlendMode, LayerMeta, LayerProps, is_valid_layer_name};

/// The menu with every layer command, opened from a row, the header, or the
/// keyboard.
const LAYER_MENU_ID: &str = "layer_card_menu";
/// The field that edits a layer's name in its row.
pub(crate) const LAYER_RENAME_ID: &str = "layer_card_rename";

/// What the layers card keeps between frames, besides a drag.
#[derive(Default)]
pub(crate) struct LayerCard {
    pub(crate) rename: Option<LayerRename>,
    /// The keyboard asked for the layer menu.
    pub(crate) open_menu: bool,
    /// The menu opened from the keyboard and its first item takes focus.
    focus_menu: bool,
    /// Where the selected layer's row was last drawn.
    selected_row: Option<Rect>,
    /// Where the layer menu opened.
    menu_at: egui::Pos2,
}

/// A layer's name being edited in its row.
pub(crate) struct LayerRename {
    tab: usize,
    layer: usize,
    pub(crate) text: String,
    /// The field has been given focus and its text selected.
    started: bool,
    /// Escape was pressed in the field.
    cancelled: bool,
}

/// A layer card being dragged to another place in the list.
#[derive(Clone, Copy)]
pub(crate) struct LayerDrag {
    pub(crate) tab: usize,
    /// How many layers the document had.
    pub(crate) count: usize,
    pub(crate) layer: usize,
    /// How far below the card's top the pointer holds it.
    pub(crate) grab: f32,
    pub(crate) height: f32,
}

/// Where a dragged card is, and the place it would take, counted from the top.
#[derive(Clone, Copy)]
pub(crate) struct LayerPlace {
    pub(crate) top: f32,
    pub(crate) index: usize,
}

/// A soft dashed border, rounded like a layer row, around an item being
/// dragged.
pub(crate) fn paint_drag_outline(painter: &egui::Painter, rect: Rect, color: Color32) {
    const RADIUS: f32 = 6.0;
    const CORNER_STEPS: u8 = 6;
    let rect = rect.shrink(0.5);
    let inner = rect.shrink(RADIUS);
    // Each corner's center and the quarter turn where its arc starts, going
    // clockwise from the top right.
    let corners = [
        (inner.right_top(), 3.0),
        (inner.right_bottom(), 0.0),
        (inner.left_bottom(), 1.0),
        (inner.left_top(), 2.0),
    ];
    let mut points: Vec<egui::Pos2> = corners
        .into_iter()
        .flat_map(|(center, start)| {
            (0..=CORNER_STEPS).map(move |step| {
                let turns = start + f32::from(step) / f32::from(CORNER_STEPS);
                center + RADIUS * Vec2::angled(turns * std::f32::consts::FRAC_PI_2)
            })
        })
        .collect();
    points.extend(points.first().copied());
    painter.extend(egui::Shape::dashed_line(
        &points,
        egui::Stroke::new(1.0_f32, color),
        4.0,
        3.0,
    ));
}

impl App {
    pub(crate) fn toggle_layer_visibility(&mut self, layer: usize) {
        self.finish_opacity();
        let Some(before) = self.tab().editor.document.layer_properties(layer) else {
            return;
        };
        let result = self.tab_mut().editor.set_properties(
            layer,
            LayerProps {
                visible: !before.visible,
                ..before
            },
        );
        if result.is_ok() {
            self.tab_mut().editor.record_properties(layer, before);
        }
        self.finish_geometry(result);
    }

    pub(crate) fn open_layer_properties(&mut self, layer: usize) {
        self.finish_opacity();
        self.tab_mut().editor.finish_stroke();
        if let Some(meta) = self.tab().editor.document.layer_meta(layer) {
            self.layer_dialog = Some(LayerPropertiesDialog::new(layer, meta));
        }
    }

    /// Edits the selected layer's name in its row.
    pub(crate) fn start_layer_rename(&mut self) {
        self.finish_opacity();
        let layer = self.tab().editor.selected;
        if let Some(name) = self.tab().editor.document.layer_name(layer) {
            self.layer_card.rename = Some(LayerRename {
                tab: self.active_tab,
                layer,
                text: name.to_owned(),
                started: false,
                cancelled: false,
            });
        }
    }

    /// Ends renaming, keeping a valid new name as one history entry, and gives
    /// the keyboard back to the card.
    pub(crate) fn finish_layer_rename(&mut self, ctx: &egui::Context, confirm: bool) {
        let Some(rename) = self.layer_card.rename.take() else {
            return;
        };
        if confirm
            && rename.tab == self.active_tab
            && is_valid_layer_name(&rename.text)
            && let Some(before) = self.tab().editor.document.layer_meta(rename.layer)
            && before.name != rename.text
        {
            let next = LayerMeta {
                name: rename.text,
                ..before.clone()
            };
            let result = self.tab_mut().editor.set_layer_meta(rename.layer, next);
            if result.is_ok() {
                self.tab_mut()
                    .editor
                    .record_layer_meta(rename.layer, before, "rename-layer");
            }
            self.finish_geometry(result);
        }
        self.focus_layers_card(ctx);
    }

    /// Gives the keyboard to the layers card.
    pub(crate) fn focus_layers_card(&mut self, ctx: &egui::Context) {
        ctx.memory_mut(|memory| memory.request_focus(egui::Id::new(LAYERS_ID)));
        self.layers_clicked = true;
    }

    /// Gives the keyboard back to the canvas.
    pub(crate) fn release_layers_card(&mut self, ctx: &egui::Context) {
        ctx.memory_mut(|memory| memory.surrender_focus(egui::Id::new(LAYERS_ID)));
        self.layers_clicked = false;
    }

    /// A menu item for a layer command, with its global shortcut and the
    /// one it has while the card has focus.
    fn layer_item(
        &mut self,
        ui: &mut egui::Ui,
        command: Command,
        panel: Option<Command>,
        enabled: bool,
    ) -> egui::Response {
        let hints: Vec<String> = [Some(command), panel]
            .into_iter()
            .flatten()
            .map(|command| self.shortcuts.hint(command))
            .filter(|hint| !hint.is_empty())
            .collect();
        let button = self
            .shortcuts
            .button(ui, command)
            .shortcut_text(hints.join(" / "));
        let response = ui.add_enabled(enabled, button);
        if response.clicked() {
            self.execute_command(ui.ctx(), command);
            ui.close();
        }
        response
    }

    /// Every layer command, grouped as the former Layers menu was.
    pub(crate) fn layer_menu_items(&mut self, ui: &mut egui::Ui) {
        use Command::*;
        let count = self.tab().editor.document.layer_count();
        let selected = self.tab().editor.selected;
        let (top, bottom) = (selected + 1 < count, selected > 0);
        let mut items = vec![
            self.layer_item(ui, AddLayer, Some(InsertLayerInPanel), true),
            self.layer_item(ui, DeleteLayer, Some(DeleteLayerInPanel), count > 1),
            self.layer_item(ui, DuplicateLayer, None, true),
            self.layer_item(ui, MergeLayerDown, None, bottom),
            self.layer_item(ui, ImportLayer, None, true),
        ];
        ui.separator();
        let rename_hints: Vec<String> = [
            self.shortcuts.mouse_hint(MouseAction::LayerRename),
            self.shortcuts.hint(RenameLayer),
            self.shortcuts.hint(PanelRename),
        ]
        .into_iter()
        .filter(|hint| !hint.is_empty())
        .collect();
        let rename = egui::Button::new(RenameLayer.label()).shortcut_text(rename_hints.join(" / "));
        let rename = ui.add(rename);
        if rename.clicked() {
            self.execute_command(ui.ctx(), RenameLayer);
            ui.close();
        }
        items.push(rename);
        items.push(self.layer_item(ui, ToggleLayer, Some(PanelToggleLayer), true));
        items.push(self.layer_item(ui, LayerProperties, Some(PanelProperties), true));
        ui.separator();
        for (command, panel, enabled) in [
            (MoveLayerTop, PanelMoveTop, top),
            (MoveLayerUp, PanelMoveUp, top),
            (MoveLayerDown, PanelMoveDown, bottom),
            (MoveLayerBottom, PanelMoveBottom, bottom),
        ] {
            items.push(self.layer_item(ui, command, Some(panel), enabled));
        }
        ui.separator();
        for (command, panel, enabled) in [
            (GoTopLayer, PanelGoTop, top),
            (GoUpLayer, PanelGoUp, top),
            (GoDownLayer, PanelGoDown, bottom),
            (GoBottomLayer, PanelGoBottom, bottom),
        ] {
            items.push(self.layer_item(ui, command, Some(panel), enabled));
        }
        ui.separator();
        items.push(
            ui.menu_button(tr("layer-geometry"), |ui| self.layer_geometry_items(ui))
                .response,
        );
        if std::mem::take(&mut self.layer_card.focus_menu) {
            // Opened from the keyboard: the arrows and Enter go through it.
            items[0].request_focus();
        }
        menu_arrows(ui, &items);
    }

    /// Flip and rotate the selected layer, in the card and the Image menu.
    pub(crate) fn layer_geometry_items(&mut self, ui: &mut egui::Ui) {
        use Command::*;
        for command in [FlipLayerX, FlipLayerY, RotateLayerHalf, RotateZoom] {
            self.shortcut_item(ui, command, true);
        }
    }

    /// The mouse gesture that `row` received, on its name or elsewhere.
    fn row_gesture(&self, row: &egui::Response, name: Rect) -> Option<MouseAction> {
        let mouse = &self.shortcuts.mouse;
        let on_name = row
            .interact_pointer_pos()
            .or_else(|| row.hover_pos())
            .is_some_and(|pos| name.contains(pos));
        on_name
            .then(|| mouse.click(row, Scope::LayerName, false))
            .flatten()
            .or_else(|| mouse.click(row, Scope::LayerRow, true))
            .or_else(|| mouse.click(row, Scope::LayerRow, false))
    }

    /// One layer of the list: a small card with its visibility button,
    /// thumbnail, and name, or the field that renames it. It senses clicks
    /// and drags wherever its buttons don't, and returns where its name is.
    pub(crate) fn layer_card(
        &mut self,
        ui: &mut egui::Ui,
        layer: usize,
        salt: &'static str,
    ) -> (egui::Response, Rect) {
        use tool_icons::{ActionIcon, icon_button};
        let theme = self.settings.theme;
        let selected = self.tab().editor.selected;
        let meta = self.tab().editor.document.layer_meta(layer);
        // A layer that no longer exists leaves an empty card.
        let LayerMeta {
            name,
            visible,
            opacity,
            blend,
        } = meta.unwrap_or_else(|| LayerMeta {
            name: String::new(),
            visible: false,
            opacity: 0,
            blend: BlendMode::default(),
        });
        let mode = i18n::blend_name_logical(blend);
        let thumb = self
            .tab()
            .thumbnails
            .layers
            .get(layer)
            .and_then(|t| t.as_ref())
            .map(|t| (t.id(), t.size_vec2()));
        let active = layer == selected;
        let renaming = salt == "layer_row"
            && self
                .layer_card
                .rename
                .as_ref()
                .is_some_and(|rename| rename.tab == self.active_tab && rename.layer == layer);
        let mut name_rect = Rect::NOTHING;
        let mut rename_done = None;
        let pill = theme.pill_frame(active, 6, egui::Margin::symmetric(5, 3));
        let card = egui::UiBuilder::new()
            .id_salt((salt, layer))
            .sense(egui::Sense::click_and_drag());
        let response = ui
            .scope_builder(card, |ui| {
                pill.show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let eye_icon = if visible {
                            ActionIcon::EyeOpen
                        } else {
                            ActionIcon::EyeClosed
                        };
                        if icon_button(
                            ui,
                            theme,
                            eye_icon,
                            true,
                            false,
                            vec2(20.0, 20.0),
                            tr("layer-visibility"),
                        )
                        .clicked()
                        {
                            self.toggle_layer_visibility(layer);
                        }
                        if let Some((tid, tsz)) = thumb {
                            let aspect = (tsz.x / tsz.y.max(1.0)).clamp(0.5, 1.5);
                            let sz = vec2(22.0 * aspect, 22.0);
                            let (rect, _) = ui.allocate_exact_size(sz, egui::Sense::hover());
                            let p = ui.painter_at(rect);
                            paint_thumbnail(
                                &p,
                                &self.checker,
                                tid,
                                rect,
                                2.0,
                                Some(egui::Stroke::new(0.8_f32, theme.border_color())),
                                10.0,
                            );
                        }
                        if renaming && let Some(rename) = self.layer_card.rename.as_mut() {
                            let id = egui::Id::new(LAYER_RENAME_ID);
                            // Read before the field consumes it.
                            let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
                            let mut output = egui::TextEdit::singleline(&mut rename.text)
                                .id(id)
                                .font(egui::FontId::proportional(12.5))
                                .desired_width(ui.available_width())
                                .margin(egui::Margin::symmetric(3, 1))
                                .show(ui);
                            if !rename.started {
                                rename.started = true;
                                output.response.request_focus();
                                let end = egui::text::CCursor::new(rename.text.chars().count());
                                output.state.cursor.set_char_range(Some(
                                    egui::text::CCursorRange::two(egui::text::CCursor::new(0), end),
                                ));
                                output.state.store(ui.ctx(), id);
                            } else {
                                rename.cancelled |= escape;
                                if output.response.lost_focus() {
                                    rename_done = Some(!rename.cancelled);
                                }
                            }
                            name_rect = output.response.rect;
                            return;
                        }
                        let display = if blend != BlendMode::Normal || opacity < 255 {
                            format!(
                                "{name} ({mode}, {:.0}%)",
                                f32::from(opacity) * 100.0 / 255.0
                            )
                        } else {
                            name
                        };
                        let label_text = RichText::new(i18n::display(&display).into_owned())
                            .size(12.5)
                            .color(if active {
                                theme.pill_active_fg()
                            } else {
                                theme.text_primary()
                            });
                        name_rect = ui
                            .add(
                                egui::Button::new(label_text)
                                    .frame(false)
                                    .truncate()
                                    // Clicks go to the row.
                                    .sense(egui::Sense::hover()),
                            )
                            .on_hover_text(i18n::format("layer-drag-hint", &[&mode]))
                            .rect;
                    });
                });
            })
            .response;
        if let Some(confirm) = rename_done {
            self.finish_layer_rename(ui.ctx(), confirm);
        }
        (response, name_rect)
    }

    pub(crate) fn layers(&mut self, ui: &mut egui::Ui, height: f32) {
        use tool_icons::{ActionIcon, icon_button};
        let theme = self.settings.theme;
        let mut add_layer = false;
        let list_max = (height - 135.0).max(48.0);
        let mut move_pair: Option<(usize, usize)> = None;
        let mut double_clicked_layer = None;
        let mut action_cmd: Option<Command> = None;
        let mut open_props: Option<usize> = None;
        let mut rename_layer = None;
        let mut menu_at: Option<(Option<usize>, egui::Pos2)> = None;
        let mut more_at = None;
        let focus_id = egui::Id::new(LAYERS_ID);
        let card_focused = self.layers_clicked && ui.memory(|memory| memory.has_focus(focus_id));
        let count = self.tab().editor.document.layer_count();
        if self
            .layer_card
            .rename
            .as_ref()
            .is_some_and(|rename| rename.tab != self.active_tab || rename.layer >= count)
        {
            self.layer_card.rename = None;
        }

        let keyboard_hint = i18n::format(
            "layers-keyboard-hint",
            &[&self.shortcuts.hint(Command::PanelRelease)],
        );
        let pinned = self.dock.pinned;
        let mut request = None;
        let card = self.settings.theme.glass_card(
            ui,
            tr("layers"),
            |ui| {
                request = dock::header_buttons(ui, theme, pinned);
                let more = icon_button(
                    ui,
                    theme,
                    ActionIcon::More,
                    true,
                    false,
                    vec2(20.0, 20.0),
                    tr("layer-commands"),
                );
                if more.clicked() {
                    more_at = Some(more.rect.left_bottom());
                }
                if icon_button(
                    ui,
                    theme,
                    ActionIcon::NewLayer,
                    true,
                    false,
                    vec2(20.0, 20.0),
                    tr("add-layer"),
                )
                .clicked()
                {
                    add_layer = true;
                }
                if card_focused {
                    ui.label(
                        RichText::new(tr("layers-keyboard"))
                            .size(10.5)
                            .color(theme.accent()),
                    )
                    .on_hover_text(keyboard_hint);
                }
            },
            |ui| {
                let selected = self.tab().editor.selected;
                let Some(meta) = self.tab().editor.document.layer_meta(selected) else {
                    return;
                };
                let mut blend = meta.blend;
                ui.horizontal(|ui| {
                    let blend_width = 96.0;
                    if blend_mode_combo(
                        ui,
                        egui::ComboBox::from_id_salt("layer_blend_mode").width(blend_width),
                        &mut blend,
                    ) {
                        self.finish_opacity();
                        let mut next = meta.clone();
                        next.blend = blend;
                        let result = self.tab_mut().editor.set_layer_meta(selected, next);
                        if result.is_ok() {
                            self.tab_mut().editor.record_layer_meta(
                                selected,
                                meta.clone(),
                                "blend-mode",
                            );
                        }
                        self.finish_geometry(result);
                    }

                    let mut opacity = meta.opacity;
                    ui.spacing_mut().slider_width = (ui.available_width()
                        - blend_width
                        - 46.0
                        - ui.spacing().item_spacing.x * 2.0)
                        .clamp(36.0, 78.0);
                    let response = ui
                        .add(opacity_slider(&mut opacity))
                        .on_hover_text(tr("layer-opacity"));
                    if response.changed() {
                        let meta_before = meta.clone();
                        let tab = self.tab_mut();
                        tab.opacity_edit.get_or_insert((selected, meta_before));
                        let result = tab.editor.set_properties(
                            selected,
                            LayerProps {
                                visible: meta.visible,
                                opacity,
                            },
                        );
                        if !ui.input(|input| input.pointer.primary_down()) {
                            self.finish_opacity();
                        }
                        self.report(result, "");
                    }
                });

                let count = self.tab().editor.document.layer_count();
                // A drag ends if the list it started in changes under it.
                self.layer_drag = self
                    .layer_drag
                    .filter(|drag| drag.tab == self.active_tab && drag.count == count);
                let drag = self.layer_drag;
                egui::ScrollArea::vertical()
                    .id_salt("layers")
                    .max_height(list_max)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        let spacing = ui.spacing().item_spacing.y;
                        let list_top = ui.cursor().top();
                        // Top first. A dragged layer leaves a gap where it
                        // would land.
                        let mut places: Vec<Option<usize>> = (0..count).rev().map(Some).collect();
                        let floating = drag.map(|drag| {
                            let pointer = ui.input(|input| input.pointer.latest_pos());
                            let place = drag.place(pointer, list_top, spacing, ui.clip_rect());
                            places.remove(count - 1 - drag.layer);
                            places.insert(place.index, None);
                            (drag, place)
                        });
                        let selected = self.tab().editor.selected;
                        for place in places {
                            let Some(layer) = place else {
                                let height = drag.map_or(0.0, |drag| drag.height);
                                ui.allocate_space(vec2(ui.available_width(), height));
                                continue;
                            };
                            let (row, name) = self.layer_card(ui, layer, "layer_row");
                            if layer == selected {
                                self.layer_card.selected_row = Some(row.rect);
                            }
                            match self.row_gesture(&row, name) {
                                Some(MouseAction::LayerProperties) => {
                                    double_clicked_layer = Some(layer);
                                }
                                Some(MouseAction::LayerRename) => rename_layer = Some(layer),
                                Some(MouseAction::LayerMenu) => {
                                    let at =
                                        row.interact_pointer_pos().unwrap_or(row.rect.center());
                                    menu_at = Some((Some(layer), at));
                                }
                                _ if row.clicked() => {
                                    self.select_layer(layer);
                                }
                                _ => {}
                            }
                            if row.drag_started_by(PointerButton::Primary)
                                && let Some(pressed) =
                                    ui.input(|input| input.pointer.press_origin())
                            {
                                self.layer_drag = Some(LayerDrag {
                                    tab: self.active_tab,
                                    count,
                                    layer,
                                    grab: pressed.y - row.rect.top(),
                                    height: row.rect.height(),
                                });
                                ui.ctx().request_repaint();
                            }
                        }
                        // The dragged card follows the pointer, above the others.
                        if let Some((drag, place)) = floating {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                            let rect = Rect::from_min_size(
                                pos2(ui.min_rect().left(), place.top),
                                vec2(ui.available_width(), drag.height),
                            );
                            let theme = self.settings.theme;
                            let shadow = egui::Shadow {
                                offset: [0, 3],
                                blur: 10,
                                spread: 0,
                                color: Color32::from_black_alpha(70),
                            };
                            ui.painter().add(shadow.as_shape(rect, 6));
                            ui.painter().rect_filled(
                                rect,
                                6,
                                crate::glass::Material::of(theme)
                                    .fill(crate::glass::CHROME_OPACITY),
                            );
                            let mut above = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                            self.layer_card(&mut above, drag.layer, "dragged_layer");
                            paint_drag_outline(ui.painter(), rect, theme.text_muted());
                            // A long list scrolls along.
                            ui.scroll_to_rect(rect, None);
                            let (released, down) = ui.input(|input| {
                                (
                                    input.pointer.primary_released(),
                                    input.pointer.primary_down(),
                                )
                            });
                            if released || !down {
                                // A release this frame drops the card; one
                                // that went unseen cancels the drag.
                                let (from, to) = (drag.layer, count - 1 - place.index);
                                move_pair = (released && from != to).then_some((from, to));
                                self.layer_drag = None;
                                ui.ctx().request_repaint();
                            }
                        }
                    });

                ui.separator();
                let count = self.tab().editor.document.layer_count();
                let selected = self.tab().editor.selected;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let sz = vec2(24.0, 24.0);
                    if icon_button(
                        ui,
                        theme,
                        ActionIcon::NewLayer,
                        true,
                        false,
                        sz,
                        tr("add-layer"),
                    )
                    .clicked()
                    {
                        action_cmd = Some(Command::AddLayer);
                    }
                    if icon_button(
                        ui,
                        theme,
                        ActionIcon::Duplicate,
                        true,
                        false,
                        sz,
                        tr("duplicate-layer"),
                    )
                    .clicked()
                    {
                        action_cmd = Some(Command::DuplicateLayer);
                    }
                    if icon_button(
                        ui,
                        theme,
                        ActionIcon::Trash,
                        count > 1,
                        false,
                        sz,
                        tr("delete-layer"),
                    )
                    .clicked()
                    {
                        action_cmd = Some(Command::DeleteLayer);
                    }
                    if icon_button(
                        ui,
                        theme,
                        ActionIcon::MergeDown,
                        selected > 0,
                        false,
                        sz,
                        tr("merge-layer-down"),
                    )
                    .clicked()
                    {
                        action_cmd = Some(Command::MergeLayerDown);
                    }
                    for (icon, scope, enabled, label) in [
                        (
                            ActionIcon::ArrowUp,
                            Scope::LayerUpButton,
                            selected + 1 < count,
                            tr("layer-up"),
                        ),
                        (
                            ActionIcon::ArrowDown,
                            Scope::LayerDownButton,
                            selected > 0,
                            tr("layer-down"),
                        ),
                    ] {
                        let response = icon_button(ui, theme, icon, enabled, false, sz, label);
                        if let Some(command) =
                            match self.shortcuts.mouse.click(&response, scope, false) {
                                Some(MouseAction::LayerUp) => Some(Command::MoveLayerUp),
                                Some(MouseAction::LayerTop) => Some(Command::MoveLayerTop),
                                Some(MouseAction::LayerDown) => Some(Command::MoveLayerDown),
                                Some(MouseAction::LayerBottom) => Some(Command::MoveLayerBottom),
                                _ => None,
                            }
                        {
                            action_cmd = Some(command);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(
                            ui,
                            theme,
                            ActionIcon::Gear,
                            true,
                            false,
                            sz,
                            tr("layer-properties"),
                        )
                        .clicked()
                        {
                            open_props = Some(selected);
                        }
                        let geometry = icon_button(
                            ui,
                            theme,
                            ActionIcon::LayerGeometry,
                            true,
                            false,
                            sz,
                            tr("layer-geometry"),
                        );
                        egui::Popup::menu(&geometry)
                            .align(egui::RectAlign::BOTTOM_END)
                            .show(|ui| self.layer_geometry_items(ui));
                    });
                });
            },
        );

        self.dock.apply(request);
        if request.is_some() && self.dock.open.is_none() {
            self.release_dock_focus(ui.ctx());
        }
        let focus = ui.interact(card.rect, focus_id, egui::Sense::focusable_noninteractive());
        if focus.has_focus() {
            // Arrows and Escape are the card's shortcuts, not focus moves.
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    focus_id,
                    egui::EventFilter {
                        tab: false,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
        }
        if card_focused {
            ui.painter().rect_stroke(
                card.rect,
                CARD_CORNER_RADIUS,
                egui::Stroke::new(2.0_f32, theme.accent()),
                egui::StrokeKind::Inside,
            );
        }
        let click = ui.input(|input| {
            input
                .pointer
                .interact_pos()
                .filter(|_| input.pointer.button_clicked(PointerButton::Primary))
        });
        if !self.has_modal_open()
            && !egui::Popup::is_any_open(ui.ctx())
            && click.is_some_and(|pos| {
                card.rect.contains(pos) && ui.ctx().layer_id_at(pos) == Some(ui.layer_id())
            })
            && ui
                .memory(|memory| memory.focused())
                .is_none_or(|id| egui::TextEdit::load_state(ui.ctx(), id).is_none())
        {
            focus.request_focus();
            self.layers_clicked = true;
        } else if !focus.has_focus() {
            self.layers_clicked = false;
        }

        let menu_id = egui::Id::new(LAYER_MENU_ID);
        if std::mem::take(&mut self.layer_card.open_menu) {
            let at = self
                .layer_card
                .selected_row
                .map_or(card.rect.center(), |row| row.left_bottom());
            menu_at = Some((None, at));
            self.layer_card.focus_menu = true;
        }
        if let Some(at) = more_at {
            menu_at = Some((None, at));
        }
        if let Some((layer, at)) = menu_at {
            if let Some(layer) = layer {
                self.select_layer(layer);
            }
            self.layer_card.menu_at = at;
            egui::Popup::open_id(ui.ctx(), menu_id);
        }
        egui::Popup::new(
            menu_id,
            ui.ctx().clone(),
            self.layer_card.menu_at,
            ui.layer_id(),
        )
        .kind(egui::PopupKind::Menu)
        .layout(egui::Layout::top_down_justified(Align::Min))
        .style(egui::containers::menu::menu_style)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .open_memory(None)
        .show(|ui| self.layer_menu_items(ui));

        if let Some(layer) = rename_layer {
            self.select_layer(layer);
            self.start_layer_rename();
        } else if add_layer {
            self.execute_command(ui.ctx(), Command::AddLayer);
        } else if let Some(cmd) = action_cmd {
            self.execute_command(ui.ctx(), cmd);
        } else if let Some(layer) = open_props {
            self.open_layer_properties(layer);
        } else if let Some((from, to)) = move_pair {
            self.commit_active_session();
            let result = self.tab_mut().editor.move_layer(from, to, "reorder-layer");
            self.finish_geometry(result);
        } else if let Some(layer) = double_clicked_layer {
            self.open_layer_properties(layer);
        }
    }
}

impl LayerDrag {
    /// Follows the pointer down a list starting at `list_top`. Beside the list,
    /// or without a pointer, the card goes back to where it came from.
    pub(crate) fn place(
        self,
        pointer: Option<egui::Pos2>,
        list_top: f32,
        spacing: f32,
        list: Rect,
    ) -> LayerPlace {
        let step = self.height + spacing;
        let last = (self.count - 1) as f32 * step;
        let origin = self.count - 1 - self.layer;
        match pointer.filter(|pointer| list.x_range().contains(pointer.x)) {
            Some(pointer) => {
                let top = (pointer.y - self.grab - list_top).clamp(0.0, last);
                LayerPlace {
                    top: list_top + top,
                    index: ((top / step).round() as usize).min(self.count - 1),
                }
            }
            None => LayerPlace {
                top: list_top + origin as f32 * step,
                index: origin,
            },
        }
    }
}

/// Moves the focus between the enabled `items` of a menu with the vertical
/// arrows, which would otherwise leave the menu for the nearest widget.
fn menu_arrows(ui: &egui::Ui, items: &[egui::Response]) {
    let Some(current) = items.iter().position(egui::Response::has_focus) else {
        return;
    };
    let id = items[current].id;
    ui.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            id,
            egui::EventFilter {
                vertical_arrows: true,
                ..Default::default()
            },
        );
    });
    let step = ui.input(|input| {
        if input.key_pressed(egui::Key::ArrowDown) {
            1
        } else if input.key_pressed(egui::Key::ArrowUp) {
            items.len() - 1
        } else {
            0
        }
    });
    if step == 0 {
        return;
    }
    let next = (1..items.len())
        .map(|offset| (current + offset * step) % items.len())
        .find(|&index| items[index].enabled());
    if let Some(next) = next {
        items[next].request_focus();
    }
}
