//! The `plugin` commands, and the installed packages that `apply` and
//! `operations` use. Only built with the `plugins` feature.

use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
    time::Instant,
};

use openpaintr_codecs::Registry;
use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::{
    files, geometry,
    operations::{
        self, Operation, OperationContext, OperationProvider, Origin, ParamBag, Schedule, TILE,
    },
    render_settings::AaMode,
    selection::{Selection, Shape},
};
use openpaintr_plugins::{
    Problem, check_directory, check_file,
    discovery::{self, Location, Search},
    load_package, pack_directory,
};

use crate::{
    MERGED_LAYER, PRIMARY, SECONDARY, about,
    args::{CheckArgs, PackArgs, PluginArgs, PluginCommand, TestArgs},
    demo,
};

/// Where installed packages are searched: `--plugins` replaces the system and
/// user directories; without it, `apply` and `operations` use those.
pub(crate) fn searches(installed: bool, explicit: Option<PathBuf>) -> Vec<Search> {
    match explicit {
        Some(dir) => vec![Search {
            dir,
            location: Location::Explicit,
        }],
        None if installed => discovery::default_searches(),
        None => Vec::new(),
    }
}

/// The built-in adjustments and effects, with the valid packages of `searches`.
/// Each refused package and entry is reported on the standard error.
pub(crate) fn load_operations(searches: &[Search]) -> operations::Registry {
    let discovery = discovery::discover(searches);
    for refusal in &discovery.refused {
        eprintln!("warning: {}: {}", refusal.path.display(), refusal.error);
    }
    let providers: Vec<(&dyn OperationProvider, Origin)> = discovery
        .loaded
        .iter()
        .map(|provider| (provider as &dyn OperationProvider, Origin::External))
        .collect();
    let (registry, rejected) = operations::Registry::from_providers(&providers);
    for (id, error) in rejected {
        eprintln!("warning: {}: {error}", id.as_str());
    }
    registry
}

pub(crate) fn execute(registry: &Registry, args: PluginArgs) -> Result<(), Vec<String>> {
    match args.command {
        PluginCommand::Check(args) => check(&args),
        PluginCommand::Pack(args) => pack(&args),
        PluginCommand::Test(args) => test(registry, &args),
    }
}

/// `path: location: message`, one line per problem.
fn lines(path: &Path, problems: &[Problem]) -> Vec<String> {
    problems
        .iter()
        .map(|problem| {
            format!(
                "{}: {}: {}",
                path.display(),
                problem.location,
                problem.message
            )
        })
        .collect()
}

fn check(args: &CheckArgs) -> Result<(), Vec<String>> {
    let problems = if args.path.is_dir() {
        check_directory(&args.path)
    } else {
        check_file(&args.path)
    };
    if !problems.is_empty() {
        return Err(lines(&args.path, &problems));
    }
    writeln!(io::stdout().lock(), "{}: ok", args.path.display())
        .map_err(|error| vec![error.to_string()])
}

fn pack(args: &PackArgs) -> Result<(), Vec<String>> {
    let packed =
        pack_directory(&args.directory).map_err(|problems| lines(&args.directory, &problems))?;
    let output = args
        .output
        .clone()
        .unwrap_or_else(|| PathBuf::from(&packed.file_name));
    if output.exists() && !args.force {
        return Err(vec![format!(
            "{}: already exists; use --force to replace it",
            output.display()
        )]);
    }
    files::atomic_write_user_file(&output, &packed.bytes, args.force)
        .map_err(|error| vec![about(&output)(error)])?;
    writeln!(io::stdout().lock(), "{}", output.display()).map_err(|error| vec![error.to_string()])
}

/// Runs an operation on `pixels`, through the engine's own path.
fn run(
    entry: &dyn Operation,
    context: OperationContext,
    params: &ParamBag,
    pixels: &[Pixel],
    selection: Option<&Selection>,
) -> io::Result<Vec<Pixel>> {
    operations::apply(
        entry,
        context,
        params,
        pixels,
        selection,
        &CancelToken::new(),
    )
}

fn schedule_of(entry: &dyn Operation, context: &OperationContext, params: &ParamBag) -> Schedule {
    let cancel = CancelToken::new();
    let Ok(validated) = entry.validate(context, params, &cancel) else {
        return Schedule::ParallelTiles;
    };
    entry
        .plan(context, &validated, &cancel)
        .map_or(Schedule::ParallelTiles, |plan| plan.schedule)
}

fn test(registry: &Registry, args: &TestArgs) -> Result<(), Vec<String>> {
    let provider =
        load_package(&args.package).map_err(|error| vec![about(&args.package)(error)])?;
    let document = match &args.image {
        Some(path) => {
            files::read_document(registry, path)
                .map_err(|error| vec![about(path)(error)])?
                .document
        }
        None => demo().map_err(|error| vec![error.to_string()])?,
    };
    let flat =
        geometry::flatten(&document, MERGED_LAYER).map_err(|error| vec![error.to_string()])?;
    let size = flat.dimensions();
    let (dpi_x, dpi_y) = flat.resolution_dpi();
    let pixels = flat
        .layer_pixels(0)
        .ok_or_else(|| vec!["the picture has no layer".to_owned()])?
        .to_vec();
    // An ellipse with antialiased edges, inset by an eighth of each side.
    let selection = Selection::new_with_aa(
        Shape::Ellipse,
        (size.0 / 8, size.1 / 8),
        (size.0 - size.0 / 8, size.1 - size.1 / 8),
        AaMode::default(),
    );
    let tile = TILE;
    let tiles = size.0.div_ceil(tile) * size.1.div_ceil(tile);
    let strips = size.1.div_ceil(tile);

    let entries = provider.entries();
    if entries.is_empty() {
        return Err(vec![format!(
            "{}: the package has no entries",
            args.package.display()
        )]);
    }
    let mut failures = Vec::new();
    let mut out = io::stdout().lock();
    for entry in &entries {
        let id = entry.descriptor().id.as_str().to_owned();
        let params = entry.schema().defaults();
        let cases = [
            ("no selection", None),
            ("antialiased selection", Some(&selection)),
        ];
        for (label, selection) in cases {
            let context = || OperationContext {
                size,
                dpi_x,
                dpi_y,
                primary: PRIMARY,
                secondary: SECONDARY,
                selection_bounds: selection.and_then(|selection| selection.bounds(size)),
                seed: args.seed,
            };
            // The first run compiles the module and fills the pool, so only the
            // second is timed.
            let first = run(entry.as_ref(), context(), &params, &pixels, selection);
            let started = Instant::now();
            let second = run(entry.as_ref(), context(), &params, &pixels, selection);
            let elapsed = started.elapsed();
            match (first, second) {
                (Ok(first), Ok(second)) if first == second => {
                    let (unit_count, unit_name) =
                        match schedule_of(entry.as_ref(), &context(), &params) {
                            Schedule::ParallelTiles => (tiles, "tiles"),
                            Schedule::OrderedStrips => (strips, "strips"),
                        };
                    let singular = unit_name.trim_end_matches('s');
                    let per_unit = elapsed.as_secs_f64() * 1000.0 / f64::from(unit_count.max(1));
                    let _ = writeln!(
                        out,
                        "{id}: {label}: deterministic, {unit_count} {unit_name}, {per_unit:.3} ms per {singular}"
                    );
                }
                (Ok(_), Ok(_)) => failures.push(format!("{id}: {label}: the two runs differ")),
                (Err(error), _) | (_, Err(error)) => {
                    failures.push(format!("{id}: {label}: {error}"));
                }
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures)
    }
}
