mod appearance;
mod palettes;

use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, Painter, Rect, Stroke, Vec2};
use serde::{Deserialize, Serialize};

use super::glass::{self, Material};

pub use appearance::{
    AppearanceSettings, CheckerSize, CheckerStyle, CornerStyle, SelectionTint, SurfaceStyle,
    UiDensity, UiScale, WorkspaceBackdrop,
};
pub use palettes::ThemePalette;

#[cfg(test)]
pub const CARD_CORNER_RADIUS: u8 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    Light,
    StudioLight,
    GithubLight,
    VsLight,
    WarmPaper,
    HighContrastLight,
    Dark,
    StudioDark,
    GithubDark,
    GithubDimmed,
    VsDark,
    OneDark,
    Dracula,
    TokyoNight,
    Monokai,
    Nord,
    Midnight,
    HighContrastDark,
}

impl Theme {
    pub const LIGHT_THEMES: [Self; 6] = [
        Self::Light,
        Self::StudioLight,
        Self::GithubLight,
        Self::VsLight,
        Self::WarmPaper,
        Self::HighContrastLight,
    ];

    pub const DARK_THEMES: [Self; 12] = [
        Self::Dark,
        Self::StudioDark,
        Self::GithubDark,
        Self::GithubDimmed,
        Self::VsDark,
        Self::OneDark,
        Self::Dracula,
        Self::TokyoNight,
        Self::Monokai,
        Self::Nord,
        Self::Midnight,
        Self::HighContrastDark,
    ];

    #[cfg(test)]
    pub const ALL: [Self; 18] = [
        Self::Light,
        Self::StudioLight,
        Self::GithubLight,
        Self::VsLight,
        Self::WarmPaper,
        Self::HighContrastLight,
        Self::Dark,
        Self::StudioDark,
        Self::GithubDark,
        Self::GithubDimmed,
        Self::VsDark,
        Self::OneDark,
        Self::Dracula,
        Self::TokyoNight,
        Self::Monokai,
        Self::Nord,
        Self::Midnight,
        Self::HighContrastDark,
    ];

    pub const fn palette(self) -> &'static ThemePalette {
        palettes::palette_of(self)
    }

    pub const fn is_dark(self) -> bool {
        self.palette().is_dark
    }

    /// Whether an active/selected pill background is visually dark, used to
    /// pick light vs dark icon atlas glyphs even when a high-contrast theme
    /// inverts its active pill polarity relative to `is_dark()`.
    pub const fn active_pill_is_dark(self) -> bool {
        let fill = self.palette().pill_active_fill;
        let luma = fill.r() as u32 * 299 + fill.g() as u32 * 587 + fill.b() as u32 * 114;
        luma < 128_000
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::StudioLight => "theme-studio-light",
            Self::GithubLight => "theme-github-light",
            Self::VsLight => "theme-vs-light",
            Self::WarmPaper => "theme-warm-paper",
            Self::HighContrastLight => "theme-high-contrast-light",
            Self::Dark => "dark",
            Self::StudioDark => "theme-studio-dark",
            Self::GithubDark => "theme-github-dark",
            Self::GithubDimmed => "theme-github-dimmed",
            Self::VsDark => "theme-vs-dark",
            Self::OneDark => "theme-one-dark",
            Self::Dracula => "theme-dracula",
            Self::TokyoNight => "theme-tokyo-night",
            Self::Monokai => "theme-monokai",
            Self::Nord => "theme-nord",
            Self::Midnight => "theme-midnight",
            Self::HighContrastDark => "theme-high-contrast-dark",
        }
    }

    #[cfg(test)]
    pub fn apply(self, ctx: &egui::Context) {
        ResolvedAppearance::new(self, AppearanceSettings::default()).apply(ctx);
    }

    #[cfg(test)]
    pub fn workspace(self) -> Color32 {
        self.palette().workspace
    }

    pub fn status_fill(self) -> Color32 {
        self.palette().status_fill
    }

    pub fn accent(self) -> Color32 {
        self.palette().accent
    }

    /// The fill of a dialog's main button.
    pub fn primary_fill(self) -> Color32 {
        self.palette().primary_fill
    }

    /// The foreground text color of a dialog's main button.
    pub fn primary_fg(self) -> Color32 {
        self.palette().primary_fg
    }

    pub fn error(self) -> Color32 {
        self.palette().error
    }

    pub fn border_color(self) -> Color32 {
        self.palette().border
    }

    pub fn card_fill(self) -> Color32 {
        self.palette().card_fill
    }

    pub fn pill_active_fill(self) -> Color32 {
        self.palette().pill_active_fill
    }

    pub fn pill_active_fg(self) -> Color32 {
        self.palette().pill_active_fg
    }

    pub fn hover_fill(self) -> Color32 {
        self.palette().hover_fill
    }

    pub fn text_primary(self) -> Color32 {
        self.palette().text_primary
    }

    pub fn text_muted(self) -> Color32 {
        self.palette().text_muted
    }

    pub fn muted_label(self, text: impl Into<String>) -> egui::RichText {
        egui::RichText::new(text)
            .size(12.0)
            .color(self.text_muted())
    }

    pub fn section_label(self, text: impl Into<String>) -> egui::RichText {
        egui::RichText::new(text)
            .strong()
            .size(12.5)
            .color(self.text_primary())
    }

    pub fn pill_frame(self, active: bool, corner_radius: u8, margin: Margin) -> Frame {
        Frame::new()
            .fill(if active {
                self.pill_active_fill()
            } else {
                Color32::TRANSPARENT
            })
            .corner_radius(corner_radius)
            .inner_margin(margin)
    }

    /// A card drawn on a glass panel: a header with `title` and, at its
    /// right, `header_right`, a faint divider, and `body`.
    pub fn glass_card(
        self,
        ui: &mut egui::Ui,
        title: &str,
        header_right: impl FnOnce(&mut egui::Ui),
        body: impl FnOnce(&mut egui::Ui),
    ) -> egui::Response {
        let appearance = ResolvedAppearance::active(ui.ctx()).with_theme(self);
        let divider_color = Material::for_appearance(appearance).border;
        let card_width = ui.available_width();
        Frame::new()
            .show(ui, |ui| {
                ui.set_min_width(card_width);
                ui.set_max_width(card_width);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                Frame::new()
                    .inner_margin(Margin {
                        left: 8,
                        right: 2,
                        top: 4,
                        bottom: 6,
                    })
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(title)
                                    .strong()
                                    .size(13.5)
                                    .color(self.text_primary()),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                header_right,
                            );
                        });
                    });
                let line = ui
                    .allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover())
                    .0;
                ui.painter().line_segment(
                    [line.left_center(), line.right_center()],
                    Stroke::new(1.0_f32, divider_color),
                );
                Frame::new()
                    .inner_margin(Margin::symmetric(4, 8))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = appearance.settings.density.item_spacing();
                        body(ui);
                    });
            })
            .response
    }
}

