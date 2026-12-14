use std::{fs, io};

use eframe::egui;

use super::{Command, Shortcuts, binding_editor_row, profiles::Profiles, resolve::Chord};
use crate::{
    dialog_chrome::{Button, Chrome},
    dialogs::{escaped, modal},
    i18n::{self, text as tr},
    mouse_shortcuts,
    plugin_text::PluginTexts,
};

pub struct ShortcutDialog {
    draft: Profiles,
    name: String,
    problem: Option<String>,
    mouse_tab: bool,
}

impl ShortcutDialog {
    /// Merges late actions (such as plugins that finished loading while the
    /// dialog was open) into the live draft so saving does not drop them.
    pub fn register_actions(&mut self, actions: impl IntoIterator<Item = super::OperationAction>) {
        self.draft.register_late_actions(actions);
    }

    #[cfg(test)]
    pub(crate) fn has_operation(&self, action_id: &str) -> bool {
        self.draft
            .operations
            .iter()
            .any(|action| action.id == action_id)
    }

    #[cfg(test)]
    pub(crate) fn set_active_binding(&mut self, action_id: &str, bindings: Vec<String>) {
        let active = self.draft.active.clone();
        self.draft
            .profiles
            .get_mut(&active)
            .expect("active profile")
            .bindings
            .insert(action_id.to_owned(), bindings);
    }

    #[cfg(test)]
    pub(crate) fn active_binding(&self, action_id: &str) -> Option<&[String]> {
        self.draft
            .profiles
            .get(&self.draft.active)
            .and_then(|profile| profile.bindings.get(action_id))
            .map(Vec::as_slice)
    }

    #[cfg(test)]
    pub(super) fn into_draft(self) -> Profiles {
        self.draft
    }
}

impl Shortcuts {
    pub fn dialog(&self) -> ShortcutDialog {
        ShortcutDialog {
            draft: self.config.clone(),
            name: String::new(),
            problem: self.storage_error.clone(),
            mouse_tab: false,
        }
    }

