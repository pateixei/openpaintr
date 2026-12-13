//! The Preferences dialog, opened from the gear in the title bar: the
//! application's settings in sections, applied together with OK.
//!
//! Appearance and canvas styling controls preview live behind the dialog and
//! revert cleanly on Cancel, close, or Escape.

use eframe::egui::{self, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, pos2, vec2};

use super::app_settings::{AaMode, GlobalSettings, PasteResizeBehavior, TextStyle};
use super::dialog_chrome::{Button, Chrome};
use super::dialogs::{escaped, modal};
use super::history_budget::HistoryMemory;
use super::i18n::{self, Locale, text as tr};
use super::renderer::RendererChoice;
use super::shortcuts::Command;
use super::theme::{
    CheckerSize, CheckerStyle, CornerStyle, ResolvedAppearance, SelectionTint, SurfaceStyle, Theme,
    UiDensity, UiScale, WorkspaceBackdrop,
};
use super::tool::Tool;
use super::tool_defaults::ToolDefaults;
use super::{App, dialogs::format_bytes, text_tool::FontCatalog};

/// The sections, in the order of the list at the left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Section {
    #[default]
    General,
    Appearance,
    Canvas,
    Performance,
    Tools,
    Shortcuts,
}

impl Section {
    const ALL: [Self; 6] = [
        Self::General,
        Self::Appearance,
        Self::Canvas,
        Self::Performance,
        Self::Tools,
        Self::Shortcuts,
    ];

    fn label_key(self) -> &'static str {
        match self {
            Self::General => "preferences-general",
            Self::Appearance => "preferences-appearance",
            Self::Canvas => "preferences-canvas",
            Self::Performance => "preferences-performance",
            Self::Tools => "preferences-tools",
            Self::Shortcuts => "preferences-shortcuts",
        }
    }
}

/// What the Tools section asks the application to do while the dialog stays
/// open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolsAction {
    /// Keeps the tool options the editor holds now as the defaults.
    CaptureCurrent,
    /// Restores the built-in defaults.
    ResetDefaults,
}

/// The dialog while it is open: the section shown and the settings as edited.
pub(super) struct Preferences {
    pub section: Section,
    pub settings: GlobalSettings,
    pub locale: Locale,
    /// The saved tool defaults, as the Tools section edits them.
    pub tool_defaults: ToolDefaults,
    /// What the Tools section asked for this frame; the application acts on it
    /// and clears it.
    pub tools_action: Option<ToolsAction>,
    /// Last appearance pushed to the context while previewing live.
    applied_preview: ResolvedAppearance,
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
const BODY: egui::Vec2 = vec2(480.0, 410.0);
/// The width of the list of sections.
const LIST_WIDTH: f32 = 150.0;

impl Preferences {
    pub fn new(settings: GlobalSettings, locale: Locale, tool_defaults: ToolDefaults) -> Self {
        Self {
            section: Section::default(),
            applied_preview: settings.resolved_appearance(),
            settings,
            locale,
            tool_defaults,
            tools_action: None,
            auto_history_limit: HistoryMemory::Automatic.budget().limit,
        }
    }

    fn show(&mut self, ctx: &egui::Context) -> Outcome {
        self.tools_action = None;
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
                    ui.set_max_height(BODY.y);
                    ui.label(egui::RichText::new(tr(self.section.label_key())).strong());
                    ui.add_space(2.0);
                    egui::ScrollArea::vertical()
                        .id_salt(("preferences_body", self.section as u8))
                        .auto_shrink([false, false])
                        .max_height((BODY.y - 24.0).max(120.0))
                        .show(ui, |ui| {
                            shortcuts = self.section_ui(ui);
                        });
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
            Section::Appearance => self.appearance_ui(ui),
            Section::Canvas => self.canvas_ui(ui),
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
            Section::Tools => {
                ui.label(tr("default-tool"));
                egui::ComboBox::from_id_salt("preferences-startup-tool")
                    .selected_text(self.tool_defaults.startup_tool.label())
                    .show_ui(ui, |ui| {
                        for tool in Tool::ALL {
                            ui.selectable_value(
                                &mut self.tool_defaults.startup_tool,
                                tool,
                                tool.label(),
                            );
                        }
                    });
                ui.weak(tr("tool-defaults-hint"));
                ui.add_space(6.0);
                if ui.button(tr("save-tool-defaults")).clicked() {
                    self.tools_action = Some(ToolsAction::CaptureCurrent);
                }
                if ui.button(tr("reset-tool-defaults")).clicked() {
                    self.tools_action = Some(ToolsAction::ResetDefaults);
                }
            }
            Section::Shortcuts => {
                ui.label(tr("preferences-shortcuts-hint"));
                return ui.button(tr("configure-shortcuts")).clicked();
            }
        }
        false
    }

