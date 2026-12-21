//! The tool and the tool options the program starts with, kept between runs in
//! the settings file beside the global settings.
//!
//! Only a plain description is saved: every option is stored under a stable
//! identifier, each field is read on its own, and a value that is missing, of
//! the wrong type, or out of range falls back to the built-in default. The
//! keys of an older or newer file are kept when the file is written again.

use std::{io, path::Path};

use serde_json::{Map, Value};

use openpaintr_engine::{
    gradient_tool::{GradientChannelMode, GradientRepeat, GradientShape},
    selection::Combine,
    text_tool::TextAlign,
    tolerance::{AlphaMatchMode, FillPattern, StrokeBlend},
    vector_tools::{CurveKind, DashPreset, LineCapStyle, ShapeFillMode, ShapeKind},
};

use super::{MAX_BRUSH_DIAMETER, MAX_OUTLINE_THICKNESS, Tool, tool_settings::ToolSettings};

/// The settings file the tool defaults live in, next to the global settings.
const FILE_NAME: &str = "settings.json";
/// The key of the tool defaults inside that file.
const KEY: &str = "tool_defaults";
/// The largest distance between two stamps of the brush, in pixels.
const MAX_SPACING: u8 = 200;
/// The largest feather, tolerance, or hardness, in percent.
const MAX_PERCENT: u8 = 100;
/// The smallest and largest text size, in pixels.
const MIN_TEXT_SIZE: f32 = 6.0;
const MAX_TEXT_SIZE: f32 = 240.0;

/// A value kept under a stable identifier: never an index and never a
/// translated label, so a saved file means the same in every language and
/// after a label is reworded.
pub(super) trait EnumId: Copy + PartialEq + std::fmt::Debug {
    fn id(self) -> &'static str;
    fn from_id(id: &str) -> Option<Self>;
}

/// Implements [`EnumId`] for an enum, listing every variant so that adding one
/// without an identifier stops the build.
macro_rules! enum_ids {
    ($type:ty, [$($variant:ident => $id:literal),* $(,)?]) => {
        impl EnumId for $type {
            fn id(self) -> &'static str {
                match self {
                    $(Self::$variant => $id,)*
                }
            }

            fn from_id(id: &str) -> Option<Self> {
                let wanted = id;
                [$(Self::$variant,)*]
                    .into_iter()
                    .find(|value| value.id() == wanted)
            }
        }
    };
}

impl EnumId for Tool {
    fn id(self) -> &'static str {
        Tool::id(self)
    }

    fn from_id(id: &str) -> Option<Self> {
        Tool::from_id(id)
    }
}

enum_ids!(FillPattern, [
    Solid => "solid",
    Horizontal => "horizontal",
    Vertical => "vertical",
    DiagonalUp => "diagonal-up",
    DiagonalDown => "diagonal-down",
    Checker => "checker",
    Dots => "dots",
    Grid => "grid",
]);

enum_ids!(StrokeBlend, [
    Normal => "normal",
    Overwrite => "overwrite",
]);

enum_ids!(AlphaMatchMode, [
    Premultiplied => "premultiplied",
    Straight => "straight",
]);

enum_ids!(Combine, [
    Replace => "replace",
    Add => "add",
    Subtract => "subtract",
    Intersect => "intersect",
    Xor => "xor",
]);

enum_ids!(GradientShape, [
    Linear => "linear",
    LinearReflected => "linear-reflected",
    Diamond => "diamond",
    Radial => "radial",
    Conical => "conical",
    SpiralCw => "spiral-clockwise",
    SpiralCcw => "spiral-counterclockwise",
]);

enum_ids!(GradientRepeat, [
    None => "none",
    Wrap => "wrap",
    Reflect => "reflect",
]);

enum_ids!(GradientChannelMode, [
    Colors => "colors",
    Transparency => "transparency",
]);

enum_ids!(CurveKind, [
    CubicBezier => "cubic-bezier",
    Spline => "spline",
]);

enum_ids!(DashPreset, [
    Solid => "solid",
    Dash => "dash",
    Dot => "dot",
    DashDot => "dash-dot",
    DashDotDot => "dash-dot-dot",
]);

enum_ids!(LineCapStyle, [
    Flat => "flat",
    Round => "round",
    Square => "square",
    Arrow => "arrow",
    ArrowFilled => "arrow-filled",
]);

enum_ids!(ShapeFillMode, [
    Outline => "outline",
    Fill => "fill",
    Both => "both",
]);

