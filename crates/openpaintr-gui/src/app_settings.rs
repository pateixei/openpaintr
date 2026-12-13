use std::{
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub use super::render_settings::{AaMode, TextStyle};
use super::{
    history_budget::HistoryMemory,
    renderer::RendererChoice,
    theme::{AppearanceSettings, ResolvedAppearance, Theme},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PasteResizeBehavior {
    #[default]
    Ask,
    Expand,
    Keep,
}

impl PasteResizeBehavior {
    pub const ALL: [Self; 3] = [Self::Ask, Self::Expand, Self::Keep];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Ask => "paste-resize-ask",
            Self::Expand => "paste-resize-expand",
            Self::Keep => "paste-resize-keep",
        }
    }
}

fn default_light_theme() -> Theme {
    Theme::Light
}

fn default_dark_theme() -> Theme {
    Theme::Dark
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalSettings {
    #[serde(default)]
    pub antialiasing: AaMode,
    #[serde(default)]
    pub theme: Theme,
    #[serde(default = "default_light_theme")]
    pub last_light_theme: Theme,
    #[serde(default = "default_dark_theme")]
    pub last_dark_theme: Theme,
    #[serde(default)]
    pub appearance: AppearanceSettings,
    #[serde(default)]
    pub text_style: TextStyle,
    #[serde(default)]
    pub history_memory: HistoryMemory,
    /// Takes effect on the next start.
    #[serde(default)]
    pub renderer: RendererChoice,
    #[serde(default)]
    pub paste_resize: PasteResizeBehavior,
}

impl Default for GlobalSettings {
    fn default() -> Self {
        Self {
            antialiasing: AaMode::default(),
            theme: Theme::Light,
            last_light_theme: Theme::Light,
            last_dark_theme: Theme::Dark,
            appearance: AppearanceSettings::default(),
            text_style: TextStyle::default(),
            history_memory: HistoryMemory::default(),
            renderer: RendererChoice::default(),
            paste_resize: PasteResizeBehavior::default(),
        }
    }
}

impl GlobalSettings {
    pub fn resolved_appearance(&self) -> ResolvedAppearance {
        ResolvedAppearance::new(self.theme, self.appearance)
    }

    /// Selects `theme` and remembers it as the favorite preset for its polarity
    /// so the title bar's Sun/Moon toggle switches between the user's chosen
    /// light and dark themes.
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        if theme.is_dark() {
            self.last_dark_theme = theme;
        } else {
            self.last_light_theme = theme;
        }
    }

    pub fn reset_appearance(&mut self) {
        self.theme = Theme::Light;
        self.last_light_theme = Theme::Light;
        self.last_dark_theme = Theme::Dark;
        self.appearance = AppearanceSettings::default();
    }

    pub fn load() -> Self {
        Self::settings_path()
            .and_then(|path| Self::load_at(&path))
            .unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        // Tests change settings without touching the person's own.
        if cfg!(test) {
            return Ok(());
        }
        self.save_at(&Self::settings_path()?)
    }

    pub fn load_at(path: &Path) -> io::Result<Self> {
        let value: serde_json::Value = super::storage::read_json(path)?;
        let Some(map) = value.as_object() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "settings root must be a JSON object",
            ));
        };
        let theme: Theme = setting_field(map, "theme");
        let last_light_theme = map
            .get("last_light_theme")
            .and_then(|v| serde_json::from_value::<Theme>(v.clone()).ok())
            .filter(|t| !t.is_dark())
            .unwrap_or_else(|| if theme.is_dark() { Theme::Light } else { theme });
        let last_dark_theme = map
            .get("last_dark_theme")
            .and_then(|v| serde_json::from_value::<Theme>(v.clone()).ok())
            .filter(|t| t.is_dark())
            .unwrap_or_else(|| if theme.is_dark() { theme } else { Theme::Dark });
        let appearance = map
            .get("appearance")
            .map(AppearanceSettings::from_json_value)
            .unwrap_or_default();
        Ok(Self {
            antialiasing: setting_field(map, "antialiasing"),
            theme,
            last_light_theme,
            last_dark_theme,
            appearance,
            text_style: setting_field(map, "text_style"),
            history_memory: setting_field(map, "history_memory"),
            renderer: setting_field(map, "renderer"),
            paste_resize: setting_field(map, "paste_resize"),
        })
    }

    pub fn save_at(&self, path: &Path) -> io::Result<()> {
        let mut map = match super::storage::read_json::<serde_json::Value>(path) {
            Ok(serde_json::Value::Object(existing)) => existing,
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "settings root must be a JSON object",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => serde_json::Map::new(),
            Err(error) => return Err(error),
        };
        let existing_appearance = map.get("appearance").and_then(|v| v.as_object()).cloned();
        if let serde_json::Value::Object(mut current) =
            serde_json::to_value(self).map_err(io::Error::other)?
        {
            if let Some(mut merged) = existing_appearance
                && let Some(serde_json::Value::Object(next)) = current.remove("appearance")
            {
                merged.extend(next);
                current.insert("appearance".to_owned(), serde_json::Value::Object(merged));
            }
            map.extend(current);
        }
        super::storage::write_json_atomic(
            path,
            &serde_json::Value::Object(map),
            super::storage::JsonWrite::PRETTY,
        )
    }

    fn settings_path() -> io::Result<PathBuf> {
        super::storage::migrated_config_file("settings.json")
    }
}