    fn appearance_ui(&mut self, ui: &mut egui::Ui) {
        let active_theme = self.settings.theme;
        ui.label(active_theme.section_label(tr("preferences-theme")));

        ui.label(active_theme.muted_label(tr("theme-group-light")));
        self.theme_grid(ui, "theme_grid_light", &Theme::LIGHT_THEMES);

        ui.add_space(6.0);
        ui.label(active_theme.muted_label(tr("theme-group-dark")));
        self.theme_grid(ui, "theme_grid_dark", &Theme::DARK_THEMES);

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);

        ui.label(active_theme.section_label(tr("appearance-surface")));
        ui.horizontal_wrapped(|ui| {
            for style in SurfaceStyle::ALL {
                ui.selectable_value(
                    &mut self.settings.appearance.surface,
                    style,
                    tr(style.label_key()),
                );
            }
        });
        ui.add_enabled_ui(
            self.settings.appearance.surface != SurfaceStyle::Solid,
            |ui| {
                ui.checkbox(
                    &mut self.settings.appearance.glass_glow,
                    tr("appearance-glass-glow"),
                );
            },
        );

        ui.add_space(6.0);
        ui.label(active_theme.section_label(tr("appearance-corners")));
        ui.horizontal_wrapped(|ui| {
            for corners in CornerStyle::ALL {
                ui.selectable_value(
                    &mut self.settings.appearance.corners,
                    corners,
                    tr(corners.label_key()),
                );
            }
        });

        ui.add_space(6.0);
        ui.label(active_theme.section_label(tr("appearance-backdrop")));
        ui.horizontal_wrapped(|ui| {
            for backdrop in WorkspaceBackdrop::ALL {
                ui.selectable_value(
                    &mut self.settings.appearance.workspace_backdrop,
                    backdrop,
                    tr(backdrop.label_key()),
                );
            }
        });

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);

        ui.label(active_theme.section_label(tr("appearance-density")));
        ui.horizontal_wrapped(|ui| {
            for density in UiDensity::ALL {
                ui.selectable_value(
                    &mut self.settings.appearance.density,
                    density,
                    tr(density.label_key()),
                );
            }
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(active_theme.section_label(tr("appearance-ui-scale")));
            egui::ComboBox::from_id_salt("preferences-ui-scale")
                .width(88.0)
                .selected_text(self.settings.appearance.ui_scale.label())
                .show_ui(ui, |ui| {
                    for scale in UiScale::ALL {
                        ui.selectable_value(
                            &mut self.settings.appearance.ui_scale,
                            scale,
                            scale.label(),
                        );
                    }
                });
        });

        ui.add_space(6.0);
        ui.label(active_theme.section_label(tr("text-style")));
        ui.horizontal_wrapped(|ui| {
            for style in TextStyle::ALL {
                ui.radio_value(&mut self.settings.text_style, style, tr(style.label_key()));
            }
        });

        ui.add_space(10.0);
        if ui.button(tr("appearance-reset")).clicked() {
            self.settings.reset_appearance();
        }
    }

    fn theme_grid(&mut self, ui: &mut egui::Ui, id: &str, themes: &[Theme]) {
        const COLS: usize = 3;
        let spacing = 6.0;
        let card_width =
            ((ui.available_width() - spacing * (COLS as f32 - 1.0) - 8.0) / COLS as f32).max(120.0);
        egui::Grid::new(id)
            .num_columns(COLS)
            .spacing(vec2(spacing, spacing))
            .show(ui, |ui| {
                for (index, &theme) in themes.iter().enumerate() {
                    let selected = self.settings.theme == theme;
                    if theme_card(ui, theme, self.settings.theme, selected, card_width).clicked() {
                        self.settings.set_theme(theme);
                    }
                    if index % COLS == COLS - 1 {
                        ui.end_row();
                    }
                }
            });
    }

    fn canvas_ui(&mut self, ui: &mut egui::Ui) {
        let active_theme = self.settings.theme;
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

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);

        ui.label(active_theme.section_label(tr("canvas-checkerboard")));
        ui.horizontal_wrapped(|ui| {
            for style in CheckerStyle::ALL {
                let selected = self.settings.appearance.checker_style == style;
                if checker_option_button(ui, active_theme, style, selected).clicked() {
                    self.settings.appearance.checker_style = style;
                }
            }
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(tr("canvas-checker-size"));
            for size in CheckerSize::ALL {
                ui.selectable_value(
                    &mut self.settings.appearance.checker_size,
                    size,
                    tr(size.label_key()),
                );
            }
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(tr("canvas-selection-tint"));
            let current = self.settings.appearance.selection_tint;
            paint_color_dot(
                ui,
                current.color(active_theme, 255),
                active_theme.border_color(),
            );
            egui::ComboBox::from_id_salt("preferences-selection-tint")
                .selected_text(tr(current.label_key()))
                .show_ui(ui, |ui| {
                    for tint in SelectionTint::ALL {
                        ui.horizontal(|ui| {
                            paint_color_dot(
                                ui,
                                tint.color(active_theme, 255),
                                active_theme.border_color(),
                            );
                            ui.selectable_value(
                                &mut self.settings.appearance.selection_tint,
                                tint,
                                tr(tint.label_key()),
                            );
                        });
                    }
                });
        });
    }
}