enum_ids!(ShapeKind, [
    Rectangle => "rectangle",
    RoundedRect => "rounded-rect",
    Ellipse => "ellipse",
    Diamond => "diamond",
    Trapezoid => "trapezoid",
    Parallelogram => "parallelogram",
    Triangle => "triangle",
    RightTriangle => "right-triangle",
    Pentagon => "pentagon",
    Hexagon => "hexagon",
    Star4 => "star-4",
    Star5 => "star-5",
    Star6 => "star-6",
    ArrowRight => "arrow-right",
    ArrowLeft => "arrow-left",
    ArrowUp => "arrow-up",
    ArrowDown => "arrow-down",
    DoubleArrow => "double-arrow",
    Chevron => "chevron",
    CurvedArrow => "curved-arrow",
    BentArrow => "bent-arrow",
    UTurnArrow => "u-turn-arrow",
    PointingHand => "pointing-hand",
    PointerCursor => "pointer-cursor",
    LocationPin => "location-pin",
    Target => "target",
    Heart => "heart",
    Lightning => "lightning",
    Cross => "cross",
    Checkmark => "checkmark",
    XMark => "x-mark",
    Prohibition => "prohibition",
    Warning => "warning",
    CalloutRect => "callout-rect",
    CalloutOval => "callout-oval",
    ThoughtCallout => "thought-callout",
    Starburst => "starburst",
    CurlyBrace => "curly-brace",
    Freeform => "freeform",
]);

enum_ids!(TextAlign, [
    Left => "left",
    Center => "center",
    Right => "right",
]);

/// The options several tools share. They are saved once here and read by every
/// tool, so the Gradient, Line and Curve, Shape, and Text options cannot
/// disagree with them.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SharedOptions {
    pub(super) diameter: u32,
    pub(super) pencil_diameter: u32,
    pub(super) hardness: u8,
    pub(super) spacing: u8,
    pub(super) fill_pattern: FillPattern,
    pub(super) stroke_blend: StrokeBlend,
    pub(super) shape_thickness: u32,
    pub(super) color_tolerance: u8,
    pub(super) alpha_match: AlphaMatchMode,
    pub(super) wand_contiguous: bool,
    pub(super) wand_composite: bool,
    pub(super) bucket_contiguous: bool,
    pub(super) bucket_composite: bool,
    pub(super) eyedropper_composite: bool,
    pub(super) eyedropper_stay: bool,
}

/// The options of the tools that make a selection.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SelectionOptions {
    pub(super) combine: Combine,
    pub(super) feather: u8,
}

/// The options of the Gradient tool that are its own; its blend is the shared
/// [`SharedOptions::stroke_blend`].
#[derive(Clone, Debug, PartialEq)]
pub(super) struct GradientOptions {
    pub(super) shape: GradientShape,
    pub(super) repeat: GradientRepeat,
    pub(super) channel_mode: GradientChannelMode,
    pub(super) dither: bool,
}

/// The options of the Line and Curve tool that are its own; its thickness and
/// blend are the shared ones.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LineCurveOptions {
    pub(super) kind: CurveKind,
    pub(super) dash: DashPreset,
    pub(super) start_cap: LineCapStyle,
    pub(super) end_cap: LineCapStyle,
}

/// The options of the Shapes tool that are its own; its thickness, pattern and
/// blend are the shared ones.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ShapeOptions {
    pub(super) kind: ShapeKind,
    pub(super) fill_mode: ShapeFillMode,
    pub(super) corner_radius: f32,
}

/// The options of the Text tool that are its own; its blend is the shared one
/// and its rendering style stays in the global settings.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TextOptions {
    pub(super) family: Option<String>,
    pub(super) size_px: f32,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) underline: bool,
    pub(super) strikethrough: bool,
    pub(super) align: TextAlign,
}

/// The tool and the tool options the program starts with.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ToolDefaults {
    pub(super) startup_tool: Tool,
    pub(super) shared: SharedOptions,
    pub(super) selection: SelectionOptions,
    pub(super) gradient: GradientOptions,
    pub(super) line_curve: LineCurveOptions,
    pub(super) shape: ShapeOptions,
    pub(super) text: TextOptions,
}

impl Default for ToolDefaults {
    /// The tool and options the program ships with.
    fn default() -> Self {
        Self::from_settings(Tool::Brush, &ToolSettings::default())
    }
}

impl ToolDefaults {
    /// The defaults that hold `settings` now, with `startup_tool` chosen for
    /// the next start.
    pub(super) fn from_settings(startup_tool: Tool, settings: &ToolSettings) -> Self {
        Self {
            startup_tool,
            shared: SharedOptions {
                diameter: settings.diameter,
                pencil_diameter: settings.pencil_diameter,
                hardness: settings.hardness,
                spacing: settings.spacing,
                fill_pattern: settings.fill_pattern,
                stroke_blend: settings.stroke_blend,
                shape_thickness: settings.shape_thickness,
                color_tolerance: settings.color_tolerance,
                alpha_match: settings.alpha_match,
                wand_contiguous: settings.wand_contiguous,
                wand_composite: settings.wand_composite,
                bucket_contiguous: settings.bucket_contiguous,
                bucket_composite: settings.bucket_composite,
                eyedropper_composite: settings.eyedropper_composite,
                eyedropper_stay: settings.eyedropper_stay,
            },
            selection: SelectionOptions {
                combine: settings.selection_combine,
                feather: settings.selection_feather,
            },
            gradient: GradientOptions {
                shape: settings.gradient.shape,
                repeat: settings.gradient.repeat,
                channel_mode: settings.gradient.channel_mode,
                dither: settings.gradient.dither,
            },
            line_curve: LineCurveOptions {
                kind: settings.line_curve.kind,
                dash: settings.line_curve.dash,
                start_cap: settings.line_curve.start_cap,
                end_cap: settings.line_curve.end_cap,
            },
            shape: ShapeOptions {
                kind: settings.shape.kind,
                fill_mode: settings.shape.fill_mode,
                corner_radius: settings.shape.corner_radius,
            },
            text: TextOptions {
                family: (!settings.text.family.is_empty()).then(|| settings.text.family.clone()),
                size_px: settings.text.size_px,
                bold: settings.text.bold,
                italic: settings.text.italic,
                underline: settings.text.underline,
                strikethrough: settings.text.strikethrough,
                align: settings.text.align,
            },
        }
    }

