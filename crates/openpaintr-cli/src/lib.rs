//! The command line of OpenPaintR: it inspects, converts, and edits documents
//! and images without a graphical interface. Every operation is the engine's, as
//! in the interface.

#![forbid(unsafe_code)]

mod args;
mod info;
#[cfg(feature = "plugins")]
mod plugin_commands;

use std::{
    ffi::OsString,
    fmt::Write as _,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{CommandFactory as _, FromArgMatches as _, builder::PossibleValuesParser};
use openpaintr_codecs::{CancelToken, Loss, OptionKind, OptionSpec, Registry, unsupported_format};
use openpaintr_core::{BuiltinProfile, Document, LayerProps, Pixel};
use openpaintr_engine::{
    editor::Editor,
    files::{self, SaveFormat},
    geometry,
    operations::{self, ControlKind, Operation, ParamBag},
};

pub use args::*;
pub use info::Info;

/// The formats that commands name.
const PNG: &str = "openpaintr.png";
const PDN: &str = "openpaintr.pdn";

/// The colors an entry sees, as the interface's defaults: black and white.
const PRIMARY: Pixel = Pixel([0, 0, 0, 255]);
const SECONDARY: Pixel = Pixel([255, 255, 255, 255]);

/// The name flattening gives the layer, as in the English interface.
const MERGED_LAYER: &str = "Merged image";

fn looks_like_option(arg: &OsString) -> bool {
    arg.to_string_lossy().starts_with('-') && !Path::new(arg).is_file()
}

/// Returns the files to open in the graphical editor if `args` (the program
/// name excluded) launches the editor, or `None` if `args` belongs to the
/// command line.
pub fn gui_files(args: &[OsString]) -> Option<Vec<PathBuf>> {
    if args.is_empty() || args == ["gui"] {
        return Some(Vec::new());
    }
    if args[0] == "gui" {
        let rest = &args[1..];
        return (rest.iter().any(|arg| Path::new(arg).is_file())
            && !rest.iter().any(looks_like_option))
        .then(|| rest.iter().map(PathBuf::from).collect());
    }
    let first = args[0].to_string_lossy();
    let is_command = looks_like_option(&args[0])
        || first == "help"
        || Cli::command()
            .get_subcommands()
            .any(|sub| sub.get_name() == first.as_ref());
    if !is_command && Path::new(&args[0]).is_file() && !args[1..].iter().any(looks_like_option) {
        return Some(args.iter().map(PathBuf::from).collect());
    }
    None
}

/// Runs the command in `args`, the program name excluded, and prints what went
/// wrong. Without arguments it explains the commands. The exit code is 0 for
/// success, 1 for a failed command, and 2 for wrong arguments.
pub fn run(args: impl IntoIterator<Item = OsString>) -> ExitCode {
    run_inner(&Registry::builtin(), true, args)
}

/// [`run`] with the formats of `registry`, and without the installed plugin
/// packages: only the directory given by `--plugins` is searched.
pub fn run_with(registry: &Registry, args: impl IntoIterator<Item = OsString>) -> ExitCode {
    run_inner(registry, false, args)
}

fn run_inner(
    registry: &Registry,
    installed: bool,
    args: impl IntoIterator<Item = OsString>,
) -> ExitCode {
    let args: Vec<_> = args.into_iter().collect();
    if args.is_empty() {
        return report(
            command(registry)
                .print_help()
                .map_err(|error| vec![error.to_string()]),
        );
    }
    match parse(
        registry,
        std::iter::once(OsString::from("openpaintr")).chain(args),
    ) {
        Ok(cli) => report(execute_cli(registry, installed, cli)),
        // Help goes to the standard output, and mistakes to the standard error.
        Err(error) => {
            let _ = error.print();
            ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(2))
        }
    }
}

/// Runs a parsed command. `apply` and `operations` take the adjustments and
/// effects of the installed packages, and of `--plugins` when it is given.
fn execute_cli(registry: &Registry, installed: bool, cli: Cli) -> Result<(), Vec<String>> {
    #[cfg(feature = "plugins")]
    if matches!(cli.command, Command::Apply(_) | Command::Operations) {
        let searches = plugin_commands::searches(installed, cli.plugins.clone());
        let entries = plugin_commands::load_operations(&searches);
        return execute_with_operations(registry, &entries, cli.command);
    }
    #[cfg(not(feature = "plugins"))]
    let _ = installed;
    execute_with(registry, cli.command)
}

