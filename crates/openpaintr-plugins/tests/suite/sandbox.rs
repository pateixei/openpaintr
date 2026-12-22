//! Lazy compilation: the sandbox compiles a component only at its first call.
//! The other sandbox behaviors are in `sdk_packages.rs`.

use crate::common;

use std::io;

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::operations::{
    Operation, OperationContext, OperationProvider, ParamBag, TileView,
};
use openpaintr_plugins::load_package;

fn render(entry: &dyn Operation, cancel: &CancelToken) -> io::Result<()> {
    let size = (4, 4);
    let pixels = vec![Pixel([10, 20, 30, 255]); 16];
    let tile = TileView {
        origin: (0, 0),
        size,
        halo: 0,
        pixels: &pixels,
        sources: &[],
    };
    let ctx = OperationContext {
        size,
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel([0, 0, 0, 255]),
        secondary: Pixel([255, 255, 255, 255]),
        selection_bounds: None,
        seed: 0,
    };
    let mut out = vec![Pixel::default(); pixels.len()];
    entry.render_tile(&ctx, &ParamBag::new(), None, &tile, &mut out, cancel)
}

#[test]
fn loading_compiles_nothing() -> io::Result<()> {
    // A package whose component bytes are corrupt still loads; compiling fails
    // only when an entry is first used.
    let dir = tempfile::tempdir()?;
    let path = common::package_file(
        dir.path(),
        "corrupt.openpdnr-plugin",
        "org.example.corrupt",
        "1.0.0",
        b"not a wasm component",
    );
    let provider = load_package(&path)?;
    let entries = provider.entries();
    assert_eq!(entries.len(), 1);

    let err = render(entries[0].as_ref(), &CancelToken::new()).expect_err("must fail");
    assert_eq!(common::diagnostic_key(&err), Some("plugin-error-compile"));
    Ok(())
}
