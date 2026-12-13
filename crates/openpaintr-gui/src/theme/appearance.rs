use eframe::egui::{Color32, Vec2, vec2};
use serde::{Deserialize, Serialize};

use super::Theme;

/// Translucent glass, higher-opacity frosted glass, or fully opaque solid panels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SurfaceStyle {
    #[default]
    Glass,
    Frosted,
    Solid,
}

impl SurfaceStyle {
    pub const ALL: [Self; 3] = [Self::Glass, Self::Frosted, Self::Solid];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Glass => "surface-glass",
            Self::Frosted => "surface-frosted",
            Self::Solid => "surface-solid",
        }
    }

    pub fn panel_opacity(self) -> f32 {
        match self {
            Self::Glass => 0.80,
            Self::Frosted => 0.92,
            Self::Solid => 1.0,
        }
    }

    pub fn chrome_opacity(self) -> f32 {
        match self {
            Self::Glass => 0.85,
            Self::Frosted => 0.94,
            Self::Solid => 1.0,
        }
    }

    pub fn uses_backdrop(self) -> bool {
        !matches!(self, Self::Solid)
    }
}

/// Corner roundness across dialogs, floating bars, panels, menus, and widgets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CornerStyle {
    #[default]
    Rounded,
    Subtle,
    Sharp,
}

impl CornerStyle {
    pub const ALL: [Self; 3] = [Self::Rounded, Self::Subtle, Self::Sharp];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Rounded => "corners-rounded",
            Self::Subtle => "corners-subtle",
            Self::Sharp => "corners-sharp",
        }
    }

    pub fn dialog_radius(self) -> u8 {
        match self {
            Self::Rounded => 18,
            Self::Subtle => 10,
            Self::Sharp => 2,
        }
    }

    pub fn bar_radius(self) -> u8 {
        match self {
            Self::Rounded => 12,
            Self::Subtle => 6,
            Self::Sharp => 0,
        }
    }

    pub fn menu_radius(self) -> u8 {
        match self {
            Self::Rounded => 12,
            Self::Subtle => 6,
            Self::Sharp => 2,
        }
    }

    pub fn widget_radius(self) -> u8 {
        match self {
            Self::Rounded => 5,
            Self::Subtle => 3,
            Self::Sharp => 0,
        }
    }

    pub fn card_radius(self) -> u8 {
        match self {
            Self::Rounded => 8,
            Self::Subtle => 5,
            Self::Sharp => 2,
        }
    }

    pub fn dock_radius(self) -> f32 {
        match self {
            Self::Rounded => 16.0,
            Self::Subtle => 8.0,
            Self::Sharp => 2.0,
        }
    }

    pub fn dock_fillet(self) -> f32 {
        match self {
            Self::Rounded => 12.0,
            Self::Subtle => 6.0,
            Self::Sharp => 0.0,
        }
    }
}

/// Whether the window background paints a tinted gradient or a flat solid fill.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorkspaceBackdrop {
    #[default]
    Gradient,
    Flat,
}

impl WorkspaceBackdrop {
    pub const ALL: [Self; 2] = [Self::Gradient, Self::Flat];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Gradient => "backdrop-gradient",
            Self::Flat => "backdrop-flat",
        }
    }
}

/// Spacing and padding density for controls and floating chrome.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiDensity {
    Compact,
    #[default]
    Comfortable,
    Spacious,
}

impl UiDensity {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Comfortable, Self::Spacious];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Compact => "density-compact",
            Self::Comfortable => "density-comfortable",
            Self::Spacious => "density-spacious",
        }
    }

    pub fn item_spacing(self) -> Vec2 {
        match self {
            Self::Compact => Vec2::splat(4.0),
            Self::Comfortable => Vec2::splat(6.0),
            Self::Spacious => Vec2::splat(8.0),
        }
    }

    pub fn button_padding(self) -> Vec2 {
        match self {
            Self::Compact => vec2(6.0, 2.0),
            Self::Comfortable => vec2(8.0, 4.0),
            Self::Spacious => vec2(11.0, 6.0),
        }
    }

    pub fn interact_size(self) -> Vec2 {
        match self {
            Self::Compact => vec2(22.0, 20.0),
            Self::Comfortable => vec2(26.0, 24.0),
            Self::Spacious => vec2(30.0, 28.0),
        }
    }

    pub fn float_gap(self) -> i8 {
        match self {
            Self::Compact => 4,
            Self::Comfortable => 8,
            Self::Spacious => 10,
        }
    }

    pub fn bar_margin(self) -> (i8, i8) {
        match self {
            Self::Compact => (7, 5),
            Self::Comfortable => (10, 9),
            Self::Spacious => (12, 11),
        }
    }
}

/// Interface zoom scale applied via `egui::Context::set_zoom_factor`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiScale {
    Scale85,
    Scale90,
    #[default]
    Scale100,
    Scale110,
    Scale125,
    Scale150,
}

impl UiScale {
    pub const ALL: [Self; 6] = [
        Self::Scale85,
        Self::Scale90,
        Self::Scale100,
        Self::Scale110,
        Self::Scale125,
        Self::Scale150,
    ];

    pub fn factor(self) -> f32 {
        match self {
            Self::Scale85 => 0.85,
            Self::Scale90 => 0.90,
            Self::Scale100 => 1.0,
            Self::Scale110 => 1.10,
            Self::Scale125 => 1.25,
            Self::Scale150 => 1.50,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Scale85 => "85%",
            Self::Scale90 => "90%",
            Self::Scale100 => "100%",
            Self::Scale110 => "110%",
            Self::Scale125 => "125%",
            Self::Scale150 => "150%",
        }
    }
}