fn theme_card(
    ui: &mut egui::Ui,
    theme: Theme,
    ui_theme: Theme,
    selected: bool,
    width: f32,
) -> egui::Response {
    let height = 42.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let palette = theme.palette();
    let corner = CornerRadius::same(
        ResolvedAppearance::active(ui.ctx())
            .settings
            .corners
            .widget_radius()
            .saturating_add(1)
            .min(6),
    );
    let bg = if selected {
        ui_theme.pill_active_fill()
    } else if response.hovered() {
        ui_theme.hover_fill()
    } else {
        ui_theme.card_fill()
    };
    let border = if selected {
        Stroke::new(1.8_f32, ui_theme.accent())
    } else {
        Stroke::new(1.0_f32, ui_theme.border_color())
    };
    let painter = ui.painter();
    painter.rect(rect, corner, bg, border, StrokeKind::Inside);

    // Mini 4-swatch strip showing workspace, surface, accent, and ink colors.
    let strip = Rect::from_min_size(
        pos2(rect.left() + 6.0, rect.top() + 5.0),
        vec2(rect.width() - 12.0, 10.0),
    );
    let swatches = palette.preview_swatches();
    let sw = strip.width() / swatches.len() as f32;
    for (idx, color) in swatches.into_iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(strip.left() + sw * idx as f32, strip.top()),
            vec2(sw, strip.height()),
        );
        let cell_radius = match idx {
            0 => CornerRadius {
                nw: 3,
                sw: 3,
                ne: 0,
                se: 0,
            },
            3 => CornerRadius {
                nw: 0,
                sw: 0,
                ne: 3,
                se: 3,
            },
            _ => CornerRadius::ZERO,
        };
        painter.rect_filled(cell, cell_radius, color);
    }
    painter.rect_stroke(
        strip,
        CornerRadius::same(3),
        Stroke::new(0.8_f32, ui_theme.border_color()),
        StrokeKind::Outside,
    );

    let label = tr(theme.label_key());
    let text_color = if selected {
        ui_theme.pill_active_fg()
    } else {
        ui_theme.text_primary()
    };
    let galley = painter.layout(
        label.to_owned(),
        egui::FontId::proportional(11.5),
        text_color,
        (rect.width() - 12.0).max(16.0),
    );
    let text_pos = pos2(
        rect.left() + 6.0,
        strip.bottom() + ((rect.bottom() - strip.bottom() - galley.size().y) * 0.5).max(2.0),
    );
    painter.galley(text_pos, galley, text_color);

    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, label)
    });
    response
}