    /// Starts `settings` from these defaults. The family comes from
    /// `legacy_text_family`, the file older versions kept, when no family is
    /// saved here.
    pub(super) fn apply_to(&self, settings: &mut ToolSettings, legacy_text_family: Option<&str>) {
        settings.diameter = self.shared.diameter;
        settings.pencil_diameter = self.shared.pencil_diameter;
        settings.hardness = self.shared.hardness;
        settings.spacing = self.shared.spacing;
        settings.fill_pattern = self.shared.fill_pattern;
        settings.stroke_blend = self.shared.stroke_blend;
        settings.shape_thickness = self.shared.shape_thickness;
        settings.color_tolerance = self.shared.color_tolerance;
        settings.alpha_match = self.shared.alpha_match;
        settings.wand_contiguous = self.shared.wand_contiguous;
        settings.wand_composite = self.shared.wand_composite;
        settings.bucket_contiguous = self.shared.bucket_contiguous;
        settings.bucket_composite = self.shared.bucket_composite;
        settings.eyedropper_composite = self.shared.eyedropper_composite;
        settings.eyedropper_stay = self.shared.eyedropper_stay;
        settings.selection_combine = self.selection.combine;
        settings.selection_feather = self.selection.feather;
        settings.gradient.shape = self.gradient.shape;
        settings.gradient.repeat = self.gradient.repeat;
        settings.gradient.channel_mode = self.gradient.channel_mode;
        settings.gradient.dither = self.gradient.dither;
        settings.line_curve.kind = self.line_curve.kind;
        settings.line_curve.dash = self.line_curve.dash;
        settings.line_curve.start_cap = self.line_curve.start_cap;
        settings.line_curve.end_cap = self.line_curve.end_cap;
        settings.shape.kind = self.shape.kind;
        settings.shape.fill_mode = self.shape.fill_mode;
        settings.shape.corner_radius = self.shape.corner_radius;
        settings.text.size_px = self.text.size_px;
        settings.text.bold = self.text.bold;
        settings.text.italic = self.text.italic;
        settings.text.underline = self.text.underline;
        settings.text.strikethrough = self.text.strikethrough;
        settings.text.align = self.text.align;
        let family = self
            .text
            .family
            .as_deref()
            .or(legacy_text_family)
            .filter(|family| !family.is_empty());
        if let Some(family) = family {
            settings.text.family = family.to_owned();
        }
    }

    /// Takes the options `settings` holds now, keeping the tool the next start
    /// opens.
    pub(super) fn capture_options(&mut self, settings: &ToolSettings) {
        let tool = self.startup_tool;
        *self = Self::from_settings(tool, settings);
    }

    /// Reads the saved defaults, or the built-in ones when the file cannot be
    /// read or does not hold them.
    pub(super) fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        super::storage::config_file(FILE_NAME)
            .and_then(|path| Self::load_at(&path))
            .unwrap_or_default()
    }

    /// Reads the defaults `path` holds. Every field stands on its own: a
    /// missing, wrongly typed, or out-of-range value keeps the built-in
    /// default for that field alone.
    pub(super) fn load_at(path: &Path) -> io::Result<Self> {
        let root = super::storage::read_json::<Value>(path)?;
        let saved = root.get(KEY).and_then(Value::as_object);
        let builtin = Self::default();
        Ok(Self {
            startup_tool: choice(
                saved.and_then(|map| map.get("startup_tool")),
                builtin.startup_tool,
            ),
            shared: SharedOptions::load(section(saved, "shared"), &builtin.shared),
            selection: SelectionOptions::load(section(saved, "selection"), &builtin.selection),
            gradient: GradientOptions::load(section(saved, "gradient"), &builtin.gradient),
            line_curve: LineCurveOptions::load(section(saved, "line_curve"), &builtin.line_curve),
            shape: ShapeOptions::load(section(saved, "shape"), &builtin.shape),
            text: TextOptions::load(section(saved, "text"), &builtin.text),
        })
    }

    /// Writes the defaults to the settings file. A failure keeps them in
    /// effect for this run.
    pub(super) fn save(&self) -> io::Result<()> {
        if cfg!(test) {
            return Ok(());
        }
        self.save_at(&super::storage::config_file(FILE_NAME)?)
    }

    /// Writes the defaults into `path`, keeping every key the file already
    /// holds, at the top level and inside the objects written here.
    pub(super) fn save_at(&self, path: &Path) -> io::Result<()> {
        let mut map = match super::storage::read_json::<Value>(path) {
            Ok(Value::Object(existing)) => existing,
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "settings root must be a JSON object",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Map::new(),
            Err(error) => return Err(error),
        };
        merge(&mut map, KEY, self.value());
        super::storage::write_json_atomic(
            path,
            &Value::Object(map),
            super::storage::JsonWrite::PRETTY,
        )
    }

    /// These defaults as the JSON object the settings file holds.
    fn value(&self) -> Value {
        object(vec![
            (
                "startup_tool",
                Value::String(self.startup_tool.id().to_owned()),
            ),
            ("shared", self.shared.value()),
            ("selection", self.selection.value()),
            ("gradient", self.gradient.value()),
            ("line_curve", self.line_curve.value()),
            ("shape", self.shape.value()),
            ("text", self.text.value()),
        ])
    }
}