fn setting_field<T: serde::de::DeserializeOwned + Default>(
    map: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> T {
    map.get(key)
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{
        CheckerSize, CheckerStyle, CornerStyle, SelectionTint, SurfaceStyle, UiDensity, UiScale,
        WorkspaceBackdrop,
    };

    #[test]
    fn default_antialiasing_is_analytical() {
        assert_eq!(GlobalSettings::default().antialiasing, AaMode::Analytical);
    }

    #[test]
    fn settings_round_trip_and_legacy_json_defaults() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("openpaintr").join("settings.json");

        for mode in AaMode::ALL {
            for (
                theme,
                last_light,
                last_dark,
                appearance,
                text_style,
                history_memory,
                renderer,
                paste_resize,
            ) in [
                (
                    Theme::GithubLight,
                    Theme::GithubLight,
                    Theme::VsDark,
                    AppearanceSettings {
                        surface: SurfaceStyle::Frosted,
                        glass_glow: false,
                        corners: CornerStyle::Subtle,
                        workspace_backdrop: WorkspaceBackdrop::Flat,
                        density: UiDensity::Compact,
                        ui_scale: UiScale::Scale110,
                        checker_style: CheckerStyle::Medium,
                        checker_size: CheckerSize::Small,
                        selection_tint: SelectionTint::Cyan,
                    },
                    TextStyle::Smooth,
                    HistoryMemory::Gib2,
                    RendererChoice::OpenGl,
                    PasteResizeBehavior::Expand,
                ),
                (
                    Theme::Dracula,
                    Theme::WarmPaper,
                    Theme::Dracula,
                    AppearanceSettings {
                        surface: SurfaceStyle::Solid,
                        glass_glow: true,
                        corners: CornerStyle::Sharp,
                        workspace_backdrop: WorkspaceBackdrop::Gradient,
                        density: UiDensity::Spacious,
                        ui_scale: UiScale::Scale125,
                        checker_style: CheckerStyle::Dark,
                        checker_size: CheckerSize::Large,
                        selection_tint: SelectionTint::Amber,
                    },
                    TextStyle::Sharp,
                    HistoryMemory::Mib512,
                    RendererChoice::Native,
                    PasteResizeBehavior::Keep,
                ),
            ] {
                let saved = GlobalSettings {
                    antialiasing: mode,
                    theme,
                    last_light_theme: last_light,
                    last_dark_theme: last_dark,
                    appearance,
                    text_style,
                    history_memory,
                    renderer,
                    paste_resize,
                };
                saved.save_at(&path)?;
                assert_eq!(GlobalSettings::load_at(&path)?, saved);
            }
        }

        std::fs::write(&path, b"{}")?;
        assert_eq!(GlobalSettings::load_at(&path)?, GlobalSettings::default());
        std::fs::write(&path, br#"{"antialiasing":"ssaa4x4"}"#)?;
        assert_eq!(
            GlobalSettings::load_at(&path)?,
            GlobalSettings {
                antialiasing: AaMode::Ssaa4x4,
                ..GlobalSettings::default()
            }
        );
        Ok(())
    }

    #[test]
    fn load_at_falls_back_per_field_and_save_at_preserves_unknown_keys() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");

        std::fs::write(
            &path,
            br#"{"theme":"one-dark","last_light_theme":"dracula","antialiasing":"future-mode","appearance":{"surface":"future-glass","ui_scale":"scale125","future_opt":true},"extra_flag":42}"#,
        )?;
        let loaded = GlobalSettings::load_at(&path)?;
        assert_eq!(loaded.theme, Theme::OneDark);
        assert_eq!(loaded.last_light_theme, Theme::Light);
        assert_eq!(loaded.last_dark_theme, Theme::OneDark);
        assert_eq!(loaded.antialiasing, AaMode::Analytical);
        assert_eq!(loaded.appearance.surface, SurfaceStyle::Glass);
        assert_eq!(loaded.appearance.ui_scale, UiScale::Scale125);
        assert!(loaded.appearance.glass_glow);

        loaded.save_at(&path)?;
        let raw: serde_json::Value = super::super::storage::read_json(&path)?;
        assert_eq!(raw["extra_flag"], 42);
        assert_eq!(raw["theme"], "one-dark");
        assert_eq!(raw["appearance"]["future_opt"], true);

        std::fs::write(&path, b"{not valid json")?;
        assert!(loaded.save_at(&path).is_err());
        assert_eq!(std::fs::read(&path)?, b"{not valid json");

        std::fs::write(&path, b"[1, 2, 3]")?;
        assert!(loaded.save_at(&path).is_err());
        assert_eq!(std::fs::read(&path)?, b"[1, 2, 3]");
        Ok(())
    }
}
