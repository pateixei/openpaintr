//! `openpaintr plugin pack`: the archive of a package directory, after it has
//! passed the checks of [`crate::check`].

use std::{
    io::{self, Write as _},
    path::Path,
};

use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{
    check::{Problem, check_entries},
    discovery::PACKAGE_EXTENSION,
    manifest,
    package::{read_directory, validate_wasm_size},
};

/// A built archive and the name it should be saved under.
#[derive(Clone, Debug)]
pub struct Packed {
    /// `<id>-<version>.openpdnr-plugin`.
    pub file_name: String,
    pub bytes: Vec<u8>,
}

/// Checks the directory and, when it has no problems, builds its archive. The
/// entries are written in name order, so the same files give the same bytes.
pub fn pack_directory(dir: &Path) -> Result<Packed, Vec<Problem>> {
    let entries = read_directory(dir).map_err(|error| {
        vec![Problem {
            location: "directory".to_owned(),
            message: error.to_string(),
        }]
    })?;
    let problems = check_entries(&entries);
    if !problems.is_empty() {
        return Err(problems);
    }
    let manifest_bytes = entries.get("manifest.json").cloned().unwrap_or_default();
    let manifest = manifest::parse_manifest(&manifest_bytes).map_err(|error| {
        vec![Problem {
            location: "manifest.json".to_owned(),
            message: error.to_string(),
        }]
    })?;
    if let Some(wasm) = entries.get(&manifest.wasm) {
        validate_wasm_size(&manifest.wasm, wasm).map_err(|error| {
            vec![Problem {
                location: manifest.wasm.clone(),
                message: error.to_string(),
            }]
        })?;
    }

    let archive = write_archive(&entries).map_err(|error| {
        vec![Problem {
            location: "archive".to_owned(),
            message: error.to_string(),
        }]
    })?;
    Ok(Packed {
        file_name: format!("{}-{}.{PACKAGE_EXTENSION}", manifest.id, manifest.version),
        bytes: archive,
    })
}

fn write_archive(entries: &crate::package::Entries) -> io::Result<Vec<u8>> {
    let mut writer = ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, bytes) in entries {
        writer
            .start_file(name.as_str(), options)
            .map_err(io::Error::other)?;
        writer.write_all(bytes)?;
    }
    Ok(writer.finish().map_err(io::Error::other)?.into_inner())
}
