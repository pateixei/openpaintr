use crate::App;
use crate::CANVAS_ID;
use crate::LAYERS_ID;
use crate::MAX_OUTLINE_THICKNESS;
use crate::Tool;
use crate::app_settings::AaMode;
use crate::app_settings::GlobalSettings;
use crate::app_settings::TextStyle;
use crate::canvas::overlays::paint_selection_overlay;
use crate::clipboard;
use crate::dialogs::SaveOptionsDialog;
use crate::dialogs::WritePolicy;
use crate::editor::Editor;
use crate::editor::StrokeSpec;
use crate::file_actions::SaveOutcome;
use crate::file_actions::display_name;
use crate::file_actions::new_document;
use crate::file_actions::open_document;
use crate::file_actions::write_project_atomically;
use crate::geometry;
use crate::gradient_tool::GradientChannelMode;
use crate::gradient_tool::GradientParams;
use crate::gradient_tool::GradientRepeat;
use crate::gradient_tool::GradientSession;
use crate::gradient_tool::GradientShape;
use crate::history_budget::HistoryBudget;
use crate::history_budget::HistoryMemory;
use crate::i18n;
use crate::i18n::text as tr;
use crate::mouse_shortcuts;
use crate::mouse_shortcuts::MouseAction;
use crate::panels::dock::DockMode;
use crate::selection::Combine;
use crate::selection::Region;
use crate::selection::Selection;
use crate::selection::Shape;
use crate::session::ActiveSession;
use crate::session::CanvasResizeSession;
use crate::shortcuts;
use crate::shortcuts::Command;
use crate::shortcuts::Shortcuts;
use crate::text_tool;
use crate::text_tool::TextAlign;
use crate::text_tool::TextParams;
use crate::text_tool::TextSession;
use crate::theme::CARD_CORNER_RADIUS;
use crate::theme::Theme;
use crate::tolerance::AlphaMatchMode;
use crate::tolerance::FillPattern;
use crate::tolerance::StrokeBlend;
use crate::tools::controller as tools_controller;
use crate::tools::selecting::constrain_square_point;
use crate::transform::TransformTarget;
use crate::vector_tools::CurveKind;
use crate::vector_tools::DashPreset;
use crate::vector_tools::LineCapStyle;
use crate::vector_tools::LineCurveParams;
use crate::vector_tools::LineCurveSession;
use crate::vector_tools::ShapeFillMode;
use crate::vector_tools::ShapeKind;
use crate::vector_tools::ShapeParams;
use crate::vector_tools::ShapeSession;
use crate::view::ruler_rects;
use crate::widgets::pixels_to_color_image;
use crate::window_chrome;
use crate::{FLOAT_GAP, glass};
use eframe::egui;
use eframe::egui::Color32;
use eframe::egui::PointerButton;
use eframe::egui::Rect;
use eframe::egui::TextureHandle;
use eframe::egui::Vec2;
use eframe::egui::pos2;
use eframe::egui::vec2;
use openpaintr_codecs::{Codec, Registry, Value};
use openpaintr_core::BlendMode;
use openpaintr_core::Document;
use openpaintr_core::LayerProps;
use openpaintr_core::Pixel;
use openpaintr_core::{PngCompression, PngDepth};
use openpaintr_engine::files::{Opened, SaveFormat};
use std::fs::File;
use std::io;
use std::io::BufReader;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

/// The save dialog of `format` alone, which replaces its target as `policy`
/// says.
fn save_dialog(
    path: PathBuf,
    format: SaveFormat,
    policy: WritePolicy,
    document: &Document,
    ctx: &egui::Context,
) -> SaveOptionsDialog {
    let codec = Arc::clone(&format.codec);
    SaveOptionsDialog::new(path, format, vec![codec], policy, document, ctx)
}

/// Every built-in format the interface can write, offered by the save dialog.
fn all_writable() -> Vec<Arc<dyn Codec>> {
    let registry = Registry::builtin();
    registry
        .writable()
        .filter_map(|codec| registry.shared(codec.format().id))
        .collect()
}

/// A built-in format at its defaults.
fn built_in(id: &str) -> SaveFormat {
    SaveFormat::new(&Registry::builtin(), id).expect("built in")
}

fn pdn_format() -> SaveFormat {
    built_in("openpaintr.pdn")
}

fn png_format() -> SaveFormat {
    built_in("openpaintr.png")
}

fn pdn_with(effort: i64) -> SaveFormat {
    let mut format = pdn_format();
    let specs = format.codec.options();
    format
        .options
        .set(specs, "compression", Value::Integer(effort))
        .expect("effort");
    format
}

fn png_with(depth: PngDepth, compression: PngCompression) -> SaveFormat {
    let depth = match depth {
        PngDepth::Rgba32 => "rgba32",
        PngDepth::Rgb24White => "rgb24-white",
        PngDepth::Rgb24Black => "rgb24-black",
    };
    let compression = match compression {
        PngCompression::None => "none",
        PngCompression::Fast => "fast",
        PngCompression::Balanced => "balanced",
        PngCompression::High => "high",
    };
    let mut format = png_format();
    format.set_text("depth", depth).expect("depth");
    format
        .set_text("compression", compression)
        .expect("compression");
    format
}

mod color_exchange;
mod credits;
mod dock;
mod driver;
mod extension;
mod file_dialogs;
mod formats;
mod golden_color;
mod golden_files;
mod golden_gradient;
mod golden_history;
mod golden_layers;
mod golden_menus;
mod golden_parallel;
mod golden_platform;
mod golden_preview;
mod golden_resample;
mod golden_tools;
mod golden_vector;
mod layer_alert;
mod layers_card;
mod layout;
mod menus;
mod operations;
mod perf_baseline;
mod performance;
mod persistence;
mod preferences;
mod save_as;
mod selection;
mod system_fonts;
mod text_placement;
mod themes;
mod tools;
mod workflows;

use driver::*;
use performance::*;
