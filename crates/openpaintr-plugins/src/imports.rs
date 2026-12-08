//! Decision D3: the imports a component may declare.

use wasmtime::{Engine, component::Component};

/// Interface names a component may import. The first is the plugin contract
/// itself; the rest are the WASI 0.2 interfaces the Rust standard library links
/// on `wasm32-wasip2` (found by inspecting the prototype guest, wasmtime 51).
/// Each is linked to the empty WASI context of `runtime.rs`: no files, network,
/// or arguments, an empty environment, and standard streams that discard output.
/// Clocks and random bytes are not yet deterministic stubs (decision D3, pending).
pub(crate) const ALLOWED_IMPORTS: &[&str] = &[
    "openpdnr:plugin/types@1.0.0",
    "wasi:io/poll@0.2.12",
    "wasi:clocks/monotonic-clock@0.2.12",
    "wasi:clocks/wall-clock@0.2.12",
    "wasi:io/error@0.2.12",
    "wasi:io/streams@0.2.12",
    "wasi:cli/stdout@0.2.12",
    "wasi:cli/stderr@0.2.12",
    "wasi:cli/stdin@0.2.12",
    "wasi:cli/environment@0.2.12",
    "wasi:cli/exit@0.2.12",
    "wasi:cli/terminal-input@0.2.12",
    "wasi:cli/terminal-output@0.2.12",
    "wasi:cli/terminal-stdin@0.2.12",
    "wasi:cli/terminal-stdout@0.2.12",
    "wasi:cli/terminal-stderr@0.2.12",
];

/// The names of the interfaces a component imports.
pub(crate) fn component_imports(engine: &Engine, component: &Component) -> Vec<String> {
    component
        .component_type()
        .imports(engine)
        .map(|(name, _)| name.to_owned())
        .collect()
}