impl SharedOptions {
    fn load(section: Option<&Map<String, Value>>, default: &Self) -> Self {
        let get = |key| section.and_then(|map| map.get(key));
        Self {
            diameter: int_u32(get("diameter"), default.diameter, 1, MAX_BRUSH_DIAMETER),
            pencil_diameter: int_u32(
                get("pencil_diameter"),
                default.pencil_diameter,
                1,
                MAX_BRUSH_DIAMETER,
            ),
            hardness: int_u8(get("hardness"), default.hardness, 0, MAX_PERCENT),
            spacing: int_u8(get("spacing"), default.spacing, 1, MAX_SPACING),
            fill_pattern: choice(get("fill_pattern"), default.fill_pattern),
            stroke_blend: choice(get("stroke_blend"), default.stroke_blend),
            shape_thickness: int_u32(
                get("shape_thickness"),
                default.shape_thickness,
                1,
                MAX_OUTLINE_THICKNESS,
            ),
            color_tolerance: int_u8(
                get("color_tolerance"),
                default.color_tolerance,
                0,
                MAX_PERCENT,
            ),
            alpha_match: choice(get("alpha_match"), default.alpha_match),
            wand_contiguous: flag(get("wand_contiguous"), default.wand_contiguous),
            wand_composite: flag(get("wand_composite"), default.wand_composite),
            bucket_contiguous: flag(get("bucket_contiguous"), default.bucket_contiguous),
            bucket_composite: flag(get("bucket_composite"), default.bucket_composite),
            eyedropper_composite: flag(get("eyedropper_composite"), default.eyedropper_composite),
            eyedropper_stay: flag(get("eyedropper_stay"), default.eyedropper_stay),
        }
    }

    fn value(&self) -> Value {
        object(vec![
            ("diameter", Value::from(self.diameter)),
            ("pencil_diameter", Value::from(self.pencil_diameter)),
            ("hardness", Value::from(self.hardness)),
            ("spacing", Value::from(self.spacing)),
            ("fill_pattern", string(self.fill_pattern.id())),
            ("stroke_blend", string(self.stroke_blend.id())),
            ("shape_thickness", Value::from(self.shape_thickness)),
            ("color_tolerance", Value::from(self.color_tolerance)),
            ("alpha_match", string(self.alpha_match.id())),
            ("wand_contiguous", Value::from(self.wand_contiguous)),
            ("wand_composite", Value::from(self.wand_composite)),
            ("bucket_contiguous", Value::from(self.bucket_contiguous)),
            ("bucket_composite", Value::from(self.bucket_composite)),
            (
                "eyedropper_composite",
                Value::from(self.eyedropper_composite),
            ),
            ("eyedropper_stay", Value::from(self.eyedropper_stay)),
        ])
    }
}

impl SelectionOptions {
    fn load(section: Option<&Map<String, Value>>, default: &Self) -> Self {
        let get = |key| section.and_then(|map| map.get(key));
        Self {
            combine: choice(get("combine"), default.combine),
            feather: int_u8(get("feather"), default.feather, 0, MAX_PERCENT),
        }
    }

    fn value(&self) -> Value {
        object(vec![
            ("combine", string(self.combine.id())),
            ("feather", Value::from(self.feather)),
        ])
    }
}

impl GradientOptions {
    fn load(section: Option<&Map<String, Value>>, default: &Self) -> Self {
        let get = |key| section.and_then(|map| map.get(key));
        Self {
            shape: choice(get("shape"), default.shape),
            repeat: choice(get("repeat"), default.repeat),
            channel_mode: choice(get("channel_mode"), default.channel_mode),
            dither: flag(get("dither"), default.dither),
        }
    }

    fn value(&self) -> Value {
        object(vec![
            ("shape", string(self.shape.id())),
            ("repeat", string(self.repeat.id())),
            ("channel_mode", string(self.channel_mode.id())),
            ("dither", Value::from(self.dither)),
        ])
    }
}

