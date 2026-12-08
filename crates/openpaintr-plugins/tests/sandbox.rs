//! Cancellation, limits, the import rule, and lazy compilation of the sandbox.

mod common;

use std::{
    io,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::operations::{Operation, OperationContext, ParamBag, TileView};
use openpaintr_plugins::{RuntimeLimits, load_package, load_package_with};

fn first_entry(path: &std::path::Path, limits: RuntimeLimits) -> io::Result<Arc<dyn Operation>> {
    let provider = load_package_with(path, limits)?;
    let entries = openpaintr_engine::operations::OperationProvider::entries(&provider);
    Ok(entries.into_iter().next().expect("one entry"))
}

/// Runs one tile of a 4 × 4 picture through `entry`, with the given token.
fn render(entry: &dyn Operation, cancel: &CancelToken) -> io::Result<()> {
    let size = (4, 4);
    let pixels = vec![Pixel([10, 20, 30, 255]); 16];
    let tile = TileView {
        origin: (0, 0),
        size,
        halo: 0,
        pixels: &pixels,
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

fn short_limits(time: Duration) -> RuntimeLimits {
    RuntimeLimits {
        time,
        memory_bytes: RuntimeLimits::DEFAULT.memory_bytes,
    }
}

#[test]
fn a_cancelled_call_stops_within_a_second() -> io::Result<()> {
    let wasm = common::guest_component("loop");
    let dir = tempfile::tempdir()?;
    let path = common::package_file(
        dir.path(),
        "loop.openpdnr-plugin",
        "org.example.loop",
        "1.0.0",
        &wasm,
    );
    let entry = first_entry(&path, RuntimeLimits::DEFAULT)?;

    let cancel = CancelToken::new();
    let started = Instant::now();
    let result = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(100));
            cancel.cancel();
        });
        render(entry.as_ref(), &cancel)
    });
    let elapsed = started.elapsed();

    let err = result.expect_err("a looping call must not succeed");
    assert_eq!(common::diagnostic_key(&err), Some("plugin-error-cancelled"));
    assert!(
        elapsed < Duration::from_secs(1),
        "stopped after {elapsed:?}"
    );
    Ok(())
}

#[test]
fn a_call_stops_at_the_time_limit() -> io::Result<()> {
    let wasm = common::guest_component("loop");
    let dir = tempfile::tempdir()?;
    let path = common::package_file(
        dir.path(),
        "loop.openpdnr-plugin",
        "org.example.loop",
        "1.0.0",
        &wasm,
    );
    let entry = first_entry(&path, short_limits(Duration::from_millis(200)))?;

    let started = Instant::now();
    let err = render(entry.as_ref(), &CancelToken::new()).expect_err("must time out");
    let elapsed = started.elapsed();

    assert_eq!(common::diagnostic_key(&err), Some("plugin-error-run"));
    assert!(
        elapsed < Duration::from_secs(2),
        "stopped after {elapsed:?}"
    );
    Ok(())
}

#[test]
fn growing_memory_past_the_limit_fails_the_call() -> io::Result<()> {
    let wasm = common::guest_component("alloc");
    let dir = tempfile::tempdir()?;
    let path = common::package_file(
        dir.path(),
        "alloc.openpdnr-plugin",
        "org.example.alloc",
        "1.0.0",
        &wasm,
    );
    let entry = first_entry(&path, RuntimeLimits::DEFAULT)?;

    let err = render(entry.as_ref(), &CancelToken::new()).expect_err("must fail");
    assert_eq!(common::diagnostic_key(&err), Some("plugin-error-run"));
    Ok(())
}

#[test]
fn a_trapping_call_is_reported_and_the_next_call_runs() -> io::Result<()> {
    let wasm = common::guest_component("trap");
    let dir = tempfile::tempdir()?;
    let path = common::package_file(
        dir.path(),
        "trap.openpdnr-plugin",
        "org.example.trap",
        "1.0.0",
        &wasm,
    );
    let entry = first_entry(&path, RuntimeLimits::DEFAULT)?;

    for _ in 0..2 {
        let err = render(entry.as_ref(), &CancelToken::new()).expect_err("must trap");
        assert_eq!(common::diagnostic_key(&err), Some("plugin-error-run"));
    }
    Ok(())
}

#[test]
fn a_component_with_a_forbidden_import_is_refused_at_its_first_call() -> io::Result<()> {
    let wasm = common::guest_component("imports-fs");
    let dir = tempfile::tempdir()?;
    let path = common::package_file(
        dir.path(),
        "fs.openpdnr-plugin",
        "org.example.fs",
        "1.0.0",
        &wasm,
    );
    let entry = first_entry(&path, RuntimeLimits::DEFAULT)?;

    let err = render(entry.as_ref(), &CancelToken::new()).expect_err("must be refused");
    assert_eq!(common::diagnostic_key(&err), Some("plugin-error-import"));
    Ok(())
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
    let entries = openpaintr_engine::operations::OperationProvider::entries(&provider);
    assert_eq!(entries.len(), 1);

    let err = render(entries[0].as_ref(), &CancelToken::new()).expect_err("must fail");
    assert_eq!(common::diagnostic_key(&err), Some("plugin-error-compile"));
    Ok(())
}