/// Active theme paired with all UI appearance customizations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResolvedAppearance {
    pub theme: Theme,
    pub settings: AppearanceSettings,
}

const ACTIVE_APPEARANCE_KEY: &str = "openpaintr-active-appearance";

impl ResolvedAppearance {
    pub const fn new(theme: Theme, settings: AppearanceSettings) -> Self {
        Self { theme, settings }
    }

    pub const fn with_theme(self, theme: Theme) -> Self {
        Self { theme, ..self }
    }

    /// Reads the last appearance applied to `ctx`, falling back to `visuals.dark_mode`.
    pub fn active(ctx: &egui::Context) -> Self {
        let id = egui::Id::new(ACTIVE_APPEARANCE_KEY);
        if let Some(appearance) = ctx.data(|data| data.get_temp::<Self>(id)) {
            return appearance;
        }
        let fallback_theme = if ctx.style().visuals.dark_mode {
            Theme::Dark
        } else {
            Theme::Light
        };
        Self::new(fallback_theme, AppearanceSettings::default())
    }

    pub fn apply(self, ctx: &egui::Context) {
        let palette = self.theme.palette();
        ctx.options_mut(|options| {
            options.zoom_with_keyboard = false;
        });
        ctx.set_zoom_factor(self.settings.ui_scale.factor());
        ctx.set_theme(if palette.is_dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });

        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = self.settings.density.item_spacing();
        style.spacing.button_padding = self.settings.density.button_padding();
        style.spacing.interact_size = self.settings.density.interact_size();

        let mut visuals = if palette.is_dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        let material = Material::for_appearance(self);
        let widget_radius = self.settings.corners.widget_radius();

        visuals.panel_fill = palette.workspace;
        visuals.window_fill = material.fill(self.settings.surface.chrome_opacity());
        visuals.extreme_bg_color = palette.extreme_bg;
        visuals.faint_bg_color = palette.faint_bg;
        visuals.window_stroke = Stroke::new(1.0_f32, material.border);
        visuals.window_corner_radius = CornerRadius::same(self.settings.corners.dialog_radius());
        visuals.window_shadow = material.shadow;
        visuals.menu_corner_radius = CornerRadius::same(self.settings.corners.menu_radius());
        visuals.override_text_color = Some(palette.text_primary);
        visuals.error_fg_color = palette.error;
        visuals.selection.bg_fill = palette.pill_active_fill;
        visuals.selection.stroke = Stroke::new(1.0_f32, palette.pill_active_fg);

        set_widget_state(
            &mut visuals.widgets.noninteractive,
            palette.workspace,
            Stroke::new(1.0_f32, palette.border),
            Some(palette.text_primary),
            None,
        );
        for (state, bg, stroke, text_fg) in [
            (
                &mut visuals.widgets.inactive,
                palette.field_fill,
                Stroke::NONE,
                palette.text_primary,
            ),
            (
                &mut visuals.widgets.hovered,
                palette.widget_hover,
                Stroke::NONE,
                palette.text_primary,
            ),
            (
                &mut visuals.widgets.active,
                palette.pill_active_fill,
                Stroke::new(1.0_f32, palette.accent),
                palette.pill_active_fg,
            ),
            (
                &mut visuals.widgets.open,
                palette.pill_active_fill,
                Stroke::NONE,
                palette.pill_active_fg,
            ),
        ] {
            set_widget_state(state, bg, stroke, Some(text_fg), Some(widget_radius));
        }

