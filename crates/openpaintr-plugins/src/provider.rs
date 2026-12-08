//! Loading a `.openpdnr-plugin` package into an [`OperationProvider`].

use std::{io, path::Path, sync::Arc};

use openpaintr_engine::operations::{Operation, OperationProvider};

use crate::{
    i18n::parse_translations,
    interface::parse_interface,
    messages::{capability_error, interface_error},
    operation::WasmOperation,
    package::read_package,
    runtime::PackageRuntime,
};

/// Registry provider for the entries of one loaded `.openpdnr-plugin` package.
pub struct WasmProvider {
    entries: Vec<Arc<WasmOperation>>,
}

impl OperationProvider for WasmProvider {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        self.entries
            .iter()
            .map(|entry| entry.clone() as Arc<dyn Operation>)
            .collect()
    }
}

/// Reads, validates, and compiles one `.openpdnr-plugin` package.
pub fn load_package(path: &Path) -> io::Result<WasmProvider> {
    let package = read_package(path)?;
    let mut interfaces = parse_interface(&package.ui_json, &package.manifest)?;
    let _translations = parse_translations(&package.translations)?;

    for entry in &package.manifest.entries {
        if entry.capabilities.needs_reduction {
            return Err(capability_error(format!(
                "{}/{}: needs_reduction is not supported",
                package.manifest.id, entry.key
            )));
        }
    }

    let runtime = Arc::new(PackageRuntime::compile(
        &package.manifest.id,
        &package.wasm,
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

    Ok(WasmProvider { entries })
}
