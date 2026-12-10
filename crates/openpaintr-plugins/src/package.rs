//! Reading and size-limiting `.openpdnr-plugin` ZIP archives, and the
//! unpacked directories that `openpaintr plugin pack` reads.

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

/// The files of a package by their archive names, such as `manifest.json` and
/// `i18n/en-us.json`. Their contents are not parsed here.
pub type Entries = BTreeMap<String, Vec<u8>>;

/// Reads and validates a `.openpdnr-plugin` archive without executing any code.
pub fn read_package(path: &Path) -> io::Result<Package> {
    let bytes = read_package_file_bytes(path)?;
    read_package_from_bytes(&bytes)
}

/// Reads and validates a `.openpdnr-plugin` archive from raw ZIP bytes.
pub fn read_package_from_bytes(bytes: &[u8]) -> io::Result<Package> {
    Package::from_entries(read_entries_from_bytes(bytes)?)
}

pub(crate) fn read_package_file_bytes(path: &Path) -> io::Result<Vec<u8>> {
    openpaintr_engine::files::read_capped(path, MAX_PACKAGE_BYTES).map_err(|err| {
        if err
            .get_ref()
            .and_then(|source| source.downcast_ref::<Diagnostic>())
            .is_some()
        {
            err
        } else {
            package_error(err.to_string())
        }
    })
}

impl Package {
    /// Parses the files of a package, which must hold a manifest, an interface,
    /// and the module the manifest names.
    pub fn from_entries(mut entries: Entries) -> io::Result<Self> {
        let manifest = {
            let bytes = entries
                .get("manifest.json")
                .ok_or_else(|| package_error("missing manifest.json"))?;
            manifest::parse_manifest(bytes)?
        };
        let ui_json = entries
            .remove("ui.json")
            .ok_or_else(|| interface_error("missing ui.json"))?;
        let wasm = entries
            .remove(&manifest.wasm)
            .ok_or_else(|| package_error(format!("missing wasm module {}", manifest.wasm)))?;
        let translations = entries
            .into_iter()
            .filter_map(|(name, bytes)| {
                name.strip_prefix("i18n/")
                    .map(|file| (file.to_owned(), bytes))
            })
            .collect();
        Ok(Self {
            manifest,
            ui_json,
            wasm,
            translations,
        })
    }
}

/// Reads every file of an archive, within the limits, without parsing them.
pub fn read_entries(path: &Path) -> io::Result<Entries> {
    let bytes = read_package_file_bytes(path)?;
    read_entries_from_bytes(&bytes)
}

/// Reads every file of an archive from raw ZIP bytes, within the limits.
pub fn read_entries_from_bytes(bytes: &[u8]) -> io::Result<Entries> {
    if bytes.len() as u64 > MAX_PACKAGE_BYTES {
        return Err(package_error(format!(
            "package exceeds {MAX_PACKAGE_BYTES} bytes"
        )));
    }

    let mut archive =
        ZipArchive::new(io::Cursor::new(bytes)).map_err(|err| package_error(err.to_string()))?;

    if archive.len() > MAX_ENTRIES {
        return Err(package_error(format!(
            "too many entries ({} > {MAX_ENTRIES})",
            archive.len()
        )));
    }

    archive
        .validate_header_consistency()
        .map_err(|err| package_error(err.to_string()))?;

    let mut seen_names = BTreeSet::new();
    let mut file_names = Vec::new();
    let mut total_uncompressed = 0_u64;

    // Inspect every header before decompressing any entry into memory.
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|err| package_error(err.to_string()))?;
        let name = entry
            .name()
            .map_err(|err| package_error(err.to_string()))?
            .into_owned();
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
        if !entry.is_dir() {
            file_names.push(name);
        }
    }

    let mut total_read = 0_u64;
    let mut entries = Entries::new();
    for name in file_names {
        let content = read_entry(&mut archive, &name, MAX_ENTRY_BYTES, &mut total_read)?
            .ok_or_else(|| package_error(format!("missing archive entry {name}")))?;
        entries.insert(name, content);
    }
    Ok(entries)
}

/// Reads the files of an unpacked package directory that make up the package:
/// `manifest.json`, `ui.json`, the module the manifest names, and `i18n/*.json`.
/// A missing file is left out; the checks report it.
pub fn read_directory(dir: &Path) -> io::Result<Entries> {
    let mut entries = Entries::new();
    let manifest_path = dir.join("manifest.json");
    if !manifest_path.is_file() {
        return Ok(entries);
    }
    let manifest_bytes = openpaintr_engine::files::read_capped(&manifest_path, MAX_ENTRY_BYTES)?;
    // A manifest that does not parse names no module; the checks report why.
    let wasm_name = manifest::parse_manifest(&manifest_bytes)
        .ok()
        .map(|manifest| manifest.wasm);
    entries.insert("manifest.json".to_owned(), manifest_bytes);
    let mut names = vec!["ui.json".to_owned()];
    names.extend(wasm_name);
    for name in names {
        let path = dir.join(&name);
        if path.is_file() {
            let bytes = openpaintr_engine::files::read_capped(&path, MAX_ENTRY_BYTES)?;
            entries.insert(name, bytes);
        }
    }
    let translations = dir.join("i18n");
    if translations.is_dir() {
        let mut files: Vec<_> = std::fs::read_dir(&translations)?
            .collect::<io::Result<Vec<_>>>()?
            .into_iter()
            .map(|entry| entry.path())
            .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "json"))
            .collect();
        files.sort();
        for path in files {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            let bytes = openpaintr_engine::files::read_capped(&path, MAX_ENTRY_BYTES)?;
            entries.insert(format!("i18n/{file}"), bytes);
        }
    }
    Ok(entries)
}

fn read_entry(
    archive: &mut ZipArchive<io::Cursor<&[u8]>>,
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
