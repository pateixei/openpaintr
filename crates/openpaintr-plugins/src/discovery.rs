//! Finding packages in the system and user directories, and deciding which win.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

use openpaintr_platform::{System, UserDirectory, system_plugin_dirs, user_dir, with_process};

use crate::{
    builtin::BUILT_IN,
    messages::{collision_error, override_error},
    provider::{WasmProvider, load_package, load_package_bytes},
};

/// Extension of a package file.
pub const PACKAGE_EXTENSION: &str = "openpdnr-plugin";

/// Where a directory of packages comes from. Only a user package can replace
/// a non-built-in package found earlier, and only with a newer version, which
/// the user must confirm (decision D8, step 8). Until then such a package is
/// refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    /// Official packages compiled into the program.
    BuiltIn,
    System,
    User,
    /// A directory given explicitly, such as by `OPENPAINTR_PLUGIN_PATH`.
    Explicit,
}

/// A directory to search, with where it comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    pub dir: PathBuf,
    pub location: Location,
}

/// A package that was not loaded, with the reason.
#[derive(Debug)]
pub struct Refusal {
    pub path: PathBuf,
    pub error: io::Error,
}

/// The outcome of a search.
#[derive(Default)]
pub struct Discovery {
    pub loaded: Vec<WasmProvider>,
    pub refused: Vec<Refusal>,
}

/// The default searches: system directories, then the user directory.
pub fn default_searches() -> Vec<Search> {
    with_process(|env| {
        let mut searches: Vec<Search> = system_plugin_dirs(System::CURRENT, env)
            .into_iter()
            .map(|dir| Search {
                dir,
                location: Location::System,
            })
            .collect();
        if let Ok(data) = user_dir(System::CURRENT, env, UserDirectory::Data) {
            searches.push(Search {
                dir: data.join("plugins"),
                location: Location::User,
            });
        }
        searches
    })
}

/// Lists the package files in `dir`, in name order. A missing directory has none.
fn package_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == PACKAGE_EXTENSION) && path.is_file() {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// Whether `candidate` is a newer SemVer version than `current`, comparing the
/// three numeric parts; a pre-release suffix is ignored.
fn is_newer(candidate: &str, current: &str) -> bool {
    fn parts(version: &str) -> [u64; 3] {
        let core = version.split(['-', '+']).next().unwrap_or("");
        let mut numbers = core.split('.').map(|part| part.parse::<u64>().unwrap_or(0));
        [
            numbers.next().unwrap_or(0),
            numbers.next().unwrap_or(0),
            numbers.next().unwrap_or(0),
        ]
    }
    parts(candidate) > parts(current)
}

struct Candidate {
    search: usize,
    location: Location,
    path: PathBuf,
    provider: WasmProvider,
}

/// Loads built-in packages and every package of `searches`, in order, refusing
/// collisions.
///
/// Built-in packages are always loaded first and are never replaced by system,
/// user, or explicit packages with the same `id`. A package whose `id` is
/// already taken by an earlier search is refused: `plugin-error-override-unconfirmed`
/// when a user package is newer than a non-built-in package, and
/// `plugin-error-collision` otherwise. Two packages with one `id` in the same
/// search are both refused. A failing package does not stop the others.
pub fn discover(searches: &[Search]) -> Discovery {
    let mut discovery = Discovery::default();
    let mut candidates: Vec<Candidate> = Vec::new();

    for &(name, bytes) in BUILT_IN {
        let path = PathBuf::from(format!("built-in:{name}"));
        match load_package_bytes(bytes) {
            Ok(provider) => candidates.push(Candidate {
                search: 0,
                location: Location::BuiltIn,
                path,
                provider: provider.with_location(Location::BuiltIn),
            }),
            Err(error) => {
                debug_assert!(false, "built-in package `{name}` failed to load: {error}");
                discovery.refused.push(Refusal { path, error });
            }
        }
    }

    for (index, search) in searches.iter().enumerate() {
        let files = match package_files(&search.dir) {
            Ok(files) => files,
            Err(error) => {
                discovery.refused.push(Refusal {
                    path: search.dir.clone(),
                    error,
                });
                continue;
            }
        };
        for path in files {
            match load_package(&path) {
                Ok(provider) => candidates.push(Candidate {
                    search: index + 1,
                    location: search.location,
                    path,
                    provider: provider.with_location(search.location),
                }),
                Err(error) => discovery.refused.push(Refusal { path, error }),
            }
        }
    }

    // Packages sharing an id within one search are all refused.
    let mut per_search: HashMap<(usize, String), usize> = HashMap::new();
    for candidate in &candidates {
        *per_search
            .entry((candidate.search, candidate.provider.id().to_owned()))
            .or_default() += 1;
    }

    let mut accepted: Vec<Candidate> = Vec::new();
    for candidate in candidates {
        let id = candidate.provider.id().to_owned();
        let duplicated_here = per_search[&(candidate.search, id.clone())] > 1;
        let earlier = accepted
            .iter()
            .find(|other| other.provider.id() == id && other.search != candidate.search);

        let refusal = if duplicated_here {
            Some(collision_error(&id, candidate.path.display().to_string()))
        } else if let Some(earlier) = earlier {
            if earlier.location != Location::BuiltIn
                && candidate.location == Location::User
                && is_newer(candidate.provider.version(), earlier.provider.version())
            {
                Some(override_error(&id))
            } else {
                Some(collision_error(&id, earlier.path.display().to_string()))
            }
        } else {
            None
        };

        match refusal {
            Some(error) => discovery.refused.push(Refusal {
                path: candidate.path,
                error,
            }),
            None => accepted.push(candidate),
        }
    }

    discovery.loaded = accepted
        .into_iter()
        .map(|candidate| candidate.provider)
        .collect();
    discovery
}