impl LineCurveOptions {
    fn load(section: Option<&Map<String, Value>>, default: &Self) -> Self {
        let get = |key| section.and_then(|map| map.get(key));
        Self {
            kind: choice(get("kind"), default.kind),
            dash: choice(get("dash"), default.dash),
            start_cap: choice(get("start_cap"), default.start_cap),
            end_cap: choice(get("end_cap"), default.end_cap),
        }
    }

    fn value(&self) -> Value {
        object(vec![
            ("kind", string(self.kind.id())),
            ("dash", string(self.dash.id())),
            ("start_cap", string(self.start_cap.id())),
            ("end_cap", string(self.end_cap.id())),
        ])
    }
}

impl ShapeOptions {
    fn load(section: Option<&Map<String, Value>>, default: &Self) -> Self {
        let get = |key| section.and_then(|map| map.get(key));
        Self {
            kind: choice(get("kind"), default.kind),
            fill_mode: choice(get("fill_mode"), default.fill_mode),
            corner_radius: number_f32(get("corner_radius"), default.corner_radius, 0.0, f32::MAX),
        }
    }

    fn value(&self) -> Value {
        object(vec![
            ("kind", string(self.kind.id())),
            ("fill_mode", string(self.fill_mode.id())),
            ("corner_radius", json_number(self.corner_radius)),
        ])
    }
}

impl TextOptions {
    fn load(section: Option<&Map<String, Value>>, default: &Self) -> Self {
        let get = |key| section.and_then(|map| map.get(key));
        Self {
            family: text(get("family")).or_else(|| default.family.clone()),
            size_px: number_f32(
                get("size_px"),
                default.size_px,
                MIN_TEXT_SIZE,
                MAX_TEXT_SIZE,
            ),
            bold: flag(get("bold"), default.bold),
            italic: flag(get("italic"), default.italic),
            underline: flag(get("underline"), default.underline),
            strikethrough: flag(get("strikethrough"), default.strikethrough),
            align: choice(get("align"), default.align),
        }
    }

    fn value(&self) -> Value {
        object(vec![
            (
                "family",
                self.family
                    .as_deref()
                    .map_or(Value::Null, |family| Value::String(family.to_owned())),
            ),
            ("size_px", json_number(self.size_px)),
            ("bold", Value::from(self.bold)),
            ("italic", Value::from(self.italic)),
            ("underline", Value::from(self.underline)),
            ("strikethrough", Value::from(self.strikethrough)),
            ("align", string(self.align.id())),
        ])
    }
}

/// A JSON object from `(key, value)` pairs.
fn object(pairs: Vec<(&'static str, Value)>) -> Value {
    Value::Object(
        pairs
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

fn string(id: &'static str) -> Value {
    Value::String(id.to_owned())
}

/// A JSON number that stays a number even when it has no fraction, so `2.0`
/// is written as `2.0` and not rejected as an integer.
fn json_number(value: f32) -> Value {
    Value::from(value as f64)
}

/// The object the section `key` holds inside `root`, when it is one.
fn section<'a>(root: Option<&'a Map<String, Value>>, key: &str) -> Option<&'a Map<String, Value>> {
    root?.get(key).and_then(Value::as_object)
}

/// The value the identifier `id` names, or `default` when it names none.
fn choice<T: EnumId>(value: Option<&Value>, default: T) -> T {
    value
        .and_then(Value::as_str)
        .and_then(T::from_id)
        .unwrap_or(default)
}

/// A flag; anything else keeps `default`.
fn flag(value: Option<&Value>, default: bool) -> bool {
    value.and_then(Value::as_bool).unwrap_or(default)
}

/// A family name; an absent, empty, or wrongly typed value keeps `default`.
fn text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|family| !family.is_empty())
        .map(str::to_owned)
}

/// A whole number clamped to `min..=max`; a missing, negative, fractional, or
/// wrongly typed value keeps `default`, and one larger than the type holds is
/// clamped to `max`.
fn int_u32(value: Option<&Value>, default: u32, min: u32, max: u32) -> u32 {
    value
        .and_then(Value::as_u64)
        .map(|value| u64::min(value, u64::from(u32::MAX)) as u32)
        .map(|value| value.clamp(min, max))
        .unwrap_or(default)
}

/// A whole number clamped to `min..=max`; a missing, negative, fractional, or
/// wrongly typed value keeps `default`, and one larger than the type holds is
/// clamped to `max`.
fn int_u8(value: Option<&Value>, default: u8, min: u8, max: u8) -> u8 {
    value
        .and_then(Value::as_u64)
        .map(|value| u64::min(value, u64::from(u8::MAX)) as u8)
        .map(|value| value.clamp(min, max))
        .unwrap_or(default)
}

/// A number clamped to `min..=max`; a missing, not finite, or wrongly typed
/// value keeps `default`.
fn number_f32(value: Option<&Value>, default: f32, min: f32, max: f32) -> f32 {
    value
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .map(|value| (value as f32).clamp(min, max))
        .unwrap_or(default)
}

