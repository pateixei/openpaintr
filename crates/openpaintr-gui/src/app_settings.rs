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
        super::storage::read_json(path)
    }

    pub fn save_at(&self, path: &Path) -> io::Result<()> {
        super::storage::write_json_atomic(path, self, super::storage::JsonWrite::PRETTY)
    }

    fn settings_path() -> io::Result<PathBuf> {
        super::storage::config_file("settings.json")
    }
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
}
