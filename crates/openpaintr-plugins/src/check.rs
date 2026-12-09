//! `openpaintr plugin check`: every problem of a package, each with the file it
//! is in. Nothing is run; the component is only compiled and inspected.

use std::{io, path::Path};

use crate::{
    i18n,
    imports::ALLOWED_IMPORTS,
    interface, manifest,
    package::{Entries, read_directory, read_entries},
    runtime,
};

/// The functions of the `operation-plugin` world (contract 1.0). A component
/// that lacks one cannot be run.
pub const REQUIRED_EXPORTS: &[&str] = &[
    "validate-params",
    "plan-render",
    "source-regions",
    "reduce-tile",
    "finish-reduction",
    "render-tile",
    "render-strip",
];

/// One problem, and the file in the package it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub location: String,
    pub message: String,
}

fn problem(location: impl Into<String>, error: io::Error) -> Problem {
    Problem {
        location: location.into(),
        message: error.to_string(),
    }
}

/// The problems of a `.openpdnr-plugin` archive.
pub fn check_file(path: &Path) -> Vec<Problem> {
    match read_entries(path) {
        Ok(entries) => check_entries(&entries),
        Err(error) => vec![problem("archive", error)],
    }
}

/// The problems of an unpacked package directory.
pub fn check_directory(dir: &Path) -> Vec<Problem> {
    match read_directory(dir) {
        Ok(entries) => check_entries(&entries),
        Err(error) => vec![problem("directory", error)],
    }
}

/// The problems of the files of one package, in the order a reader meets them:
/// the manifest, the interface, the translations, and the component.
pub fn check_entries(entries: &Entries) -> Vec<Problem> {
    let manifest = match entries.get("manifest.json") {
        None => {
            return vec![Problem {
                location: "manifest.json".to_owned(),
                message: "missing manifest.json".to_owned(),
            }];
        }
        Some(bytes) => match manifest::parse_manifest(bytes) {
            Ok(manifest) => manifest,
            Err(error) => return vec![problem("manifest.json", error)],
        },
    };

    let mut problems = Vec::new();
    match entries.get("ui.json") {
        None => problems.push(Problem {
            location: "ui.json".to_owned(),
            message: "missing ui.json".to_owned(),
        }),
        Some(bytes) => {
            if let Err(error) = interface::parse_interface(bytes, &manifest) {
                problems.push(problem("ui.json", error));
            }
        }
    }

    let translations = entries
        .iter()
        .filter_map(|(name, bytes)| {
            name.strip_prefix("i18n/")
                .map(|file| (file.to_owned(), bytes.clone()))
        })
        .collect();
    if let Err(error) = i18n::parse_translations(&translations) {
        problems.push(problem("i18n", error));
    }

    match entries.get(&manifest.wasm) {
        None => problems.push(Problem {
            location: manifest.wasm.clone(),
            message: format!("missing wasm module {}", manifest.wasm),
        }),
        Some(wasm) => match runtime::inspect(wasm) {
            Err(detail) => problems.push(Problem {
                location: manifest.wasm.clone(),
                message: format!("the module does not compile: {detail}"),
            }),
            Ok(inspection) => {
                for import in &inspection.imports {
                    if !ALLOWED_IMPORTS.contains(&import.as_str()) {
                        problems.push(Problem {
                            location: manifest.wasm.clone(),
                            message: format!("imports {import}, which a package may not use"),
                        });
                    }
                }
                for export in REQUIRED_EXPORTS {
                    if !inspection.exports.iter().any(|name| name == export) {
                        problems.push(Problem {
                            location: manifest.wasm.clone(),
                            message: format!("does not export {export}"),
                        });
                    }
                }
            }
        },
    }
    problems
}