/// Writes `value` at `key` of `target`, keeping the keys of the objects it
/// replaces that `value` does not have.
fn merge(target: &mut Map<String, Value>, key: &str, value: Value) {
    match (target.get_mut(key), value) {
        (Some(Value::Object(existing)), Value::Object(incoming)) => {
            for (key, value) in incoming {
                merge(existing, &key, value);
            }
        }
        (_, value) => {
            target.insert(key.to_owned(), value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::Shape;
    use crate::tool_settings::ToolSettings;
    use openpaintr_engine::{
        gradient_tool::{GradientChannelMode, GradientParams, GradientRepeat, GradientShape},
        selection::Combine,
        text_tool::{TextAlign, TextParams},
        tolerance::{AlphaMatchMode, FillPattern, StrokeBlend},
        vector_tools::{
            CurveKind, DashPreset, LineCapStyle, LineCurveParams, ShapeFillMode, ShapeKind,
            ShapeParams,
        },
    };
    use std::io;

    /// Defaults with every option changed, so that a round trip cannot miss a
    /// field it does not read back.
    fn edited() -> ToolDefaults {
        let settings = ToolSettings {
            diameter: 40,
            pencil_diameter: 3,
            hardness: 60,
            spacing: 33,
            fill_pattern: FillPattern::Dots,
            stroke_blend: StrokeBlend::Overwrite,
            selection_combine: Combine::Xor,
            selection_feather: 12,
            color_tolerance: 70,
            alpha_match: AlphaMatchMode::Straight,
            wand_contiguous: false,
            wand_composite: true,
            bucket_contiguous: false,
            bucket_composite: true,
            eyedropper_composite: true,
            eyedropper_stay: false,
            shape_thickness: 9,
            gradient: GradientParams {
                shape: GradientShape::SpiralCcw,
                repeat: GradientRepeat::Reflect,
                channel_mode: GradientChannelMode::Transparency,
                dither: true,
                ..GradientParams::default()
            },
            line_curve: LineCurveParams {
                kind: CurveKind::Spline,
                dash: DashPreset::DashDotDot,
                start_cap: LineCapStyle::Arrow,
                end_cap: LineCapStyle::ArrowFilled,
                ..LineCurveParams::default()
            },
            shape: ShapeParams {
                kind: ShapeKind::Star5,
                fill_mode: ShapeFillMode::Fill,
                corner_radius: 14.5,
                ..ShapeParams::default()
            },
            text: TextParams {
                family: "Serif".to_owned(),
                size_px: 42.0,
                bold: true,
                italic: true,
                underline: true,
                strikethrough: true,
                align: TextAlign::Right,
                ..TextParams::default()
            },
            ..ToolSettings::default()
        };
        ToolDefaults::from_settings(Tool::Select(Shape::Ellipse), &settings)
    }

    fn write(path: &Path, json: &str) -> io::Result<()> {
        std::fs::write(path, json)
    }

    #[test]
    fn every_option_survives_the_settings_file() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");
        let defaults = edited();
        defaults.save_at(&path)?;
        assert_eq!(ToolDefaults::load_at(&path)?, defaults);

        // The startup tool is the tool the next start opens.
        let loaded = ToolDefaults::load_at(&path)?;
        assert_eq!(loaded.startup_tool, Tool::Select(Shape::Ellipse));

        // And it starts the options it holds.
        let mut settings = ToolSettings::default();
        loaded.apply_to(&mut settings, None);
        assert_eq!(settings.diameter, 40);
        assert_eq!(settings.shape.corner_radius, 14.5);
        assert_eq!(settings.text.family, "Serif");
        assert_eq!(settings.text.align, TextAlign::Right);
        Ok(())
    }

    #[test]
    fn saving_keeps_every_key_an_older_or_newer_file_holds() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");
        write(
            &path,
            r#"{
                "theme": "dark",
                "antialiasing": "ssaa4x4",
                "future_flag": 42,
                "tool_defaults": {
                    "startup_tool": "brush",
                    "unknown_at_the_top": true,
                    "shared": { "diameter": 8, "shared_future": "kept" },
                    "gradient": { "gradient_future": 1 },
                    "text": { "text_future": [1, 2] },
                    "selection": {},
                    "line_curve": {},
                    "shape": {}
                }
            }"#,
        )?;
        let defaults = edited();
        defaults.save_at(&path)?;
        let raw: Value = super::super::storage::read_json(&path)?;

        // The keys of the global settings and of versions newer than this one.
        assert_eq!(raw["theme"], "dark");
        assert_eq!(raw["antialiasing"], "ssaa4x4");
        assert_eq!(raw["future_flag"], 42);
        assert_eq!(raw["tool_defaults"]["unknown_at_the_top"], true);
        assert_eq!(raw["tool_defaults"]["shared"]["shared_future"], "kept");
        assert_eq!(raw["tool_defaults"]["gradient"]["gradient_future"], 1);
        assert_eq!(
            raw["tool_defaults"]["text"]["text_future"],
            serde_json::json!([1, 2])
        );
        // What was written replaces what the file held.
        assert_eq!(raw["tool_defaults"]["shared"]["diameter"], 40);
        assert_eq!(raw["tool_defaults"]["startup_tool"], "ellipse-select");

        // The global settings still read their own keys from the same file.
        let settings = super::super::app_settings::GlobalSettings::load_at(&path)?;
        assert_eq!(settings.theme, super::super::theme::Theme::Dark);
        assert_eq!(
            settings.antialiasing,
            super::super::app_settings::AaMode::Ssaa4x4
        );

        // A file that does not exist yet is written from scratch.
        let fresh = dir.path().join("nested").join("settings.json");
        defaults.save_at(&fresh)?;
        assert_eq!(ToolDefaults::load_at(&fresh)?, defaults);
        Ok(())
    }

    #[test]
    fn one_broken_field_leaves_its_neighbors_alone() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");
        write(
            &path,
            r#"{
                "tool_defaults": {
                    "startup_tool": "a-tool-that-no-longer-exists",
                    "shared": { "diameter": "wide", "hardness": 55, "fill_pattern": 7 },
                    "gradient": { "shape": ["radial"], "dither": true },
                    "text": { "size_px": "large" }
                }
            }"#,
        )?;
        let loaded = ToolDefaults::load_at(&path)?;
        let builtin = ToolDefaults::default();
        assert_eq!(loaded.startup_tool, builtin.startup_tool);
        assert_eq!(loaded.shared.diameter, builtin.shared.diameter);
        assert_eq!(loaded.shared.fill_pattern, builtin.shared.fill_pattern);
        assert_eq!(loaded.shared.hardness, 55);
        assert_eq!(loaded.gradient.shape, builtin.gradient.shape);
        assert!(loaded.gradient.dither);
        assert_eq!(loaded.text.size_px, builtin.text.size_px);

        // A section of the wrong type, a file without the section, and a file
        // that is not an object all fall back the same way.
        for json in [
            r#"{"tool_defaults": []}"#,
            r#"{"tool_defaults": null}"#,
            "{}",
            r#"{"tool_defaults": {"shared": 5}}"#,
        ] {
            write(&path, json)?;
            assert_eq!(ToolDefaults::load_at(&path)?, builtin, "{json}");
        }

        // A file that cannot be read at all is an error, never a silent default.
        write(&path, "{not json")?;
        assert!(ToolDefaults::load_at(&path).is_err());
        Ok(())
    }

    #[test]
    fn numbers_outside_the_tools_limits_are_clamped() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");
        write(
            &path,
            r#"{
                "tool_defaults": {
                    "shared": {
                        "diameter": 100000,
                        "pencil_diameter": -4,
                        "hardness": 255,
                        "spacing": 0,
                        "shape_thickness": 5000,
                        "color_tolerance": 900
                    },
                    "selection": { "feather": 100000 },
                    "shape": { "corner_radius": -5.0 },
                    "text": { "size_px": 4000.0 }
                }
            }"#,
        )?;
        let loaded = ToolDefaults::load_at(&path)?;
        assert_eq!(loaded.shared.diameter, MAX_BRUSH_DIAMETER);
        assert_eq!(loaded.shared.pencil_diameter, 1);
        assert_eq!(loaded.shared.hardness, MAX_PERCENT);
        assert_eq!(loaded.shared.spacing, 1);
        assert_eq!(loaded.shared.shape_thickness, MAX_OUTLINE_THICKNESS);
        assert_eq!(loaded.shared.color_tolerance, MAX_PERCENT);
        assert_eq!(loaded.selection.feather, MAX_PERCENT);
        assert_eq!(loaded.shape.corner_radius, 0.0);
        assert_eq!(loaded.text.size_px, MAX_TEXT_SIZE);

        // A number that is not a number, and one JSON cannot even hold, keep
        // the built-in default.
        assert_eq!(
            number_f32(
                Some(&Value::from(f64::NAN)),
                28.0,
                MIN_TEXT_SIZE,
                MAX_TEXT_SIZE
            ),
            28.0
        );
        assert_eq!(
            number_f32(
                Some(&Value::from(f64::INFINITY)),
                28.0,
                MIN_TEXT_SIZE,
                MAX_TEXT_SIZE
            ),
            28.0
        );
        assert_eq!(
            number_f32(
                Some(&Value::String("12".to_owned())),
                28.0,
                MIN_TEXT_SIZE,
                MAX_TEXT_SIZE
            ),
            28.0
        );
        // Whole numbers written as JSON floats are read as they are.
        write(&path, r#"{"tool_defaults": {"text": {"size_px": 33.0}}}"#)?;
        assert_eq!(ToolDefaults::load_at(&path)?.text.size_px, 33.0);
        Ok(())
    }

    #[test]
    fn the_saved_family_wins_over_the_one_text_json_kept() {
        let mut settings = ToolSettings::default();
        settings.text.family = "Whatever".to_owned();

        let none = ToolDefaults {
            text: TextOptions {
                family: None,
                ..ToolDefaults::default().text
            },
            ..ToolDefaults::default()
        };
        // Nothing saved here: the family of `text.json` is used.
        none.apply_to(&mut settings, Some("Legacy"));
        assert_eq!(settings.text.family, "Legacy");
        // Neither saved: what the tool holds now stays.
        none.apply_to(&mut settings, None);
        assert_eq!(settings.text.family, "Legacy");
        // The family built into the program wins over `text.json`.
        ToolDefaults::default().apply_to(&mut settings, Some("Legacy"));
        assert_eq!(settings.text.family, TextParams::default().family);
        // A saved family wins over `text.json`, which is left on disk.
        let saved = ToolDefaults {
            text: TextOptions {
                family: Some("Saved".to_owned()),
                ..ToolDefaults::default().text
            },
            ..ToolDefaults::default()
        };
        saved.apply_to(&mut settings, Some("Legacy"));
        assert_eq!(settings.text.family, "Saved");
        // An empty family is no family.
        let empty = ToolDefaults {
            text: TextOptions {
                family: Some(String::new()),
                ..ToolDefaults::default().text
            },
            ..ToolDefaults::default()
        };
        empty.apply_to(&mut settings, Some("Legacy"));
        assert_eq!(settings.text.family, "Saved");
        assert_eq!(
            ToolDefaults::from_settings(Tool::Text, &ToolSettings::default())
                .text
                .family
                .as_deref(),
            Some(TextParams::default().family.as_str())
        );
    }

    #[test]
    fn the_shared_options_are_saved_once() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");
        edited().save_at(&path)?;
        let raw: Value = super::super::storage::read_json(&path)?;
        let defaults = raw
            .get(KEY)
            .and_then(Value::as_object)
            .expect("the section");
        assert!(defaults.get("shared").is_some());
        for section in ["gradient", "shape", "line_curve", "text"] {
            let object = defaults[section].as_object().expect("a section");
            for key in ["blend", "thickness", "pattern"] {
                assert!(
                    object.get(key).is_none(),
                    "{section}.{key} duplicates the shared option"
                );
            }
        }
        assert!(
            defaults["shape"]
                .as_object()
                .is_some_and(|object| object.get("corner_radius").is_some())
        );
        // The saved defaults hold every option, so applying them covers all of
        // the tools' options.
        let mut settings = ToolSettings::default();
        ToolDefaults::load_at(&path)?.apply_to(&mut settings, None);
        let captured = ToolDefaults::from_settings(Tool::Brush, &settings);
        assert_eq!(captured.startup_tool, Tool::Brush);
        assert_eq!(
            ToolDefaults::load_at(&path)?,
            edited(),
            "the saved defaults hold every option"
        );
        Ok(())
    }

    #[test]
    fn capturing_the_current_options_keeps_the_startup_tool() {
        let mut defaults = ToolDefaults {
            startup_tool: Tool::Zoom,
            ..ToolDefaults::default()
        };
        let settings = ToolSettings {
            diameter: 21,
            selection_feather: 7,
            ..ToolSettings::default()
        };
        defaults.capture_options(&settings);
        assert_eq!(defaults.startup_tool, Tool::Zoom);
        assert_eq!(defaults.shared.diameter, 21);
        assert_eq!(defaults.selection.feather, 7);
    }

    #[test]
    fn every_identifier_is_stable_and_names_its_value_back() {
        every_variant_has_an_id(&Tool::ALL);
        every_variant_has_an_id(&FillPattern::ALL);
        every_variant_has_an_id(&StrokeBlend::ALL);
        every_variant_has_an_id(&AlphaMatchMode::ALL);
        every_variant_has_an_id(&Combine::ALL);
        every_variant_has_an_id(&GradientShape::ALL);
        every_variant_has_an_id(&GradientRepeat::ALL);
        every_variant_has_an_id(&GradientChannelMode::ALL);
        every_variant_has_an_id(&CurveKind::ALL);
        every_variant_has_an_id(&DashPreset::ALL);
        every_variant_has_an_id(&LineCapStyle::ALL);
        every_variant_has_an_id(&ShapeFillMode::ALL);
        every_variant_has_an_id(&ShapeKind::ALL);
        every_variant_has_an_id(&TextAlign::ALL);
        for id in ["", "Brush", "solid color", "0", "BRUSH"] {
            assert_eq!(Tool::from_id(id), None, "{id}");
            assert_eq!(<FillPattern as EnumId>::from_id(id), None, "{id}");
        }
        // The tools' identifiers are the ones the settings file holds.
        assert_eq!(Tool::Brush.id(), "brush");
        assert_eq!(Tool::Select(Shape::Rectangle).id(), "rectangle-select");
        assert_eq!(Tool::Wand.id(), "magic-wand");
    }

    /// Every value of every tool or option has an identifier of its own, and
    /// that identifier names it back.
    fn every_variant_has_an_id<T: EnumId>(all: &[T]) {
        let mut found: Vec<&str> = Vec::new();
        for value in all.iter().copied() {
            let id = value.id();
            assert!(!found.contains(&id), "{id} names two values");
            assert_eq!(T::from_id(id), Some(value), "{value:?}");
            found.push(id);
        }
        assert_eq!(found.len(), all.len());
    }
}
