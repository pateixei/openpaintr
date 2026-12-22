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
pub const MAX_WASM_BYTES: u64 = 4 * 1024 * 1024;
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
        validate_wasm_size(&manifest.wasm, &wasm)?;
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
        if entry.is_symlink() {
            return Err(package_error(format!(
                "symlinks are not allowed in package: {name}"
            )));
        }
        if !seen_names.insert(name.clone()) {
            return Err(package_error(format!("duplicate archive entry: {name}")));
        }
        let uncompressed = entry.size();
        let compressed = entry.compressed_size();
        let entry_limit = entry_limit(&name);
        if uncompressed > entry_limit {
            return Err(package_error(format!(
                "entry {name} exceeds {} ({uncompressed} > {entry_limit})",
                entry_limit_name(&name)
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
        let content = read_entry(&mut archive, &name, entry_limit(&name), &mut total_read)?
            .ok_or_else(|| package_error(format!("missing archive entry {name}")))?;
        if name.ends_with(".wasm") {
            validate_wasm_size(&name, &content)?;
        }
        entries.insert(name, content);
    }
    Ok(entries)
}

/// Reads the files of an unpacked package directory that make up the package:
/// `manifest.json`, `ui.json`, the module the manifest names, and `i18n/*.json`.
/// A missing file is left out; the checks report it.
pub fn read_directory(dir: &Path) -> io::Result<Entries> {
    const MAX_DIR_SCAN: usize = MAX_ENTRIES * 4;

    let mut entries = Entries::new();
    let mut total_bytes = 0_u64;
    let Some(manifest_bytes) =
        read_directory_file(dir, "manifest.json", &mut total_bytes, &entries)?
    else {
        return Ok(entries);
    };
    // A manifest that does not parse names no module; the checks report why.
    let wasm_name = manifest::parse_manifest(&manifest_bytes)
        .ok()
        .map(|manifest| manifest.wasm);
    entries.insert("manifest.json".to_owned(), manifest_bytes);
    let mut names = vec!["ui.json".to_owned()];
    names.extend(wasm_name);
    for name in names {
        if !is_safe_archive_path(&name) || name.ends_with('/') {
            return Err(path_error(name));
        }
        if let Some(bytes) = read_directory_file(dir, &name, &mut total_bytes, &entries)? {
            entries.insert(name, bytes);
        }
    }
    let translations = dir.join("i18n");
    match std::fs::symlink_metadata(&translations) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(package_error("symlinks are not allowed in package: i18n"));
        }
        Ok(meta) if meta.file_type().is_dir() => {
            let mut files: Vec<String> = Vec::new();
            let mut scanned = 0_usize;
            for entry in std::fs::read_dir(&translations)? {
                scanned += 1;
                if scanned > MAX_DIR_SCAN {
                    return Err(package_error(format!(
                        "too many entries in i18n directory (> {MAX_DIR_SCAN})"
                    )));
                }
                let entry = entry?;
                let file_type = entry.file_type()?;
                let path = entry.path();
                if file_type.is_symlink() {
                    return Err(package_error(format!(
                        "symlinks are not allowed in package: {}",
                        path.display()
                    )));
                }
                if !file_type.is_file() {
                    continue;
                }
                let file = entry
                    .file_name()
                    .into_string()
                    .map_err(|raw| path_error(raw.to_string_lossy()))?;
                if !Path::new(&file)
                    .extension()
                    .is_some_and(|ext| ext == "json")
                {
                    continue;
                }
                let archive_name = format!("i18n/{file}");
                if !is_safe_archive_path(&archive_name) {
                    return Err(path_error(archive_name));
                }
                if entries.len() + files.len() >= MAX_ENTRIES {
                    return Err(package_error(format!(
                        "too many entries ({} > {MAX_ENTRIES})",
                        entries.len() + files.len() + 1
                    )));
                }
                files.push(archive_name);
            }
            files.sort();
            for archive_name in files {
                if let Some(bytes) =
                    read_directory_file(dir, &archive_name, &mut total_bytes, &entries)?
                {
                    entries.insert(archive_name, bytes);
                }
            }
        }
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    Ok(entries)
}

fn reject_symlinks_under(dir: &Path, relative: &str) -> io::Result<()> {
    let mut current = dir.to_path_buf();
    for segment in relative.split('/') {
        current.push(segment);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(package_error(format!(
                    "symlinks are not allowed in package: {relative}"
                )));
            }
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn read_directory_file(
    dir: &Path,
    relative: &str,
    total_bytes: &mut u64,
    entries: &Entries,
) -> io::Result<Option<Vec<u8>>> {
    reject_symlinks_under(dir, relative)?;
    let path = dir.join(relative);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    if meta.file_type().is_symlink() {
        return Err(package_error(format!(
            "symlinks are not allowed in package: {relative}"
        )));
    }
    if !meta.file_type().is_file() {
        return Ok(None);
    }
    if entries.len() >= MAX_ENTRIES {
        return Err(package_error(format!(
            "too many entries ({} > {MAX_ENTRIES})",
            entries.len() + 1
        )));
    }
    let entry_limit = entry_limit(relative);
    if meta.len() > entry_limit {
        return Err(package_error(format!(
            "entry {relative} exceeds {} ({} bytes)",
            entry_limit_name(relative),
            entry_limit
        )));
    }
    let remaining = MAX_TOTAL_UNCOMPRESSED_BYTES.saturating_sub(*total_bytes);
    if meta.len() > remaining {
        return Err(package_error(format!(
            "total uncompressed size exceeds {MAX_TOTAL_UNCOMPRESSED_BYTES} bytes"
        )));
    }
    let cap = entry_limit.min(remaining);
    let bytes = openpaintr_engine::files::read_capped(&path, cap).map_err(|err| {
        if matches!(
            err.kind(),
            io::ErrorKind::FileTooLarge | io::ErrorKind::InvalidInput
        ) {
            package_error(format!(
                "entry {relative} exceeds {} ({cap} bytes)",
                entry_limit_name(relative)
            ))
        } else {
            err
        }
    })?;
    if relative.ends_with(".wasm") {
        validate_wasm_size(relative, &bytes)?;
    }
    *total_bytes = total_bytes
        .checked_add(bytes.len() as u64)
        .filter(|&sum| sum <= MAX_TOTAL_UNCOMPRESSED_BYTES)
        .ok_or_else(|| {
            package_error(format!(
                "total uncompressed size exceeds {MAX_TOTAL_UNCOMPRESSED_BYTES} bytes"
            ))
        })?;
    Ok(Some(bytes))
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
    if file.is_symlink() {
        return Err(package_error(format!(
            "symlinks are not allowed in package: {name}"
        )));
    }
    let remaining = MAX_TOTAL_UNCOMPRESSED_BYTES.saturating_sub(*total_read);
    let effective_cap = cap.min(remaining);
    let mut bytes = Vec::new();
    file.take(effective_cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|err| package_error(err.to_string()))?;
    if bytes.len() as u64 > cap {
        return Err(package_error(format!(
            "entry {name} exceeds {} ({cap} bytes) when decompressed",
            entry_limit_name(name)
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

/// The per-entry limit for a module, which is stricter than other entries.
fn entry_limit(name: &str) -> u64 {
    if name.ends_with(".wasm") {
        MAX_WASM_BYTES
    } else {
        MAX_ENTRY_BYTES
    }
}

fn entry_limit_name(name: &str) -> &'static str {
    if name.ends_with(".wasm") {
        "MAX_WASM_BYTES"
    } else {
        "MAX_ENTRY_BYTES"
    }
}

/// Rejects a module larger than [`MAX_WASM_BYTES`], including when the ZIP
/// header and the decompressed contents disagree.
pub(crate) fn validate_wasm_size(name: &str, bytes: &[u8]) -> io::Result<()> {
    let size = bytes.len() as u64;
    if size > MAX_WASM_BYTES {
        Err(package_error(format!(
            "wasm entry {name} exceeds MAX_WASM_BYTES ({size} > {MAX_WASM_BYTES} bytes)"
        )))
    } else {
        Ok(())
    }
}

pub(crate) fn is_safe_archive_path(name: &str) -> bool {
    if name.is_empty()
        || name.starts_with('/')
        || name.contains('\\')
        || name.contains(':')
        || name.chars().any(char::is_control)
    {
        return false;
    }
    let trimmed = name.strip_suffix('/').unwrap_or(name);
    if trimmed.is_empty() {
        return false;
    }
    trimmed
        .split('/')
        .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    use super::*;

    #[test]
    fn wasm_larger_than_max_wasm_bytes_is_refused() {
        let mut bytes = io::Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut bytes);
            writer
                .start_file(
                    "plugin.wasm",
                    SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
                )
                .unwrap();
            writer
                .write_all(&vec![0_u8; MAX_WASM_BYTES as usize + 1])
                .unwrap();
            writer.finish().unwrap();
        }

        let error = read_package_from_bytes(&bytes.into_inner()).expect_err("oversized Wasm");
        assert!(
            error.to_string().contains("MAX_WASM_BYTES"),
            "error must name the module limit: {error}"
        );
    }
}
