//! The commands and their arguments. Each command's arguments are one struct.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use openpaintr_engine::geometry::{Orthogonal, Resampling};

#[derive(Debug, Parser)]
#[command(
    name = "openpaintr",
    version,
    about = "A raster image editor. These commands work without opening it.",
    after_help = "Without a command, or with `gui`, openpaintr opens the editor.\n\
                  Existing files are never overwritten."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
    /// Plugin packages in this directory, in place of the system and user ones
    #[cfg(feature = "plugins")]
    #[arg(long, global = true, value_name = "DIRECTORY")]
    pub plugins: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show the dimensions, resolution, and layers of an image
    Info(InfoArgs),
    /// Convert between formats; the output name chooses the new one
    Convert(ConvertArgs),
    /// Merge the visible layers into one
    Flatten(FlattenArgs),
    /// Scale the image
    Resize(ResizeArgs),
    /// Change the size of the canvas without scaling the layers
    CanvasSize(CanvasSizeArgs),
    /// Rotate the image
    Rotate(RotateArgs),
    /// Mirror the image
    Flip(FlipArgs),
    /// Save the pixels of one layer
    ExportLayer(ExportLayerArgs),
    /// Give the image a color profile and keep its pixel values
    AssignProfile(AssignProfileArgs),
    /// Convert the pixels to a color profile so that the colors look the same
    ConvertProfile(ConvertProfileArgs),
    /// Convert a PNG image to PNG
    Png(AliasArgs),
    /// Convert a PDN document to PNG
    Pdn(AliasArgs),
    /// Write the demonstration image as PAM
    Demo(DemoArgs),
    /// Write the demonstration image as PNG
    DemoPng(DemoArgs),
    /// List the file formats and their save options
    Formats,
    /// List the adjustments and effects and their parameters
    Operations,
    /// Apply an adjustment or effect, as `operations` lists them
    Apply(ApplyArgs),
    /// Check, pack, and test plugin packages
    #[cfg(feature = "plugins")]
    Plugin(PluginArgs),
}

/// `plugin`: the package commands.
#[cfg(feature = "plugins")]
#[derive(Args, Debug)]
pub struct PluginArgs {
    #[command(subcommand)]
    pub command: PluginCommand,
}

#[cfg(feature = "plugins")]
#[derive(Debug, Subcommand)]
pub enum PluginCommand {
    /// Check a package file or a package directory, reporting each problem with its file
    Check(CheckArgs),
    /// Check a package directory and build its archive
    Pack(PackArgs),
    /// Run every entry at its default parameters on a picture, twice, and time it
    Test(TestArgs),
}

#[cfg(feature = "plugins")]
#[derive(Args, Debug)]
pub struct CheckArgs {
    /// A `.openpdnr-plugin` file, or a package directory
    pub path: PathBuf,
}

#[cfg(feature = "plugins")]
#[derive(Args, Debug)]
pub struct PackArgs {
    /// The package directory: manifest.json, ui.json, the module, and i18n/
    pub directory: PathBuf,
    /// The archive to write [default: <id>-<version>.openpdnr-plugin in this directory]
    #[arg(short, long, value_name = "FILE")]
    pub output: Option<PathBuf>,
    /// Replace the archive if it exists
    #[arg(long)]
    pub force: bool,
}

#[cfg(feature = "plugins")]
#[derive(Args, Debug)]
pub struct TestArgs {
    /// The `.openpdnr-plugin` file to test
    pub package: PathBuf,
    /// A picture to run on, instead of the built-in one
    #[arg(long, value_name = "FILE")]
    pub image: Option<PathBuf>,
    /// Random seed for operations that use one
    #[arg(long, default_value_t = 0, value_name = "SEED")]
    pub seed: u64,
}

/// The files a command reads and writes: one input and its output, or several
/// inputs and a directory for their outputs.
#[derive(Args, Debug)]
pub struct Files {
    /// <INPUT> <OUTPUT>, or with --out-dir any number of inputs
    #[arg(required = true, value_name = "FILES")]
    pub files: Vec<PathBuf>,
    /// Write one output per input into this directory, named after the input
    #[arg(long, value_name = "DIR")]
    pub out_dir: Option<PathBuf>,
    /// The format of the outputs in --out-dir [default: that of each input]
    #[arg(long, value_name = "FORMAT", requires = "out_dir")]
    pub format: Option<String>,
    /// A save option of the output format, as `formats` lists them
    #[arg(long = "option", value_name = "NAME=VALUE", value_parser = assignment)]
    pub options: Vec<(String, String)>,
}

fn assignment(text: &str) -> Result<(String, String), String> {
    text.split_once('=')
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .ok_or_else(|| "expected NAME=VALUE".to_owned())
}

#[derive(Args, Debug)]
pub struct ApplyArgs {
    /// The identifier of the adjustment or effect
    #[arg(value_name = "ID")]
    pub id: String,
    /// A parameter, as `operations` lists them; the others keep their default
    #[arg(long = "param", value_name = "NAME=VALUE", value_parser = assignment)]
    pub params: Vec<(String, String)>,
    /// The layer to change, counted from 0 at the bottom [default: every layer]
    #[arg(long, value_name = "INDEX")]
    pub layer: Option<usize>,
    /// Random seed for operations that use one
    #[arg(long, default_value_t = 0, value_name = "SEED")]
    pub seed: u64,
    #[command(flatten)]
    pub files: Files,
}