/// Tone pair of the canvas transparency checkerboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CheckerStyle {
    #[default]
    Light,
    Medium,
    Dark,
    HighContrast,
}

impl CheckerStyle {
    pub const ALL: [Self; 4] = [Self::Light, Self::Medium, Self::Dark, Self::HighContrast];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Light => "checker-light",
            Self::Medium => "checker-medium",
            Self::Dark => "checker-dark",
            Self::HighContrast => "checker-high-contrast",
        }
    }

    pub fn colors(self) -> (Color32, Color32) {
        match self {
            Self::Light => (Color32::from_gray(215), Color32::from_gray(172)),
            Self::Medium => (Color32::from_gray(156), Color32::from_gray(116)),
            Self::Dark => (Color32::from_gray(76), Color32::from_gray(52)),
            Self::HighContrast => (Color32::from_gray(240), Color32::from_gray(96)),
        }
    }

    /// Average normalized luminance of the checkerboard, used as the backdrop matte
    /// behind translucent glass over transparent pixels.
    pub fn average_luma(self) -> f32 {
        let (light, dark) = self.colors();
        (f32::from(light.r()) + f32::from(dark.r())) / (2.0 * 255.0)
    }
}

/// Side length of one checkerboard square in canvas pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CheckerSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl CheckerSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Small => "checker-size-small",
            Self::Medium => "checker-size-medium",
            Self::Large => "checker-size-large",
        }
    }

    /// Canvas pixels covered by one 2×2 repeat tile of the checkerboard texture.
    pub fn tile_px(self) -> f32 {
        match self {
            Self::Small => 8.0,
            Self::Medium => 16.0,
            Self::Large => 32.0,
        }
    }
}

/// Tint color painted over active canvas selections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SelectionTint {
    #[default]
    ThemeAccent,
    Violet,
    Blue,
    Cyan,
    Amber,
    Magenta,
    Neutral,
}

impl SelectionTint {
    pub const ALL: [Self; 7] = [
        Self::ThemeAccent,
        Self::Violet,
        Self::Blue,
        Self::Cyan,
        Self::Amber,
        Self::Magenta,
        Self::Neutral,
    ];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::ThemeAccent => "selection-tint-accent",
            Self::Violet => "selection-tint-violet",
            Self::Blue => "selection-tint-blue",
            Self::Cyan => "selection-tint-cyan",
            Self::Amber => "selection-tint-amber",
            Self::Magenta => "selection-tint-magenta",
            Self::Neutral => "selection-tint-neutral",
        }
    }

    pub fn rgb(self, theme: Theme) -> [u8; 3] {
        match self {
            Self::ThemeAccent => {
                let c = theme.accent();
                [c.r(), c.g(), c.b()]
            }
            Self::Violet => [105, 80, 230],
            Self::Blue => [48, 132, 245],
            Self::Cyan => [32, 188, 212],
            Self::Amber => [238, 162, 34],
            Self::Magenta => [226, 72, 168],
            Self::Neutral => [130, 134, 146],
        }
    }

    pub fn color(self, theme: Theme, opacity: u8) -> Color32 {
        let [r, g, b] = self.rgb(theme);
        Color32::from_rgba_unmultiplied(r, g, b, opacity)
    }
}

fn default_true() -> bool {
    true
}

/// User-configurable appearance options persisted inside `GlobalSettings`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppearanceSettings {
    #[serde(default)]
    pub surface: SurfaceStyle,
    #[serde(default = "default_true")]
    pub glass_glow: bool,
    #[serde(default)]
    pub corners: CornerStyle,
    #[serde(default)]
    pub workspace_backdrop: WorkspaceBackdrop,
    #[serde(default)]
    pub density: UiDensity,
    #[serde(default)]
    pub ui_scale: UiScale,
    #[serde(default)]
    pub checker_style: CheckerStyle,
    #[serde(default)]
    pub checker_size: CheckerSize,
    #[serde(default)]
    pub selection_tint: SelectionTint,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            surface: SurfaceStyle::default(),
            glass_glow: true,
            corners: CornerStyle::default(),
            workspace_backdrop: WorkspaceBackdrop::default(),
            density: UiDensity::default(),
            ui_scale: UiScale::default(),
            checker_style: CheckerStyle::default(),
            checker_size: CheckerSize::default(),
            selection_tint: SelectionTint::default(),
        }
    }
}

impl AppearanceSettings {
    /// Decodes each field independently so an unknown/future value in one field
    /// never discards the rest of the user's appearance settings (Rule D6).
    pub fn from_json_value(value: &serde_json::Value) -> Self {
        fn decode<T: serde::de::DeserializeOwned + Default>(
            map: &serde_json::Map<String, serde_json::Value>,
            key: &str,
        ) -> T {
            map.get(key)
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default()
        }

        let Some(map) = value.as_object() else {
            return Self::default();
        };
        let glass_glow = map
            .get("glass_glow")
            .and_then(|v| serde_json::from_value::<bool>(v.clone()).ok())
            .unwrap_or(true);
        Self {
            surface: decode(map, "surface"),
            glass_glow,
            corners: decode(map, "corners"),
            workspace_backdrop: decode(map, "workspace_backdrop"),
            density: decode(map, "density"),
            ui_scale: decode(map, "ui_scale"),
            checker_style: decode(map, "checker_style"),
            checker_size: decode(map, "checker_size"),
            selection_tint: decode(map, "selection_tint"),
        }
    }
}
