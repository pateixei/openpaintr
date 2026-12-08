//! Reading and size-limiting `.openpdnr-plugin` ZIP archives.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read as _},
    path::Path,
};

use openpaintr_core::Diagnostic;
use zip::ZipArchive;

use crate::{
    manifest::{self, Manifest},
    messages::{interface_error, package_error, path_error},
};

pub const MAX_PACKAGE_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 256;
pub const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_TOTAL_UNCOMPRESSED_BYTES: u64 = 64 * 1024 * 1024;
pub const RATIO_THRESHOLD_BYTES: u64 = 1024;
pub const MAX_COMPRESSION_RATIO: u64 = 100;

/// Validated contents of one `.openpdnr-plugin` archive.
#[derive(Clone, Debug)]
pub struct Package {
    pub manifest: Manifest,
    pub ui_json: Vec<u8>,
    pub wasm: Vec<u8>,
    pub translations: BTreeMap<String, Vec<u8>>,
}

/// Reads and validates a `.openpdnr-plugin` archive without executing any code.
pub fn read_package(path: &Path) -> io::Result<Package> {
    let bytes = openpaintr_engine::files::read_capped(path, MAX_PACKAGE_BYTES).map_err(|err| {
        if err
            .get_ref()
            .and_then(|source| source.downcast_ref::<Diagnostic>())
            .is_some()
        {
            err
        } else {
            package_error(err.to_string())
        }
    })?;

    let mut archive =
        ZipArchive::new(io::Cursor::new(bytes)).map_err(|err| package_error(err.to_string()))?;

    if archive.len() > MAX_ENTRIES {
        return Err(package_error(format!(
            "too many entries ({} > {MAX_ENTRIES})",
            archive.len()
        )));
    }

    let mut seen_names = BTreeSet::new();
    let mut i18n_entries = Vec::new();
    let mut total_uncompressed = 0_u64;

    // Inspect every header before decompressing any entry into memory.
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|err| package_error(err.to_string()))?;
        let name = entry.name().to_owned();
        if !is_safe_archive_path(&name) {
            return Err(path_error(name));
        }
        if !seen_names.insert(name.clone()) {
            return Err(package_error(format!("duplicate archive entry: {name}")));
        }
        let uncompressed = entry.size();
        let compressed = entry.compressed_size();
        if uncompressed > MAX_ENTRY_BYTES {
            return Err(package_error(format!(
                "entry {name} exceeds uncompressed limit ({uncompressed} > {MAX_ENTRY_BYTES})"
            )));
        }
        total_uncompressed = total_uncompressed
            .checked_add(uncompressed)
            .filter(|&sum| sum <= MAX_TOTAL_UNCOMPRESSED_BYTES)
            .ok_or_else(|| {
                package_error(format!(
                    "total uncompressed size exceeds {MAX_TOTAL_UNCOMPRESSED_BYTES} bytes"
                ))
            })?;
        if uncompressed > RATIO_THRESHOLD_BYTES
            && (compressed == 0 || uncompressed > compressed.saturating_mul(MAX_COMPRESSION_RATIO))
        {
            return Err(package_error(format!(
                "entry {name} exceeds compression ratio limit"
            )));
        }
        if !entry.is_dir() && name.starts_with("i18n/") {
            i18n_entries.push(name);
        }
    }

    let mut total_read = 0_u64;
    let manifest_bytes = read_entry(
        &mut archive,
        "manifest.json",
        MAX_ENTRY_BYTES,
        &mut total_read,
    )?
    .ok_or_else(|| package_error("missing manifest.json"))?;
    let manifest = manifest::parse_manifest(&manifest_bytes)?;

    let ui_json = read_entry(&mut archive, "ui.json", MAX_ENTRY_BYTES, &mut total_read)?
        .ok_or_else(|| interface_error("missing ui.json"))?;

    let wasm = read_entry(
        &mut archive,
        &manifest.wasm,
        MAX_ENTRY_BYTES,
        &mut total_read,
    )?
    .ok_or_else(|| package_error(format!("missing wasm module {}", manifest.wasm)))?;

    let mut translations = BTreeMap::new();
    for entry_name in i18n_entries {
        let Some(file_name) = entry_name.strip_prefix("i18n/") else {
            continue;
        };
        let content = read_entry(&mut archive, &entry_name, MAX_ENTRY_BYTES, &mut total_read)?
            .ok_or_else(|| package_error(format!("missing translation entry {entry_name}")))?;
        translations.insert(file_name.to_owned(), content);
    }

    Ok(Package {
        manifest,
        ui_json,
        wasm,
        translations,
    })
}

fn read_entry(
    archive: &mut ZipArchive<io::Cursor<Vec<u8>>>,
    name: &str,
    cap: u64,
    total_read: &mut u64,
) -> io::Result<Option<Vec<u8>>> {
    let file = match archive.by_name(name) {
        Ok(file) => file,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(err) => return Err(package_error(err.to_string())),
    };
    if file.is_dir() {
        return Err(package_error(format!(
            "expected file, found directory: {name}"
        )));
    }
    let mut bytes = Vec::new();
    file.take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|err| package_error(err.to_string()))?;
    if bytes.len() as u64 > cap {
        return Err(package_error(format!(
            "entry {name} exceeds {cap} bytes when decompressed"
        )));
    }
    *total_read = total_read
        .checked_add(bytes.len() as u64)
        .filter(|&sum| sum <= MAX_TOTAL_UNCOMPRESSED_BYTES)
        .ok_or_else(|| {
            package_error(format!(
                "total decompressed size exceeds {MAX_TOTAL_UNCOMPRESSED_BYTES} bytes"
            ))
        })?;
    Ok(Some(bytes))
}

fn is_safe_archive_path(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains("..")
        && !name.contains('\\')
        && !name.contains(':')
        && !name.contains('\0')
}