/// The commands, offering the formats of `registry`.
fn command(registry: &Registry) -> clap::Command {
    let formats: Vec<_> = registry
        .writable()
        .flat_map(|codec| codec.format().extensions.iter().copied())
        .collect();
    Cli::command().mut_subcommands(|subcommand| {
        if subcommand
            .get_arguments()
            .any(|arg| arg.get_id() == "format")
        {
            let formats = formats.clone();
            subcommand.mut_arg("format", |arg| {
                arg.value_parser(PossibleValuesParser::new(formats))
                    .ignore_case(true)
            })
        } else {
            subcommand
        }
    })
}

/// Parses the arguments, the program name included.
fn parse(
    registry: &Registry,
    args: impl IntoIterator<Item = OsString>,
) -> Result<Cli, clap::Error> {
    let matches = command(registry).try_get_matches_from(args)?;
    Cli::from_arg_matches(&matches)
}

fn report(result: Result<(), Vec<String>>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(errors) => {
            let mut stderr = io::stderr().lock();
            for error in errors {
                let _ = writeln!(stderr, "error: {error}");
            }
            ExitCode::FAILURE
        }
    }
}

/// The bytes of the profile that `spec` names: a built-in space or an ICC file.
fn profile_bytes(spec: &str) -> io::Result<Vec<u8>> {
    let built_in = match spec {
        "srgb" => Some(BuiltinProfile::Srgb),
        "adobe-rgb" => Some(BuiltinProfile::AdobeRgb),
        "display-p3" => Some(BuiltinProfile::DisplayP3),
        "prophoto-rgb" => Some(BuiltinProfile::ProPhotoRgb),
        _ => None,
    };
    match built_in {
        Some(profile) => Ok(profile.bytes().to_vec()),
        None => files::read_profile(Path::new(spec)),
    }
}

/// Says what was lost reading or writing the file at `path`.
fn warn(path: &Path, losses: &[Loss]) {
    for loss in losses {
        let _ = writeln!(
            io::stderr().lock(),
            "warning: {}: {}",
            path.display(),
            loss.message().text
        );
    }
}

/// An error message that says which file it is about.
fn about(path: &Path) -> impl Fn(io::Error) -> String {
    move |error| format!("{}: {error}", path.display())
}

/// Runs one command with the built-in formats, returning a message for each
/// file that failed.
pub fn execute(command: Command) -> Result<(), Vec<String>> {
    execute_with(&Registry::builtin(), command)
}

/// [`execute`] with the formats of `registry`.
pub fn execute_with(registry: &Registry, command: Command) -> Result<(), Vec<String>> {
    execute_with_operations(registry, &operations::Registry::builtin(), command)
}

