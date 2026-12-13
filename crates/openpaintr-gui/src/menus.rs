use super::file_actions::display_name;
use super::history_budget::HistoryMemory;
use super::i18n::text as tr;
use super::shortcuts::Command;
use super::view::Unit;
use super::workspace::Action;
use super::{APP_NAME, App, i18n, tool_icons, window_chrome};
use eframe::egui;
use eframe::egui::{Align, RichText};

impl App {
    pub(super) fn file_menu(&mut self, ui: &mut egui::Ui) {
        use Command::*;
        self.shortcut_item(ui, New, true);
        self.shortcut_item(ui, Open, true);
        ui.menu_button(tr("open-recent"), |ui| {
            let entries = self.recent.entries.clone();
            if entries.is_empty() {
                ui.weak(tr("no-recent"));
            } else {
                for path in entries {
                    let label = display_name(&path);
                    if ui
                        .button(&label)
                        .on_hover_text(path.display().to_string())
                        .clicked()
                    {
                        self.open_path(ui.ctx(), path);
                        ui.close();
                    }
                }
            }
            ui.separator();
            if ui
                .add_enabled(
                    !self.recent.entries.is_empty(),
                    egui::Button::new(tr("clear-recent")),
                )
                .clicked()
            {
                self.recent.clear();
                ui.close();
            }
        });
        ui.separator();
        self.shortcut_item(ui, Save, true);
        self.shortcut_item(ui, SaveAs, true);
        self.shortcut_item(ui, Export, true);
        ui.separator();
        if self.printing_available() {
            self.shortcut_item(ui, Print, true);
            ui.separator();
        }
        self.shortcut_item(ui, Close, true);
        self.shortcut_item(ui, CloseAll, true);
        ui.separator();
        self.shortcut_item(ui, Exit, true);
    }

    pub(super) fn set_history_memory(&mut self, choice: HistoryMemory) {
        self.settings.history_memory = choice;
        self.history_budget = choice.budget();
    }

    pub(super) fn save_settings(&mut self) {
        self.clear_notice();
        let error = self.locale.with(|| {
            self.settings
                .save()
                .err()
                .map(|error| i18n::format("settings-save-error", &[&error]))
        });
        if let Some(message) = error {
            self.show_error(message);
        }
    }

    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        if self.file_io.is_some() {
            ui.disable();
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let display_theme = self.active_appearance().theme;
            let previous = self.settings.theme;
            let requests =
                window_chrome::controls(ui, &mut self.settings, display_theme, self.fullscreen);
            if self.settings.theme != previous {
                if let Some(preferences) = &mut self.preferences {
                    preferences.settings.set_theme(self.settings.theme);
                }
                self.save_settings();
            }
            if requests.exit_fullscreen {
                self.fullscreen = false;
            }
            if requests.close {
                self.request(ui.ctx(), Action::Close);
            }
            if requests.preferences {
                self.execute_command(ui.ctx(), Command::Preferences);
            }
            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                let menus_width = ui.available_width() - 24.0;
                egui::ScrollArea::horizontal()
                    .id_salt("main_menu_scroll")
                    .max_width(menus_width)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| self.main_menus(ui));
                window_chrome::drag_space(ui, self.fullscreen);
            });
        });
    }

    pub(super) fn main_menus(&mut self, ui: &mut egui::Ui) {
        let appearance = self.active_appearance();
        egui::MenuBar::new()
            .style(egui::style::StyleModifier::new(move |style| {
                appearance.style_menu_bar(style);
            }))
            .config(egui::containers::menu::MenuConfig::new().style(
                egui::style::StyleModifier::new(move |style| {
                    appearance.style_menu_popup(style);
                }),
            ))
            .ui(ui, |ui| {
                tool_icons::paint_logo(ui);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(APP_NAME)
                        .strong()
                        .color(appearance.theme.text_primary())
                        .size(13.5),
                );
                window_chrome::divider(ui, appearance.theme);
                ui.menu_button(tr("file"), |ui| self.file_menu(ui));
                self.phase2_menus(ui);
                ui.menu_button(tr("help"), |ui| {
                    self.shortcut_item(ui, Command::Documentation, true);
                    self.shortcut_item(ui, Command::ReportProblem, true);
                    self.shortcut_item(ui, Command::ProjectPage, true);
                    ui.separator();
                    self.shortcut_item(ui, Command::About, true);
                });
                window_chrome::drag_space(ui, self.fullscreen);
            });
    }
}

