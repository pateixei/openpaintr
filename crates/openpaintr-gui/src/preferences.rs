//! The Preferences dialog, opened from the gear in the title bar: the
//! application's settings in sections, applied together with OK.

use eframe::egui::{self, vec2};

use super::app_settings::{AaMode, GlobalSettings, PasteResizeBehavior, TextStyle};
use super::dialog_chrome::{Button, Chrome};
use super::dialogs::{escaped, modal};
use super::history_budget::HistoryMemory;
use super::i18n::{self, Locale, text as tr};
use super::renderer::RendererChoice;
use super::shortcuts::Command;
use super::theme::Theme;
use super::{App, dialogs::format_bytes, text_tool::FontCatalog};

/// The sections, in the order of the list at the left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Section {
    #[default]
    General,
    Appearance,
    Canvas,
    Performance,
    Shortcuts,
}

impl Section {
    const ALL: [Self; 5] = [
        Self::General,
        Self::Appearance,
        Self::Canvas,
        Self::Performance,
        Self::Shortcuts,
    ];

    fn label_key(self) -> &'static str {
        match self {
            Self::General => "preferences-general",
            Self::Appearance => "preferences-appearance",
            Self::Canvas => "preferences-canvas",
            Self::Performance => "preferences-performance",
            Self::Shortcuts => "preferences-shortcuts",
        }
    }
}

/// The dialog while it is open: the section shown and the settings as edited.
pub(super) struct Preferences {
    pub section: Section,
    pub settings: GlobalSettings,
    pub locale: Locale,
    /// Cached automatic history limit so opening the Performance tab does not
    /// query physical memory via `openpaintr-platform` on every frame.
    auto_history_limit: usize,
}

/// What the dialog asks the application to do.
enum Outcome {
    None,
    Cancel,
    Apply,
    /// Apply, then open the shortcut editor.
    Shortcuts,
}

/// The size of the area beside the list of sections.
const BODY: egui::Vec2 = vec2(340.0, 230.0);
/// The width of the list of sections.
const LIST_WIDTH: f32 = 150.0;

impl Preferences {
    pub fn new(settings: GlobalSettings, locale: Locale) -> Self {
        Self {
            section: Section::default(),
            settings,
            locale,
            auto_history_limit: HistoryMemory::Automatic.budget().limit,
        }
    }

    fn show(&mut self, ctx: &egui::Context) -> Outcome {
        let response = modal(ctx, "preferences").show(ctx, |ui| {
            let chrome = Chrome::new(ui, "preferences", LIST_WIDTH + BODY.x + 24.0);
            let close = chrome.header(ui, tr("preferences"));
            let mut shortcuts = false;
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(LIST_WIDTH, BODY.y),
                    egui::Layout::top_down_justified(egui::Align::Min),
                    |ui| {
                        ui.set_min_size(vec2(LIST_WIDTH, BODY.y));
                        for section in Section::ALL {
                            if ui
                                .selectable_label(self.section == section, tr(section.label_key()))
                                .clicked()
                            {
                                self.section = section;
                            }
                        }
                    },
                );
                ui.allocate_ui_with_layout(BODY, egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_min_size(BODY);
                    ui.label(egui::RichText::new(tr(self.section.label_key())).strong());
                    shortcuts = self.section_ui(ui);
                });
            });
            let clicked = chrome.footer(
                ui,
                |_| {},
                &[Button::new(tr("cancel")), Button::primary(tr("ok"))],
            );
            chrome.end(ui);
            if shortcuts {
                Outcome::Shortcuts
            } else if close || clicked == Some(0) {
                Outcome::Cancel
            } else if clicked == Some(1) {
                Outcome::Apply
            } else {
                Outcome::None
            }
        });
        match response.inner {
            Outcome::None if escaped(&response) => Outcome::Cancel,
            outcome => outcome,
        }
    }

    /// The controls of the section shown; returns whether the shortcut editor
    /// was asked for.
    fn section_ui(&mut self, ui: &mut egui::Ui) -> bool {
        match self.section {
            Section::General => {
                ui.label(tr("language"));
                egui::ComboBox::from_id_salt("preferences-language")
                    .selected_text(self.locale.name())
                    .show_ui(ui, |ui| {
                        for locale in Locale::all() {
                            ui.selectable_value(&mut self.locale, locale, locale.name());
                        }
                    });
            }
            Section::Appearance => {
                ui.label(tr("preferences-theme"));
                for (theme, key) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
                    ui.radio_value(&mut self.settings.theme, theme, tr(key));
                }
                ui.add_space(6.0);
                ui.label(tr("text-style"));
                for style in TextStyle::ALL {
                    ui.radio_value(&mut self.settings.text_style, style, tr(style.label_key()));
                }
            }
            Section::Canvas => {
                ui.label(tr("antialiasing"));
                for mode in AaMode::ALL {
                    ui.radio_value(&mut self.settings.antialiasing, mode, tr(mode.label_key()));
                }
                ui.add_space(6.0);
                ui.label(tr("paste-larger-image"));
                for behavior in PasteResizeBehavior::ALL {
                    ui.radio_value(
                        &mut self.settings.paste_resize,
                        behavior,
                        tr(behavior.label_key()),
                    );
                }
            }
            Section::Performance => {
                ui.label(tr("history-memory"));
                for choice in HistoryMemory::ALL {
                    let label = choice.fixed_size().map_or_else(
                        || {
                            let size = format_bytes(self.auto_history_limit);
                            i18n::format("history-memory-auto", &[&size])
                        },
                        str::to_owned,
                    );
                    ui.radio_value(&mut self.settings.history_memory, choice, label);
                }
                ui.add_space(6.0);
                ui.label(tr("renderer"));
                for choice in RendererChoice::ALL {
                    ui.radio_value(&mut self.settings.renderer, choice, tr(choice.label_key()));
                }
                ui.weak(tr("renderer-restart"));
            }
            Section::Shortcuts => {
                ui.label(tr("preferences-shortcuts-hint"));
                return ui.button(tr("configure-shortcuts")).clicked();
            }
        }
        false
    }
}