        visuals.popup_shadow = material.shadow;
        style.visuals = visuals;
        ctx.set_style(style);
        ctx.data_mut(|data| data.insert_temp(egui::Id::new(ACTIVE_APPEARANCE_KEY), self));
    }

    pub fn style_menu_bar(self, style: &mut egui::Style) {
        let palette = self.theme.palette();
        style.spacing.item_spacing = Vec2::new(2.0, 0.0);
        style.spacing.button_padding = match self.settings.density {
            UiDensity::Compact => Vec2::new(6.0, 2.0),
            UiDensity::Comfortable => Vec2::new(8.0, 3.0),
            UiDensity::Spacious => Vec2::new(10.0, 4.0),
        };
        let radius = self.settings.corners.widget_radius().min(4);
        style_menu_widgets(
            &mut style.visuals.widgets,
            palette.menu_hover,
            palette.menu_open,
            radius,
        );
    }

    pub fn style_menu_popup(self, style: &mut egui::Style) {
        let palette = self.theme.palette();
        let material = Material::for_appearance(self);
        let menu_radius = self.settings.corners.menu_radius();
        let item_radius = self.settings.corners.widget_radius().min(6);
        style.spacing.button_padding = match self.settings.density {
            UiDensity::Compact => Vec2::new(8.0, 2.5),
            UiDensity::Comfortable => Vec2::new(10.0, 4.0),
            UiDensity::Spacious => Vec2::new(12.0, 5.5),
        };
        style.spacing.item_spacing = Vec2::new(6.0, 2.0);
        style.visuals.menu_corner_radius = CornerRadius::same(menu_radius);
        style.visuals.window_corner_radius = CornerRadius::same(menu_radius);
        style.visuals.window_fill = material.fill(self.settings.surface.chrome_opacity());
        style.visuals.window_stroke = Stroke::new(1.0_f32, material.border);
        style.visuals.popup_shadow = material.shadow;
        style_menu_widgets(
            &mut style.visuals.widgets,
            palette.menu_popup_hover,
            palette.menu_popup_hover,
            item_radius,
        );
    }

    pub fn paint_workspace(self, painter: &Painter, rect: Rect, radius: f32) {
        let palette = self.theme.palette();
        let outline = glass::Silhouette::rect(rect, radius).outline();
        let [top_left, top_right, bottom_right, bottom_left] =
            match self.settings.workspace_backdrop {
                WorkspaceBackdrop::Gradient => palette.workspace_gradient,
                WorkspaceBackdrop::Flat => [palette.workspace; 4],
            };
        let mix = |a: Color32, b: Color32, t: f32| {
            let channel = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t) as u8;
            Color32::from_rgb(
                channel(a.r(), b.r()),
                channel(a.g(), b.g()),
                channel(a.b(), b.b()),
            )
        };
        let mut mesh = egui::Mesh::default();
        for &pos in &outline {
            let color = match self.settings.workspace_backdrop {
                WorkspaceBackdrop::Flat => palette.workspace,
                WorkspaceBackdrop::Gradient => {
                    let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
                    let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
                    mix(
                        mix(top_left, top_right, u),
                        mix(bottom_left, bottom_right, u),
                        v,
                    )
                }
            };
            mesh.colored_vertex(pos, color);
        }
        for [a, b, c] in glass::triangulate(&outline) {
            mesh.add_triangle(a, b, c);
        }
        painter.add(mesh);
    }
}

fn set_widget_state(
    visuals: &mut egui::style::WidgetVisuals,
    bg: Color32,
    bg_stroke: Stroke,
    fg: Option<Color32>,
    corner_radius: Option<u8>,
) {
    visuals.bg_fill = bg;
    visuals.weak_bg_fill = bg;
    visuals.bg_stroke = bg_stroke;
    if let Some(fg) = fg {
        visuals.fg_stroke = Stroke::new(1.0_f32, fg);
    }
    if let Some(radius) = corner_radius {
        visuals.corner_radius = CornerRadius::same(radius);
    }
}

fn style_menu_widgets(
    widgets: &mut egui::style::Widgets,
    hover: Color32,
    active_open: Color32,
    radius: u8,
) {
    set_widget_state(
        &mut widgets.inactive,
        Color32::TRANSPARENT,
        Stroke::NONE,
        None,
        None,
    );
    set_widget_state(
        &mut widgets.hovered,
        hover,
        Stroke::NONE,
        None,
        Some(radius),
    );
    set_widget_state(
        &mut widgets.active,
        active_open,
        Stroke::NONE,
        None,
        Some(radius),
    );
    set_widget_state(
        &mut widgets.open,
        active_open,
        Stroke::NONE,
        None,
        Some(radius),
    );
}