/// [`execute`] with the formats of `registry` and the adjustments and effects
/// of `entries`.
pub fn execute_with_operations(
    registry: &Registry,
    entries: &operations::Registry,
    command: Command,
) -> Result<(), Vec<String>> {
    let edit = |files: &Files, change: &dyn Fn(Document) -> io::Result<Document>| {
        transform(registry, files, None, change)
    };
    match command {
        Command::Info(args) => info(registry, &args).map_err(|error| vec![error]),
        Command::Convert(args) => edit(&args.files, &Ok),
        Command::Flatten(args) => edit(&args.files, &|document| {
            geometry::flatten(&document, MERGED_LAYER)
        }),
        Command::Resize(args) => edit(&args.files, &|document| {
            let size = proportional_size(document.dimensions(), args.width, args.height);
            geometry::resize(&document, size, args.method.into())
        }),
        Command::CanvasSize(args) => edit(&args.files, &|document| {
            let original = document.dimensions();
            let size = (
                args.width.unwrap_or(original.0),
                args.height.unwrap_or(original.1),
            );
            let offset = geometry::anchor_offset(original, size, args.anchor.position());
            geometry::canvas_size(&document, size, offset)
        }),
        Command::Rotate(args) => edit(&args.files, &|document| {
            geometry::orthogonal(&document, args.degrees.into())
        }),
        Command::Flip(args) => edit(&args.files, &|document| {
            geometry::orthogonal(&document, args.direction.into())
        }),
        Command::AssignProfile(args) => edit(&args.files, &|document| {
            let profile = profile_bytes(&args.profile)?;
            let mut editor = Editor::new(document);
            editor.assign_profile(&profile)?;
            Ok(editor.document)
        }),
        Command::ConvertProfile(args) => edit(&args.files, &|document| {
            let profile = profile_bytes(&args.profile)?;
            let mut editor = Editor::new(document);
            editor.convert_profile(&profile, args.black_point_compensation)?;
            Ok(editor.document)
        }),
        // A single layer is mostly wanted as an image.
        Command::ExportLayer(args) => transform(registry, &args.files, Some(PNG), &|document| {
            geometry::isolate_layer(&document, args.index)
        }),
        // The aliases name the input format, whatever the file holds, and say
        // nothing about losses, as before there were other formats.
        Command::Png(args) => alias(registry, &args, PNG),
        Command::Pdn(args) => alias(registry, &args, PDN),
        Command::Demo(args) => demo()
            .and_then(|document| {
                let mut bytes = Vec::new();
                document.write_pam(&mut bytes)?;
                files::create_file(&args.output, &bytes)
            })
            .map_err(|error| vec![about(&args.output)(error)]),
        Command::DemoPng(args) => demo()
            .and_then(|document| save(&document, &args.output, &SaveFormat::new(registry, PNG)?))
            .map_err(|error| vec![about(&args.output)(error)]),
        Command::Formats => writeln!(io::stdout().lock(), "{}", formats(registry))
            .map_err(|error| vec![error.to_string()]),
        Command::Operations => {
            let text = operation_list(entries);
            writeln!(io::stdout().lock(), "{text}").map_err(|error| vec![error.to_string()])
        }
        Command::Apply(args) => {
            let entry = entries.get(&args.id).ok_or_else(|| {
                vec![format!(
                    "{}: no such adjustment or effect; see `openpaintr operations`",
                    args.id
                )]
            })?;
            let params = parameters(entry.as_ref(), &args.params).map_err(|error| vec![error])?;
            edit(&args.files, &|mut document| {
                operations::apply_to_document(
                    entry.as_ref(),
                    &mut document,
                    args.layer,
                    (PRIMARY, SECONDARY, args.seed),
                    &params,
                    &CancelToken::new(),
                )?;
                Ok(document)
            })
        }
        #[cfg(feature = "plugins")]
        Command::Plugin(args) => plugin_commands::execute(registry, args),
    }
}

/// Each adjustment and effect: its identifier, its kind, and its parameters.
pub fn operation_list(entries: &operations::Registry) -> String {
    let mut text = String::new();
    for entry in entries.entries() {
        let descriptor = entry.descriptor();
        let kind = match descriptor.kind {
            operations::OperationKind::Adjustment => "adjustment",
            operations::OperationKind::Effect => "effect",
        };
        let _ = writeln!(text, "{} ({kind})", descriptor.id.as_str());
        for control in entry.schema().controls() {
            let _ = writeln!(
                text,
                "  --param {}={}",
                control.key,
                accepted(&control.kind)
            );
        }
    }
    text.pop();
    text
}

/// The values a parameter takes, with its default.
fn accepted(kind: &ControlKind) -> String {
    match kind {
        ControlKind::Float {
            min, max, default, ..
        } => {
            format!("<{min} to {max}> [default: {default}]")
        }
        ControlKind::Int { min, max, default } => format!("<{min} to {max}> [default: {default}]"),
        ControlKind::Checkbox { default } => format!("true|false [default: {default}]"),
        ControlKind::Choice {
            default,
            option_keys,
        } => {
            let default = option_keys
                .get(*default as usize)
                .map_or("", |key| key.as_ref());
            format!("{} [default: {default}]", option_keys.join("|"))
        }
        ControlKind::Color {
            default: [r, g, b, a],
            alpha,
        } => {
            if *alpha {
                format!("#rrggbbaa [default: #{r:02x}{g:02x}{b:02x}{a:02x}]")
            } else {
                format!("#rrggbb [default: #{r:02x}{g:02x}{b:02x}]")
            }
        }
        ControlKind::Seed { default } => format!("<0 to {}> [default: {default}]", u64::MAX),
        ControlKind::Angle {
            min, max, default, ..
        } => format!("<{min} to {max} degrees> [default: {default} degrees]"),
        ControlKind::CenterOffset { min, max, default } => format!(
            "<{} to {}>,<{} to {}> [default: {},{}]",
            min.0, max.0, min.1, max.1, default.0, default.1
        ),
        ControlKind::Curve { default } => {
            format!("x:y,x:y,... [default: {default}]")
        }
    }
}