impl App {
    /// Draws the Preferences dialog, if it is open, and acts on its answer.
    pub(super) fn preferences_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut preferences) = self.preferences.take() else {
            return;
        };
        match preferences.show(ctx) {
            Outcome::None => self.preferences = Some(preferences),
            Outcome::Cancel => {}
            Outcome::Apply => self.apply_preferences(ctx, &preferences),
            Outcome::Shortcuts => {
                self.apply_preferences(ctx, &preferences);
                self.execute_command(ctx, Command::Settings);
            }
        }
    }

    fn apply_preferences(&mut self, ctx: &egui::Context, preferences: &Preferences) {
        let chosen = preferences.settings;
        if chosen.theme != self.settings.theme {
            chosen.theme.apply(ctx);
        }
        if chosen.antialiasing != self.settings.antialiasing
            || chosen.text_style != self.settings.text_style
        {
            self.tab_mut().editor.mark_full_refresh();
        }
        if chosen.history_memory != self.settings.history_memory {
            self.set_history_memory(chosen.history_memory);
        }
        if preferences.locale != self.locale {
            self.set_locale(ctx, preferences.locale);
        }
        if chosen != self.settings {
            let locale_notice = self
                .notice
                .clone()
                .map(|notice| (notice, self.notice_action));
            self.settings = chosen;
            self.save_settings();
            if self.notice.is_none()
                && let Some(((message, is_error), action)) = locale_notice
            {
                self.show_notice(message, is_error, action);
            }
        }
        ctx.request_repaint();
    }

    /// Changes the interface's language and saves the choice.
    pub(super) fn set_locale(&mut self, ctx: &egui::Context, locale: Locale) {
        if self.locale.prefers_simplified_chinese() != locale.prefers_simplified_chinese() {
            ctx.set_fonts(i18n::fonts(locale));
            let installed = self.font_catalog.installed().to_vec();
            self.font_catalog = FontCatalog::preferring(locale.prefers_simplified_chinese());
            self.font_catalog.set_installed(&installed);
            self.font_picker.reset();
        }
        self.locale = locale;
        self.clear_notice();
        let error = locale.with(|| {
            locale
                .save()
                .err()
                .map(|error| i18n::format("language-save-error", &[&error]))
        });
        if let Some(message) = error {
            self.show_error(message);
        }
    }
}
