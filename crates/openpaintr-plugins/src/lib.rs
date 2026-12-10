#![forbid(unsafe_code)]

//! Package loader and sandboxed WebAssembly provider for OpenPaintR plugins.

mod builtin;
pub mod check;
pub mod discovery;
pub mod i18n;
mod imports;
pub mod interface;
pub mod manifest;
mod messages;
pub mod operation;
pub mod pack;
pub mod package;
pub mod provider;
mod runtime;

pub use check::{Problem, check_directory, check_file};
pub use operation::WasmOperation;
pub use pack::{Packed, pack_directory};
pub use package::{Package, read_package, read_package_from_bytes};
pub use provider::{
    WasmProvider, load_package, load_package_bytes, load_package_bytes_with, load_package_with,
};
pub use runtime::RuntimeLimits;
