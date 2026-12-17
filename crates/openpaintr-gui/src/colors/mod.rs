#[cfg(test)]
mod tests;
mod ui;

pub(super) use ui::paint_color_swatch;
pub use ui::{
    PaletteAction, RIBBON_CONTENT_HEIGHT, RibbonOutput, format_hex, parse_hex, picker, ribbon,
};

use std::{
    io,
    path::{Path, PathBuf},
};

use eframe::egui::ecolor::Hsva;
use openpaintr_core::Pixel;

use crate::{
    i18n::{self, text as tr},
    storage::{self, UserFile},
};

const PALETTE_FILE: &str = "palette.txt";
/// The name used beside the executable by earlier versions.
const LEGACY_PALETTE_FILE: &str = "paleta.txt";

const DEFAULT_SWATCHES: [[u8; 4]; 32] = [
    [0, 0, 0, 255],
    [64, 64, 64, 255],
    [128, 128, 128, 255],
    [192, 192, 192, 255],
    [255, 255, 255, 255],
    [255, 0, 0, 255],
    [255, 106, 0, 255],
    [255, 216, 0, 255],
    [182, 255, 0, 255],
    [76, 255, 0, 255],
    [0, 255, 144, 255],
    [0, 255, 255, 255],
    [0, 148, 255, 255],
    [0, 38, 255, 255],
    [103, 75, 195, 255],
    [178, 0, 255, 255],
    [255, 0, 220, 255],
    [255, 0, 110, 255],
    [127, 0, 0, 255],
    [127, 51, 0, 255],
    [127, 106, 0, 255],
    [91, 127, 0, 255],
    [38, 127, 0, 255],
    [0, 127, 70, 255],
    [0, 127, 127, 255],
    [0, 74, 127, 255],
    [0, 19, 127, 255],
    [87, 0, 127, 255],
    [127, 0, 110, 255],
    [127, 0, 55, 255],
    [255, 178, 127, 255],
    [255, 255, 255, 0],
];

const PASTEL_SWATCHES: [[u8; 4]; 16] = [
    [248, 200, 220, 255],
    [255, 218, 185, 255],
    [255, 245, 186, 255],
    [204, 245, 204, 255],
    [186, 236, 247, 255],
    [203, 213, 248, 255],
    [221, 217, 248, 255],
    [242, 206, 247, 255],
    [224, 122, 152, 255],
    [238, 158, 110, 255],
    [228, 198, 95, 255],
    [116, 196, 134, 255],
    [102, 182, 214, 255],
    [122, 146, 222, 255],
    [154, 134, 242, 255],
    [194, 124, 212, 255],
];

