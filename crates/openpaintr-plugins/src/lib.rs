#![forbid(unsafe_code)]

//! Package loader and sandboxed WebAssembly provider for OpenPaintR plugins.

pub mod discovery;
pub mod i18n;
mod imports;
pub mod interface;
pub mod manifest;
mod messages;
pub mod operation;
pub mod package;
pub mod provider;
mod runtime;

pub use operation::WasmOperation;
pub use package::{Package, read_package};
pub use provider::{WasmProvider, load_package, load_package_with};
pub use runtime::RuntimeLimits;