    pub fn settings(
        &mut self,
        ctx: &egui::Context,
        dialog: &mut ShortcutDialog,
        plugin_texts: &PluginTexts,
    ) -> bool {
        let response = modal(ctx, "configure_shortcuts").show(ctx, |ui| {
            let width = (ctx.content_rect().width() - 36.0).clamp(320.0, 560.0);
            ui.set_width(width);
            let chrome = Chrome::new(ui, "configure_shortcuts", width);
            let close = chrome.header(ui, tr("shortcuts"));
            if let Some(path) = &self.path {
                ui.weak(path.display().to_string());
            }
            ui.horizontal(|ui| {
                ui.label(tr("active-profile"));
                egui::ComboBox::from_id_salt("shortcut_profile")
                    .selected_text(&dialog.draft.active)
                    .show_ui(ui, |ui| {
                        for name in dialog.draft.profiles.keys() {
                            ui.selectable_value(&mut dialog.draft.active, name.clone(), name);
                        }
                    });
                ui.separator();
                ui.selectable_value(&mut dialog.mouse_tab, false, tr("keyboard"));
                ui.selectable_value(&mut dialog.mouse_tab, true, tr("mouse"));
            });
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut dialog.name).hint_text(tr("new-profile-name")),
                );
                let name = dialog.name.trim();
                if ui
                    .add_enabled(
                        !name.is_empty() && !dialog.draft.profiles.contains_key(name),
                        egui::Button::new(tr("duplicate-profile")),
                    )
                    .clicked()
                {
                    dialog.draft.profiles.insert(
                        name.into(),
                        dialog.draft.profiles[&dialog.draft.active].clone(),
                    );
                    dialog.draft.active = name.into();
                    dialog.name.clear();
                }
            });
            if dialog.mouse_tab {
                ui.label(tr("mouse-bindings-help"));
            } else {
                ui.label(tr("key-bindings-help"));
            }
            let profile = dialog
                .draft
                .profiles
                .get_mut(&dialog.draft.active)
                .expect("active profile");
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 250.0).max(140.0))
                .show(ui, |ui| {
                    ui.push_id(&dialog.draft.active, |ui| {
                        egui::Grid::new("shortcut_commands")
                            .num_columns(3)
                            .striped(true)
                            .show(ui, |ui| {
                                if dialog.mouse_tab {
                                    mouse_shortcuts::settings_rows(
                                        ui,
                                        &mut profile.bindings,
                                        profile.base,
                                    );
                                } else {
                                    for &action in Command::ALL {
                                        let values = profile
                                            .bindings
                                            .get_mut(action.id())
                                            .expect("registered action");
                                        binding_editor_row(
                                            ui,
                                            action.label(),
                                            action.id(),
                                            175.0,
                                            values,
                                            action.defaults(profile.base),
                                        );
                                    }
                                    for action in dialog.draft.operations.iter() {
                                        let values = profile
                                            .bindings
                                            .get_mut(&action.id)
                                            .expect("registered operation");
                                        let defaults: Vec<&str> = action
                                            .defaults(profile.base)
                                            .iter()
                                            .map(String::as_str)
                                            .collect();
                                        binding_editor_row(
                                            ui,
                                            plugin_texts
                                                .text(action.operation.as_str(), &action.label_key),
                                            &action.id,
                                            175.0,
                                            values,
                                            &defaults,
                                        );
                                    }
                                }
                            });
                    });
                });
            if let Some(problem) = &dialog.problem {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    i18n::display(problem).into_owned(),
                );
            }
            let clicked = chrome.footer(
                ui,
                |_| {},
                &[
                    Button::new(tr("cancel")),
                    Button::primary(tr("save-profiles")),
                ],
            );
            chrome.end(ui);
            (clicked == Some(1), close || clicked == Some(0))
        });
        if response.inner.0 {
            match self.save_draft_with_texts(dialog.draft.clone(), Some(plugin_texts)) {
                Ok(()) => return true,
                Err(error) => dialog.problem = Some(error),
            }
        }
        response.inner.1 || escaped(&response)
    }

    #[cfg(test)]
    pub(crate) fn save_dialog_with_texts(
        &mut self,
        dialog: &ShortcutDialog,
        plugin_texts: &PluginTexts,
    ) -> Result<(), String> {
        self.save_draft_with_texts(dialog.draft.clone(), Some(plugin_texts))
    }

    #[cfg(test)]
    pub(super) fn save_draft(&mut self, config: Profiles) -> Result<(), String> {
        self.save_draft_with_texts(config, None)
    }

    pub(super) fn save_draft_with_texts(
        &mut self,
        mut config: Profiles,
        plugin_texts: Option<&PluginTexts>,
    ) -> Result<(), String> {
        let operations = config.operations.clone();
        for profile in config.profiles.values_mut() {
            let ids = Command::ALL
                .iter()
                .map(|action| action.id())
                .chain(operations.iter().map(|action| action.id.as_str()));
            for id in ids {
                let values = profile.bindings.get_mut(id).expect("known action");
                values.retain(|value| !value.trim().is_empty());
                for value in values {
                    if let Some(chord) = Chord::parse(value) {
                        *value = chord.label();
                    }
                }
            }
            mouse_shortcuts::clean_empty(&mut profile.bindings);
        }
        config.validate_all_with(plugin_texts)?;
        let (bindings, operation_bindings, mouse) = config.compile_active_with(plugin_texts)?;
        let path = self
            .path
            .as_ref()
            .ok_or_else(|| tr("settings-dir-unavailable").to_owned())?;
        // A corrupt or newer file is kept for recovery rather than overwritten.
        let replace = match fs::metadata(path) {
            Ok(_) => {
                let startup: std::sync::Arc<[super::OperationAction]> = operations
                    .iter()
                    .filter(|action| !config.late_actions.contains(&action.id))
                    .cloned()
                    .collect();
                Profiles::read_with(path, startup)
                    .map_err(|error| i18n::format_logical("shortcuts-kept", &[&error]))?;
                true
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.to_string()),
        };
        config
            .persisted()
            .write(path, replace)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        self.config = config;
        self.bindings = bindings;
        self.operation_bindings = operation_bindings;
        self.mouse = mouse;
        self.storage_error = None;
        self.last_cycle = None;
        Ok(())
    }
}
