//! Loading a `.openpdnr-plugin` package into an [`OperationProvider`].

use std::{io, path::Path, sync::Arc};

use openpaintr_engine::operations::{Operation, OperationProvider};

use crate::{
    discovery::Location,
    i18n::{PackageTranslations, parse_translations},
    interface::parse_interface,
    messages::interface_error,
    operation::WasmOperation,
    package::{read_package_file_bytes, read_package_from_bytes},
    runtime::{PackageRuntime, RuntimeLimits},
};

/// Registry provider for the entries of one loaded `.openpdnr-plugin` package.
pub struct WasmProvider {
    id: String,
    version: String,
    location: Location,
    entries: Vec<Arc<WasmOperation>>,
    translations: PackageTranslations,
}

impl WasmProvider {
    /// The package's `id`.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The package's SemVer `version`, as written in its manifest.
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Where the package came from.
    pub fn location(&self) -> Location {
        self.location
    }

    pub(crate) fn with_location(mut self, location: Location) -> Self {
        self.location = location;
        self
    }

    /// The package's translations, one catalog per language code such as `en-us`.
    pub fn translations(&self) -> &PackageTranslations {
        &self.translations
    }
}

impl OperationProvider for WasmProvider {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        self.entries
            .iter()
            .map(|entry| entry.clone() as Arc<dyn Operation>)
            .collect()
    }
}

/// Reads and validates one `.openpdnr-plugin` package with the default limits.
/// Its component is compiled on the first call of one of its entries.
pub fn load_package(path: &Path) -> io::Result<WasmProvider> {
    load_package_with(path, RuntimeLimits::DEFAULT)
}

/// Like [`load_package`], with the limits of each call given.
pub fn load_package_with(path: &Path, limits: RuntimeLimits) -> io::Result<WasmProvider> {
    let bytes = read_package_file_bytes(path)?;
    load_package_bytes_with(&bytes, limits)
}

/// Validates and loads one `.openpdnr-plugin` package from archive bytes with
/// the default limits.
pub fn load_package_bytes(bytes: &[u8]) -> io::Result<WasmProvider> {
    load_package_bytes_with(bytes, RuntimeLimits::DEFAULT)
}

/// Like [`load_package_bytes`], with the limits of each call given.
pub fn load_package_bytes_with(bytes: &[u8], limits: RuntimeLimits) -> io::Result<WasmProvider> {
    let package = read_package_from_bytes(bytes)?;
    let mut interfaces = parse_interface(&package.ui_json, &package.manifest)?;
    let translations = parse_translations(&package.translations)?;

    let runtime = Arc::new(PackageRuntime::new(
        &package.manifest.id,
        package.wasm,
        limits,
    )?);
    let mut entries = Vec::with_capacity(package.manifest.entries.len());
    for entry in &package.manifest.entries {
        let interface = interfaces
            .remove(&entry.key)
            .ok_or_else(|| interface_error(format!("missing interface for entry {}", entry.key)))?;
        entries.push(Arc::new(WasmOperation::new(
            &package.manifest,
            entry,
            interface,
            runtime.clone(),
        )));
    }

    Ok(WasmProvider {
        id: package.manifest.id.clone(),
        version: package.manifest.version.clone(),
        location: Location::Explicit,
        entries,
        translations,
    })
}
