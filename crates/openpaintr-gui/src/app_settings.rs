use std::{
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub use super::render_settings::{AaMode, TextStyle};
use super::{history_budget::HistoryMemory, renderer::RendererChoice, theme::Theme};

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalSettings {
    #[serde(default)]
    pub antialiasing: AaMode,
    #[serde(default)]
    pub theme: Theme,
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

impl GlobalSettings {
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
        Ok(Self {
            antialiasing: setting_field(map, "antialiasing"),
            theme: setting_field(map, "theme"),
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
        if let serde_json::Value::Object(current) =
            serde_json::to_value(self).map_err(io::Error::other)?
        {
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

    #[test]
    fn default_antialiasing_is_analytical() {
        assert_eq!(GlobalSettings::default().antialiasing, AaMode::Analytical);
    }

    #[test]
    fn settings_round_trip_and_legacy_json_defaults() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("openpaintr").join("settings.json");

        for mode in AaMode::ALL {
            for (theme, text_style, history_memory, renderer, paste_resize) in [
                (
                    Theme::Light,
                    TextStyle::Smooth,
                    HistoryMemory::Gib2,
                    RendererChoice::OpenGl,
                    PasteResizeBehavior::Expand,
                ),
                (
                    Theme::Dark,
                    TextStyle::Sharp,
                    HistoryMemory::Mib512,
                    RendererChoice::Native,
                    PasteResizeBehavior::Keep,
                ),
            ] {
                let saved = GlobalSettings {
                    antialiasing: mode,
                    theme,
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
                theme: Theme::Light,
                text_style: TextStyle::Sharp,
                history_memory: HistoryMemory::Automatic,
                renderer: RendererChoice::Automatic,
                paste_resize: PasteResizeBehavior::Ask,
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
            br#"{"theme":"dark","antialiasing":"future-mode","extra_flag":42}"#,
        )?;
        let loaded = GlobalSettings::load_at(&path)?;
        assert_eq!(loaded.theme, Theme::Dark);
        assert_eq!(loaded.antialiasing, AaMode::Analytical);

        loaded.save_at(&path)?;
        let raw: serde_json::Value = super::super::storage::read_json(&path)?;
        assert_eq!(raw["extra_flag"], 42);
        assert_eq!(raw["theme"], "dark");

        std::fs::write(&path, b"{not valid json")?;
        assert!(loaded.save_at(&path).is_err());
        assert_eq!(std::fs::read(&path)?, b"{not valid json");

        std::fs::write(&path, b"[1, 2, 3]")?;
        assert!(loaded.save_at(&path).is_err());
        assert_eq!(std::fs::read(&path)?, b"[1, 2, 3]");
        Ok(())
    }
}