pub fn menu_check_item(ui: &mut egui::Ui, checked: bool, label: &str, hint: &str) -> bool {
    let prefix = if checked { "✓ " } else { "    " };
    let button = if hint.is_empty() {
        egui::Button::new(format!("{prefix}{label}"))
    } else {
        egui::Button::new(format!("{prefix}{label}")).shortcut_text(hint)
    };
    if ui.add(button).clicked() {
        ui.close();
        true
    } else {
        false
    }
}

impl App {
    pub fn phase2_menus(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(tr("edit"), |ui| self.edit_menu(ui));
        ui.menu_button(tr("view"), |ui| self.view_menu(ui));
        ui.menu_button(tr("image"), |ui| self.image_menu(ui));
        ui.menu_button(tr("adjustments"), |ui| {
            self.operation_menu(ui, super::operations::OperationKind::Adjustment);
        });
        ui.menu_button(tr("effects"), |ui| {
            self.operation_menu(ui, super::operations::OperationKind::Effect);
        });
    }

    pub fn shortcut_item(&mut self, ui: &mut egui::Ui, command: Command, enabled: bool) {
        if ui
            .add_enabled(enabled, self.shortcuts.button(ui, command))
            .clicked()
        {
            self.execute_command(ui.ctx(), command);
            ui.close();
        }
    }

    pub(super) fn edit_menu(&mut self, ui: &mut egui::Ui) {
        use Command::*;
        self.shortcut_item(ui, Undo, self.tab().editor.has_edits());
        self.shortcut_item(ui, Redo, self.tab().editor.can_redo());
        ui.separator();
        for command in [Cut, Copy, CopyComposite, Paste, PasteLayer, PasteImage] {
            self.shortcut_item(ui, command, true);
        }
        ui.separator();
        let selected = self.tab().editor.selection.is_some();
        self.shortcut_item(ui, CopyMask, selected);
        ui.add_enabled_ui(self.clipboard.mask.is_some(), |ui| {
            ui.menu_button(tr("paste-mask"), |ui| {
                self.shortcut_item(ui, PasteMask, true);
                for mode in super::selection::Combine::ALL.into_iter().skip(1) {
                    if ui.button(tr(mode.label_key())).clicked() {
                        self.paste_mask(mode);
                        ui.close();
                    }
                }
            });
        });
        // The selection's commands, as in Paint.NET's Edit menu.
        ui.separator();
        self.shortcut_item(ui, SelectAll, true);
        self.shortcut_item(ui, Deselect, selected);
        self.shortcut_item(ui, Invert, true);
        ui.separator();
        self.shortcut_item(ui, Fill, selected);
        self.shortcut_item(ui, Erase, selected);
        ui.separator();
        self.shortcut_item(ui, MoveMask, selected);
        self.shortcut_item(ui, MovePixels, true);
    }

    pub(super) fn view_menu(&mut self, ui: &mut egui::Ui) {
        use Command::*;
        let has_selection = self.tab().editor.selection.is_some();
        for command in [ZoomIn, ZoomOut, Fit, FitSelection, ActualSize, Zoom, Pan] {
            self.shortcut_item(ui, command, command != FitSelection || has_selection);
        }
        ui.separator();
        for (command, enabled) in [
            (Fullscreen, self.fullscreen),
            (Grid, self.tab().view.grid),
            (Rulers, self.tab().view.rulers),
            (ToggleTools, self.tool_rail_open),
            (
                ToggleHistory,
                self.dock.open == Some(crate::panels::dock::DockMode::History),
            ),
        ] {
            let hint = self.shortcuts.hint(command);
            if menu_check_item(ui, enabled, command.label(), &hint) {
                self.execute_command(ui.ctx(), command);
            }
        }
        // Opens the Layers panel and gives it the keyboard.
        self.shortcut_item(ui, FocusLayers, true);
        ui.separator();
        for unit in [Unit::Pixels, Unit::Inches, Unit::Centimeters] {
            let selected = self.tab().view.unit == unit;
            if menu_check_item(ui, selected, unit.label(), "") {
                self.tab_mut().view.unit = unit;
            }
        }
    }

    pub(super) fn image_menu(&mut self, ui: &mut egui::Ui) {
        use Command::*;
        self.shortcut_item(ui, Crop, self.tab().editor.selection.is_some());
        for command in [
            Resize, CanvasSize, FlipImageX, FlipImageY, RotateCw, RotateCcw, RotateHalf,
        ] {
            self.shortcut_item(ui, command, true);
        }
        ui.separator();
        ui.menu_button(tr("layer"), |ui| self.layer_geometry_items(ui));
        ui.separator();
        self.shortcut_item(ui, Flatten, true);
        ui.separator();
        self.shortcut_item(ui, ColorProfile, true);
    }
}