/// The parameters of `--param`, checked against the entry's schema; those not
/// given keep their default.
fn parameters(entry: &dyn Operation, given: &[(String, String)]) -> Result<ParamBag, String> {
    let mut params = ParamBag::new();
    for (index, (name, _)) in given.iter().enumerate() {
        if given[..index].iter().any(|(earlier, _)| earlier == name) {
            return Err(format!("--param {name}: given more than once"));
        }
    }
    for (name, value) in given {
        let control = entry
            .schema()
            .controls()
            .find(|control| control.key == name.as_str())
            .ok_or_else(|| {
                format!(
                    "--param {name}={value}: {} has no parameter {name}",
                    entry.descriptor().id.as_str()
                )
            })?;
        let parsed = control.kind.parse(value).ok_or_else(|| {
            format!(
                "--param {name}={value}: expected {}",
                accepted(&control.kind)
            )
        })?;
        params.set(control.key.clone(), parsed);
    }
    entry
        .schema()
        .validate(&params)
        .map_err(|error| error.to_string())
}

/// Each format: what it does, its extensions, and its save options.
pub fn formats(registry: &Registry) -> String {
    let mut text = String::new();
    for codec in registry.codecs() {
        let format = codec.format();
        let uses = match (format.capabilities.read, format.capabilities.write) {
            (true, true) => "read, write",
            (true, false) => "read",
            _ => "write",
        };
        let extensions: Vec<_> = format
            .extensions
            .iter()
            .map(|ext| format!(".{ext}"))
            .collect();
        let _ = writeln!(text, "{} ({}): {uses}", format.name, extensions.join(", "));
        for spec in codec.options() {
            let _ = writeln!(text, "  --option {}={}", spec.key, values(spec));
        }
    }
    text.pop();
    text
}

/// The values an option takes, the default first among equals marked.
fn values(spec: &OptionSpec) -> String {
    match &spec.kind {
        OptionKind::Integer { min, max, default } => {
            format!("<{min} to {max}> [default: {default}]")
        }
        OptionKind::Choice { choices, default } => {
            let names: Vec<_> = choices.iter().map(|choice| choice.value).collect();
            format!("{} [default: {default}]", names.join("|"))
        }
        OptionKind::Toggle { default } => format!("true|false [default: {default}]"),
        OptionKind::Color { default } => {
            let [red, green, blue] = default;
            format!("#rrggbb [default: #{red:02x}{green:02x}{blue:02x}]")
        }
    }
}

fn info(registry: &Registry, args: &InfoArgs) -> Result<(), String> {
    let opened = files::read_document(registry, &args.input).map_err(about(&args.input))?;
    warn(&args.input, &opened.losses);
    let document = opened.document;
    let info = Info::new(&document);
    let text = if args.json {
        serde_json::to_string_pretty(&info).map_err(|error| error.to_string())?
    } else {
        info.text()
    };
    writeln!(io::stdout().lock(), "{text}").map_err(|error| error.to_string())
}

/// The new size of a resize: a missing side follows the proportions.
fn proportional_size(original: (u32, u32), width: Option<u32>, height: Option<u32>) -> (u32, u32) {
    // Nothing is clamped here: a size over the limits is an error.
    let limit = u32::MAX;
    match (width, height) {
        (Some(width), Some(height)) => (width, height),
        (Some(width), None) => geometry::constrained_size(width, original, limit),
        (None, Some(height)) => {
            let (height, width) =
                geometry::constrained_size(height, (original.1, original.0), limit);
            (width, height)
        }
        (None, None) => original,
    }
}

/// The format that the extension of `path` names, at its default options.
fn format_of(registry: &Registry, path: &Path) -> io::Result<SaveFormat> {
    let named = registry
        .writable()
        .find(|codec| {
            let format = codec.format();
            format
                .extensions
                .iter()
                .any(|extension| files::has_extension(path, extension))
        })
        .and_then(|codec| registry.shared(codec.format().id));
    named.map(SaveFormat::of).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the file name has no extension of a format that is written; \
             see `openpaintr formats`",
        )
    })
}

type FilePair = Result<(PathBuf, PathBuf), String>;

