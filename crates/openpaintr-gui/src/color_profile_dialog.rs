//! The **Image → Color Profile…** dialog: assigns a profile to the document or
//! converts its pixels to one.

use std::path::Path;

use eframe::egui;
use openpaintr_core::BuiltinProfile;
use openpaintr_engine::files::read_profile;

use super::App;
use super::dialog_chrome::{Button, Chrome};
use super::dialogs::{escaped, modal};
use super::file_actions::filter_patterns;
use super::file_dialog::{Purpose, Request};
use super::i18n::text as tr;

/// The profile the dialog offers to use.
#[derive(Clone, PartialEq, Eq)]
pub enum ProfileChoice {
    Builtin(BuiltinProfile),
    /// A profile read from a file, with the file's name.
    File {
        name: String,
        bytes: Vec<u8>,
    },
}

impl ProfileChoice {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Builtin(profile) => profile.bytes(),
            Self::File { bytes, .. } => bytes,
        }
    }
}

pub struct ColorProfileDialog {
    pub(super) tab: usize,
    /// Convert the pixels (true) or only assign the profile (false).
    pub(super) convert: bool,
    pub(super) choice: ProfileChoice,
    pub(super) black_point_compensation: bool,
}

impl ColorProfileDialog {
    pub(super) fn new(tab: usize) -> Self {
        Self {
            tab,
            convert: false,
            choice: ProfileChoice::Builtin(BuiltinProfile::Srgb),
            black_point_compensation: true,
        }
    }
}

impl App {
    /// The dialog's request for a profile file.
    fn profile_request() -> Request {
        Request {
            title: tr("load-file").to_owned(),
            filters: vec![(
                tr("color-profile-file-filter").to_owned(),
                filter_patterns(&["icc", "icm"]),
            )],
            save_name: None,
        }
    }

    pub(super) fn load_profile(&mut self, path: &Path) {
        match read_profile(path) {
            Ok(bytes) => {
                let name = path
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
                if let Some(dialog) = &mut self.color_profile_dialog {
                    dialog.choice = ProfileChoice::File { name, bytes };
                }
            }
            Err(error) => self.report(Err(error), ""),
        }
    }

    pub fn color_profile_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.color_profile_dialog.take() else {
            return;
        };
        if self.tabs.get(dialog.tab).is_none() {
            return;
        }
        let current = {
            let metadata = self.tabs[dialog.tab].editor.document.metadata();
            metadata
                .profile_name()
                .unwrap_or_else(|| tr("color-profile-none").to_owned())
        };
        let mut load = false;
        let response = modal(ctx, "color-profile").show(ctx, |ui| {
            let chrome = Chrome::with_width_salt(ui, "color-profile", 0, 360.0);
            let close = chrome.header(ui, tr("color-profile-title"));
            ui.label(format!("{}: {current}", tr("color-profile-current")));
            ui.add_space(6.0);
            ui.radio_value(&mut dialog.convert, false, tr("color-profile-assign"));
            ui.radio_value(&mut dialog.convert, true, tr("color-profile-convert"));
            ui.add_space(6.0);
            for profile in BuiltinProfile::ALL {
                ui.selectable_value(
                    &mut dialog.choice,
                    ProfileChoice::Builtin(profile),
                    tr(profile.label_key()),
                );
            }
            if let ProfileChoice::File { name, .. } = &dialog.choice {
                let _ = ui.selectable_label(true, name);
            }
            if ui.button(tr("color-profile-load")).clicked() {
                load = true;
            }
            if dialog.convert {
                ui.checkbox(
                    &mut dialog.black_point_compensation,
                    tr("color-profile-black-point"),
                );
            }
            let clicked = chrome.footer(
                ui,
                |_| {},
                &[Button::new(tr("cancel")), Button::primary(tr("apply"))],
            );
            chrome.end(ui);
            (clicked == Some(1), close || clicked == Some(0))
        });
        if response.inner.0 {
            self.switch_tab(dialog.tab);
            self.finish_opacity();
            self.commit_active_session();
            let bytes = dialog.choice.bytes();
            let editor = &mut self.tab_mut().editor;
            let result = if dialog.convert {
                editor.convert_profile(bytes, dialog.black_point_compensation)
            } else {
                editor.assign_profile(bytes)
            };
            self.report(result.map(drop), "");
        } else if !response.inner.1 && !escaped(&response) {
            self.color_profile_dialog = Some(dialog);
            if load {
                self.ask_for_file(ctx, Purpose::LoadProfile, Self::profile_request());
            }
        }
    }
}