fn checker_option_button(
    ui: &mut egui::Ui,
    ui_theme: Theme,
    style: CheckerStyle,
    selected: bool,
) -> egui::Response {
    let label = tr(style.label_key());
    let (light, dark) = style.colors();
    let frame = egui::Frame::new()
        .fill(if selected {
            ui_theme.pill_active_fill()
        } else {
            ui_theme.card_fill()
        })
        .stroke(if selected {
            Stroke::new(1.5_f32, ui_theme.accent())
        } else {
            Stroke::new(1.0_f32, ui_theme.border_color())
        })
        .corner_radius(
            ResolvedAppearance::active(ui.ctx())
                .settings
                .corners
                .widget_radius(),
        )
        .inner_margin(egui::Margin::symmetric(6, 4));
    let response = frame
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (swatch, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                let half = swatch.size() * 0.5;
                let p = ui.painter();
                for (dx, dy, c) in [
                    (0.0, 0.0, light),
                    (half.x, 0.0, dark),
                    (0.0, half.y, dark),
                    (half.x, half.y, light),
                ] {
                    p.rect_filled(Rect::from_min_size(swatch.min + vec2(dx, dy), half), 0.0, c);
                }
                p.rect_stroke(
                    swatch,
                    2.0,
                    Stroke::new(0.8_f32, ui_theme.border_color()),
                    StrokeKind::Outside,
                );
                let color = if selected {
                    ui_theme.pill_active_fg()
                } else {
                    ui_theme.text_primary()
                };
                ui.add(
                    egui::Label::new(egui::RichText::new(label).size(12.0).color(color))
                        .selectable(false),
                );
            });
        })
        .response;
    let response = response.interact(Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, label)
    });
    response
}

fn paint_color_dot(ui: &mut egui::Ui, color: Color32, border: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
    ui.painter()
        .circle(rect.center(), 5.5, color, Stroke::new(1.0_f32, border));
}

impl App {
    /// Draws the Preferences dialog, if it is open, and acts on its answer.
    pub(super) fn preferences_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut preferences) = self.preferences.take() else {
            return;
        };
        match preferences.show(ctx) {
            Outcome::None => {
                self.tools_action(&mut preferences);
                let draft = preferences.settings.resolved_appearance();
                if draft != preferences.applied_preview {
                    draft.apply(ctx);
                    self.sync_checker(draft.settings.checker_style);
                    preferences.applied_preview = draft;
                    ctx.request_repaint();
                }
                self.preferences = Some(preferences);
            }
            Outcome::Cancel => {
                let committed = self.settings.resolved_appearance();
                if preferences.applied_preview != committed {
                    committed.apply(ctx);
                    self.sync_checker(committed.settings.checker_style);
                    ctx.request_repaint();
                }
            }
            Outcome::Apply => self.apply_preferences(ctx, &preferences),
            Outcome::Shortcuts => {
                self.apply_preferences(ctx, &preferences);
                self.execute_command(ctx, Command::Settings);
            }
        }
    }

    /// Acts on what the Tools section asked for, keeping the dialog open.
    fn tools_action(&mut self, preferences: &mut Preferences) {
        let Some(action) = preferences.tools_action else {
            return;
        };
        preferences.tools_action = None;
        match action {
            ToolsAction::CaptureCurrent => {
                self.tool_defaults.capture_options(&self.tool_settings);
                self.tool_defaults.startup_tool = preferences.tool_defaults.startup_tool;
            }
            ToolsAction::ResetDefaults => self.tool_defaults = ToolDefaults::default(),
        }
        preferences.tool_defaults = self.tool_defaults.clone();
        let saved = match action {
            ToolsAction::CaptureCurrent => tr("tool-defaults-saved"),
            ToolsAction::ResetDefaults => tr("tool-defaults-reset"),
        };
        if let Err(error) = self.tool_defaults.save() {
            self.show_error(i18n::error_message(&error));
        } else {
            self.show_notice(saved.to_owned(), false, None);
        }
    }

    /// Writes the tool defaults, reporting a failure in the status bar.
    fn save_tool_defaults(&mut self) {
        if let Err(error) = self.tool_defaults.save() {
            self.show_error(i18n::error_message(&error));
        }
    }

    fn apply_preferences(&mut self, ctx: &egui::Context, preferences: &Preferences) {
        let chosen = preferences.settings;
        let next_appearance = chosen.resolved_appearance();
        if next_appearance != self.settings.resolved_appearance()
            || next_appearance != preferences.applied_preview
        {
            next_appearance.apply(ctx);
            self.sync_checker(next_appearance.settings.checker_style);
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
        let startup_tool = preferences.tool_defaults.startup_tool;
        if startup_tool != self.tool_defaults.startup_tool {
            self.tool_defaults.startup_tool = startup_tool;
            self.activate_tool(startup_tool);
        }
        self.save_tool_defaults();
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