/// Each input with its output. Per-input resolution errors are kept per item
/// so batch `--out-dir` runs still process valid sibling files.
fn pairs(
    registry: &Registry,
    files: &Files,
    default: Option<&str>,
) -> Result<Vec<FilePair>, String> {
    let Some(directory) = &files.out_dir else {
        return match files.files.as_slice() {
            [input, output] => Ok(vec![Ok((input.clone(), output.clone()))]),
            _ => Err("expected <INPUT> <OUTPUT>, or --out-dir <DIR> with the inputs".to_owned()),
        };
    };
    if !directory.is_dir() {
        return Err(format!("{}: not a directory", directory.display()));
    }
    // The format asked for, or the command's usual one.
    let chosen = match &files.format {
        Some(name) => Some(
            registry
                .by_extension(name)
                .ok_or_else(|| format!("{name}: {}", unsupported_format()))?,
        ),
        None => default.and_then(|id| registry.by_id(id)),
    };
    Ok(files
        .files
        .iter()
        .map(|input| {
            let extensions = match chosen {
                Some(codec) => codec.format().extensions,
                // That of the input.
                None => {
                    format_of(registry, input)
                        .map_err(about(input))?
                        .codec
                        .format()
                        .extensions
                }
            };
            let mut name = input
                .file_stem()
                .ok_or_else(|| format!("{}: not a file name", input.display()))?
                .to_owned();
            name.push(".");
            name.push(extensions.first().copied().unwrap_or_default());
            Ok((input.clone(), directory.join(name)))
        })
        .collect())
}

/// Reads each input, applies `change`, and writes the result, warning of what
/// the output cannot keep. A failed file does not stop the others.
fn transform(
    registry: &Registry,
    files: &Files,
    default: Option<&str>,
    change: &dyn Fn(Document) -> io::Result<Document>,
) -> Result<(), Vec<String>> {
    let mut seen = std::collections::BTreeSet::new();
    for (name, _) in &files.options {
        if !seen.insert(name.as_str()) {
            return Err(vec![format!("--option {name}: duplicate option")]);
        }
    }
    let errors: Vec<_> = pairs(registry, files, default)
        .map_err(|error| vec![error])?
        .into_iter()
        .filter_map(|pair| {
            let (input, output) = match pair {
                Ok(pair) => pair,
                Err(error) => return Some(error),
            };
            let apply = || {
                // The output is checked first, so that nothing is read in vain.
                let mut format = format_of(registry, &output).map_err(about(&output))?;
                for (name, value) in &files.options {
                    format
                        .set_text(name, value)
                        .map_err(|error| format!("--option {name}={value}: {error}"))?;
                }
                let opened = files::read_document(registry, &input).map_err(about(&input))?;
                warn(&input, &opened.losses);
                let document = opened.document;
                let document = change(document).map_err(about(&input))?;
                save(&document, &output, &format).map_err(about(&output))?;
                warn(&output, &format.codec.losses(&document, &format.options));
                Ok(())
            };
            let result: Result<(), String> = apply();
            result.err()
        })
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn alias(registry: &Registry, args: &AliasArgs, input: &str) -> Result<(), Vec<String>> {
    files::read_document_as(registry, &args.input, input)
        .map_err(about(&args.input))
        .and_then(|decoded| {
            SaveFormat::new(registry, PNG)
                .and_then(|format| save(&decoded.document, &args.output, &format))
                .map_err(about(&args.output))
        })
        .map_err(|error| vec![error])
}

/// Writes a new file; an existing one is an error.
fn save(document: &Document, path: &Path, format: &SaveFormat) -> io::Result<()> {
    files::create_file(path, &format.encode(document)?)
}

fn demo() -> io::Result<Document> {
    let mut document = Document::new(320, 240)?;
    let blue = document.add_layer("Blue")?;
    for y in 30..175 {
        for x in 40..200 {
            document.set_pixel(blue, x, y, Pixel([32, 104, 216, 255]))?;
        }
    }
    let orange = document.add_layer("Orange")?;
    document.set_layer_properties(
        orange,
        LayerProps {
            visible: true,
            opacity: 165,
        },
    )?;
    for y in 75..210 {
        for x in 120..280 {
            document.set_pixel(orange, x, y, Pixel([240, 124, 48, 255]))?;
        }
    }
    Ok(document)
}