#[derive(Args, Debug)]
pub struct InfoArgs {
    /// An image or PDN document
    pub input: PathBuf,
    /// Print JSON
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct ConvertArgs {
    #[command(flatten)]
    pub files: Files,
}

#[derive(Args, Debug)]
pub struct AssignProfileArgs {
    /// `srgb`, `adobe-rgb`, `display-p3`, `prophoto-rgb`, or the path of an ICC profile
    #[arg(long, value_name = "NAME|FILE")]
    pub profile: String,
    #[command(flatten)]
    pub files: Files,
}

#[derive(Args, Debug)]
pub struct ConvertProfileArgs {
    /// `srgb`, `adobe-rgb`, `display-p3`, `prophoto-rgb`, or the path of an ICC profile
    #[arg(long, value_name = "NAME|FILE")]
    pub profile: String,
    /// Compensate for the difference between the black points of the profiles
    #[arg(long)]
    pub black_point_compensation: bool,
    #[command(flatten)]
    pub files: Files,
}

#[derive(Args, Debug)]
pub struct FlattenArgs {
    #[command(flatten)]
    pub files: Files,
}

#[derive(Args, Debug)]
#[command(group = clap::ArgGroup::new("size").required(true).multiple(true))]
pub struct ResizeArgs {
    /// New width in pixels; alone, it keeps the proportions
    #[arg(long, group = "size", value_parser = clap::value_parser!(u32).range(1..))]
    pub width: Option<u32>,
    /// New height in pixels; alone, it keeps the proportions
    #[arg(long, group = "size", value_parser = clap::value_parser!(u32).range(1..))]
    pub height: Option<u32>,
    /// How pixels are resampled
    #[arg(long, value_enum, default_value_t = Method::Antialiased)]
    pub method: Method,
    #[command(flatten)]
    pub files: Files,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Method {
    /// Nearest neighbor
    Nearest,
    /// Nearest neighbor with antialiasing
    Antialiased,
    /// Bilinear
    Bilinear,
}

impl From<Method> for Resampling {
    fn from(method: Method) -> Self {
        match method {
            Method::Nearest => Self::Nearest,
            Method::Antialiased => Self::Antialiased,
            Method::Bilinear => Self::Bilinear,
        }
    }
}

#[derive(Args, Debug)]
#[command(group = clap::ArgGroup::new("size").required(true).multiple(true))]
pub struct CanvasSizeArgs {
    /// New width in pixels [default: unchanged]
    #[arg(long, group = "size", value_parser = clap::value_parser!(u32).range(1..))]
    pub width: Option<u32>,
    /// New height in pixels [default: unchanged]
    #[arg(long, group = "size", value_parser = clap::value_parser!(u32).range(1..))]
    pub height: Option<u32>,
    /// Where the current image stays in the new canvas
    #[arg(long, value_enum, default_value_t = Anchor::Center)]
    pub anchor: Anchor,
    #[command(flatten)]
    pub files: Files,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    /// The column and row of the anchor, from 0 to 2.
    pub fn position(self) -> (i64, i64) {
        let index = self as i64;
        (index % 3, index / 3)
    }
}

#[derive(Args, Debug)]
pub struct RotateArgs {
    /// Degrees clockwise
    #[arg(long, value_enum)]
    pub degrees: Degrees,
    #[command(flatten)]
    pub files: Files,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Degrees {
    #[value(name = "90")]
    Quarter,
    #[value(name = "180")]
    Half,
    #[value(name = "270")]
    ThreeQuarters,
}

impl From<Degrees> for Orthogonal {
    fn from(degrees: Degrees) -> Self {
        match degrees {
            Degrees::Quarter => Self::Clockwise,
            Degrees::Half => Self::HalfTurn,
            Degrees::ThreeQuarters => Self::Counterclockwise,
        }
    }
}

#[derive(Args, Debug)]
pub struct FlipArgs {
    /// The direction in which the image is mirrored
    #[arg(long, value_enum)]
    pub direction: Direction,
    #[command(flatten)]
    pub files: Files,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Direction {
    /// Left and right change places
    Horizontal,
    /// Top and bottom change places
    Vertical,
}

impl From<Direction> for Orthogonal {
    fn from(direction: Direction) -> Self {
        match direction {
            Direction::Horizontal => Self::FlipX,
            Direction::Vertical => Self::FlipY,
        }
    }
}

#[derive(Args, Debug)]
pub struct ExportLayerArgs {
    /// The layer, counted from 0 at the bottom, as `info` lists them
    pub index: usize,
    #[command(flatten)]
    pub files: Files,
}

#[derive(Args, Debug)]
pub struct AliasArgs {
    pub input: PathBuf,
    pub output: PathBuf,
}

#[derive(Args, Debug)]
pub struct DemoArgs {
    pub output: PathBuf,
}
