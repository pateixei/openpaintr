#![forbid(unsafe_code)]

//! Package loader and sandboxed WebAssembly provider for OpenPaintR plugins.

pub mod i18n;
pub mod interface;
pub mod manifest;
mod messages;
pub mod operation;
pub mod package;
pub mod provider;
mod runtime;

pub use operation::WasmOperation;
pub use package::{Package, read_package};
pub use provider::{WasmProvider, load_package};