const GRAYSCALE_SWATCHES: [[u8; 4]; 16] = [
    [0, 0, 0, 255],
    [17, 17, 17, 255],
    [34, 34, 34, 255],
    [51, 51, 51, 255],
    [68, 68, 68, 255],
    [85, 85, 85, 255],
    [102, 102, 102, 255],
    [119, 119, 119, 255],
    [136, 136, 136, 255],
    [153, 153, 153, 255],
    [170, 170, 170, 255],
    [187, 187, 187, 255],
    [204, 204, 204, 255],
    [221, 221, 221, 255],
    [238, 238, 238, 255],
    [255, 255, 255, 255],
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PalettePreset {
    Default,
    Pastel,
    Grayscale,
}

impl PalettePreset {
    pub const ALL: [Self; 3] = [Self::Default, Self::Pastel, Self::Grayscale];

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => tr("preset-default"),
            Self::Pastel => tr("pastel"),
            Self::Grayscale => tr("grayscale"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct EditableColor {
    pub(super) pixel: Pixel,
    pub(super) hsva: Hsva,
}

impl EditableColor {
    fn new(pixel: Pixel) -> Self {
        let [r, g, b, alpha] = pixel.0;
        let mut hsva = Hsva::from_srgb([r, g, b]);
        hsva.a = f32::from(alpha) / 255.0;
        Self { pixel, hsva }
    }

    fn set_alpha(&mut self, alpha: u8) {
        self.pixel.0[3] = alpha;
        self.hsva.a = f32::from(alpha) / 255.0;
    }

    pub(super) fn update_rgb(&mut self) {
        self.pixel.0[..3].copy_from_slice(&self.hsva.to_srgb());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RibbonSwatch {
    Custom,
    Black,
    White,
}

impl RibbonSwatch {
    pub(super) const ALL: [Self; 3] = [Self::Custom, Self::Black, Self::White];

    pub(super) fn label(self) -> &'static str {
        tr(match self {
            Self::Custom => "color-ribbon-custom",
            Self::Black => "color-ribbon-black",
            Self::White => "color-ribbon-white",
        })
    }
}

#[derive(Clone, Debug)]
pub struct ColorPalette {
    pub(super) primary_swatches: [EditableColor; 3],
    pub(super) selected_swatch: RibbonSwatch,
    pub(super) secondary: EditableColor,
    pub(super) editing_secondary: bool,
    pub expanded: bool,
    pub swatches: Vec<[u8; 4]>,
    pub(super) hex_draft: String,
    pub(super) hex_last: [u8; 4],
    palette_path: Option<PathBuf>,
    /// Kept as text: the palette is `Clone`.
    save_error: Option<String>,
}

/// Largest palette file that is read.
const PALETTE_LIMIT: u64 = 64 * 1024;

fn read_palette_text(path: &Path) -> io::Result<String> {
    let bytes = openpaintr_engine::files::read_capped(path, PALETTE_LIMIT)?;
    String::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

impl ColorPalette {
    /// The default palette, not saved anywhere.
    pub fn new(primary: [u8; 3], secondary: [u8; 3]) -> Self {
        Self::with_palette_file(primary, secondary, None)
    }

    /// The user's saved palette, which later changes update.
    pub fn from_user_files(primary: [u8; 3], secondary: [u8; 3]) -> Self {
        let file = storage::config_file(PALETTE_FILE).ok().map(|path| {
            storage::migrate(
                path,
                storage::legacy_file(
                    openpaintr_platform::UserDirectory::Config,
                    Some(LEGACY_PALETTE_FILE),
                    PALETTE_FILE,
                ),
                PALETTE_LIMIT,
            )
        });
        Self::with_palette_file(primary, secondary, file)
    }

    fn with_palette_file(primary: [u8; 3], secondary: [u8; 3], file: Option<UserFile>) -> Self {
        let (mut palette_path, read_from, save_error) = file.map_or((None, None, None), |file| {
            (
                Some(file.path),
                Some(file.read_from),
                file.migration_error.map(|error| error.to_string()),
            )
        });
        let loaded = match read_from.as_deref().map(read_palette_text) {
            Some(Ok(text)) => Some(Self::parse_palette_txt(&text)).filter(|s| !s.is_empty()),
            // Never overwrite a file that exists but could not be read.
            Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => {
                palette_path = None;
                None
            }
            _ => None,
        };
        let p_rgba = [primary[0], primary[1], primary[2], 255];
        Self {
            primary_swatches: [
                EditableColor::new(Pixel(p_rgba)),
                EditableColor::new(Pixel([0, 0, 0, 255])),
                EditableColor::new(Pixel([255, 255, 255, 255])),
            ],
            selected_swatch: RibbonSwatch::Custom,
            secondary: EditableColor::new(Pixel([secondary[0], secondary[1], secondary[2], 255])),
            editing_secondary: false,
            expanded: false,
            swatches: loaded.unwrap_or_else(|| DEFAULT_SWATCHES.to_vec()),
            hex_draft: format_hex(p_rgba),
            hex_last: p_rgba,
            palette_path,
            save_error,
        }
    }

    pub fn swap(&mut self) {
        let primary = self.primary_swatches[self.selected_swatch as usize];
        self.primary_swatches[RibbonSwatch::Custom as usize] = self.secondary;
        self.selected_swatch = RibbonSwatch::Custom;
        self.secondary = primary;
    }

    pub fn reset(&mut self) {
        self.primary_swatches[RibbonSwatch::Black as usize] =
            EditableColor::new(Pixel([0, 0, 0, 255]));
        self.primary_swatches[RibbonSwatch::White as usize] =
            EditableColor::new(Pixel([255, 255, 255, 255]));
        self.set_primary(Pixel([0, 0, 0, 255]));
        self.set_secondary(Pixel([255, 255, 255, 255]));
    }

    pub fn primary(&self) -> Pixel {
        self.primary_swatches[self.selected_swatch as usize].pixel
    }

    pub fn secondary(&self) -> Pixel {
        self.secondary.pixel
    }

    pub fn color(&self, secondary: bool) -> Pixel {
        if secondary {
            self.secondary()
        } else {
            self.primary()
        }
    }

    pub fn pair(&self, swapped: bool) -> (Pixel, Pixel) {
        if swapped {
            (self.secondary(), self.primary())
        } else {
            (self.primary(), self.secondary())
        }
    }

    pub fn set_primary(&mut self, px: Pixel) {
        self.primary_swatches[RibbonSwatch::Custom as usize] = EditableColor::new(px);
        self.selected_swatch = RibbonSwatch::Custom;
    }

    pub fn set_secondary(&mut self, px: Pixel) {
        self.secondary = EditableColor::new(px);
    }

    pub(super) fn set_primary_hue(&mut self, hue: f32) {
        self.selected_swatch = RibbonSwatch::Custom;
        self.editing_secondary = false;
        let color = &mut self.primary_swatches[RibbonSwatch::Custom as usize];
        color.hsva.h = hue.clamp(0.0, 1.0);
        if color.hsva.s < 0.02 {
            color.hsva.s = 1.0;
        }
        if color.hsva.v < 0.02 {
            color.hsva.v = 1.0;
        }
        color.update_rgb();
    }

    pub(super) fn active_color(&self) -> EditableColor {
        if self.editing_secondary {
            self.secondary
        } else {
            self.primary_swatches[self.selected_swatch as usize]
        }
    }

    pub(super) fn set_active_rgba(&mut self, rgba: [u8; 4]) {
        if self.active_color().pixel.0[..3] == rgba[..3] {
            self.set_active_alpha(rgba[3]);
        } else {
            *self.edit_active_color() = EditableColor::new(Pixel(rgba));
        }
    }

    pub(super) fn set_active_alpha(&mut self, alpha: u8) {
        let color = if self.editing_secondary {
            &mut self.secondary
        } else {
            &mut self.primary_swatches[self.selected_swatch as usize]
        };
        color.set_alpha(alpha);
    }

    pub(super) fn edit_active_color(&mut self) -> &mut EditableColor {
        if self.editing_secondary {
            return &mut self.secondary;
        }
        let color = self.primary_swatches[self.selected_swatch as usize];
        self.selected_swatch = RibbonSwatch::Custom;
        self.primary_swatches[RibbonSwatch::Custom as usize] = color;
        &mut self.primary_swatches[RibbonSwatch::Custom as usize]
    }

    pub fn apply_preset(&mut self, preset: PalettePreset) {
        self.swatches = match preset {
            PalettePreset::Default => DEFAULT_SWATCHES.to_vec(),
            PalettePreset::Pastel => PASTEL_SWATCHES.to_vec(),
            PalettePreset::Grayscale => GRAYSCALE_SWATCHES.to_vec(),
        };
        self.autosave();
    }

    pub fn add_current_swatch(&mut self) {
        let current = self.active_color().pixel.0;
        if !self.swatches.contains(&current) {
            self.swatches.push(current);
            self.autosave();
        }
    }

    pub fn parse_palette_txt(content: &str) -> Vec<[u8; 4]> {
        content
            .lines()
            .filter_map(|raw| {
                let line = raw.trim();
                if line.is_empty()
                    || line.starts_with(';')
                    || (line.starts_with('#') && line.len() != 7 && line.len() != 9)
                {
                    return None;
                }
                parse_hex(line)
            })
            .collect()
    }

    pub fn serialize_palette_txt(&self) -> String {
        let mut out = format!(
            "; {} (AARRGGBB)\n",
            i18n::logical_text("palette-file-comment")
        );
        for [r, g, b, a] in &self.swatches {
            out.push_str(&format!("{a:02X}{r:02X}{g:02X}{b:02X}\n"));
        }
        out
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        storage::ensure_parent_dir(path)?;
        storage::atomic_write_bytes(path, self.serialize_palette_txt().as_bytes(), true)
    }

    pub fn load_from(&mut self, path: &Path) -> io::Result<()> {
        let text = read_palette_text(path)?;
        let parsed = Self::parse_palette_txt(&text);
        if parsed.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                tr("palette-undefined"),
            ));
        }
        self.swatches = parsed;
        self.autosave();
        Ok(())
    }

    pub(super) fn autosave(&mut self) {
        if let Some(path) = &self.palette_path
            && let Err(error) = self.save_to(path)
        {
            self.save_error = Some(error.to_string());
        }
    }

    /// The latest failure to save or migrate the palette, once.
    pub fn take_save_error(&mut self) -> Option<String> {
        self.save_error.take()
    }
}
