use eframe::egui;
use openpaintr_core::{LayerMeta, LayerProps, is_valid_layer_name};

use super::{LayerRename, menu_arrows};
use crate::{
    App, LAYERS_ID, dialogs::LayerPropertiesDialog, i18n::text as tr, mouse_shortcuts::MouseAction,
    panels::dock, shortcuts::Command,
};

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
            let mut dialog = LayerPropertiesDialog::new(layer, meta);
            dialog.tab = self.active_tab;
            self.layer_dialog = Some(dialog);
        }
    }

    /// Edits the selected layer's name in its row.
    pub(crate) fn start_layer_rename(&mut self) {
        self.finish_opacity();
        self.dock.show(dock::DockMode::Layers);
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
}
