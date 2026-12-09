//! Invert Colors through the Wasm path against the native entry.

use std::{io, path::PathBuf, sync::Arc, time::Instant};

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::{
    operations::{OperationContext, OperationKind, Origin, ParamBag, Registry, TILE, apply},
    selection::{Selection, Shape},
};
use operation_registry_host::{WasmOperation, WasmProvider};

fn component() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/wasm32-wasip2/release/invert_colors_guest.wasm");
    assert!(
        path.exists(),
        "build the guest first: cargo build --release -p invert-colors-guest --target wasm32-wasip2"
    );
    path
}

fn registry() -> io::Result<Registry> {
    let mut registry = Registry::builtin();
    let wasm = Arc::new(WasmOperation::load(
        &component(),
        "org.example.invert-colors",
    )?);
    let rejected = registry.add(&WasmProvider(wasm), Origin::External);
    assert!(rejected.is_empty());
    Ok(registry)
}

fn picture(size: (u32, u32)) -> Vec<Pixel> {
    (0..size.1)
        .flat_map(|y| {
            (0..size.0)
                .map(move |x| Pixel([x as u8, y as u8, ((x * 7) ^ (y * 3)) as u8, (x + y) as u8]))
        })
        .collect()
}

fn ctx(size: (u32, u32), selection: Option<&Selection>) -> OperationContext {
    OperationContext {
        size,
        primary: Pixel([0, 0, 0, 255]),
        secondary: Pixel([255, 255, 255, 255]),
        selection_bounds: selection.and_then(|selection| selection.bounds(size)),
        seed: 0,
        dpi_x: 96.0,
        dpi_y: 96.0,
    }
}

#[test]
fn the_wasm_entry_is_an_ordinary_adjustment() -> io::Result<()> {
    let registry = registry()?;
    let ids: Vec<_> = registry
        .of_kind(OperationKind::Adjustment)
        .map(|entry| entry.descriptor().id.as_str().to_owned())
        .collect();
    // Package entries come after the native ones.
    assert_eq!(
        ids.last().map(String::as_str),
        Some("org.example.invert-colors")
    );
    assert!(ids.iter().any(|id| id == "openpaintr.invert_colors"));
    assert!(
        ids[..ids.len() - 1]
            .iter()
            .all(|id| id.starts_with("openpaintr."))
    );
    Ok(())
}

#[test]
fn wasm_and_native_produce_identical_pixels() -> io::Result<()> {
    let registry = registry()?;
    let native = registry.get("openpaintr.invert_colors").expect("native");
    let wasm = registry.get("org.example.invert-colors").expect("wasm");
    let size = (700, 530);
    let source = picture(size);
    let ellipse = Selection::new(Shape::Ellipse, (40, 30), (650, 500));
    let cancel = CancelToken::default();
    for selection in [None, Some(&ellipse)] {
        let params = ParamBag::new();
        let a = apply(
            native.as_ref(),
            ctx(size, selection),
            &params,
            &source,
            selection,
            &cancel,
        )?;
        let b = apply(
            wasm.as_ref(),
            ctx(size, selection),
            &params,
            &source,
            selection,
            &cancel,
        )?;
        assert!(
            a == b,
            "pixels differ with selection {}",
            selection.is_some()
        );
        assert_ne!(a, source);
    }
    Ok(())
}

/// `cargo test --release -p operation-registry-host -- --ignored --nocapture`
#[test]
#[ignore = "measurement"]
fn measure_tile_overhead() -> io::Result<()> {
    let registry = registry()?;
    let size = (4096, 4096);
    let source = picture(size);
    let cancel = CancelToken::default();
    let tiles = (size.0 / TILE) * (size.1 / TILE);
    for id in ["openpaintr.invert_colors", "org.example.invert-colors"] {
        let entry = registry.get(id).expect("entry");
        apply(
            entry.as_ref(),
            ctx(size, None),
            &ParamBag::new(),
            &source,
            None,
            &cancel,
        )?;
        let runs = 5;
        let start = Instant::now();
        for _ in 0..runs {
            apply(
                entry.as_ref(),
                ctx(size, None),
                &ParamBag::new(),
                &source,
                None,
                &cancel,
            )?;
        }
        let each = start.elapsed() / runs;
        println!(
            "{id}: {:.1} ms per 4096×4096 apply, {:.1} µs per {TILE}×{TILE} tile ({tiles} tiles, {} threads)",
            each.as_secs_f64() * 1e3,
            each.as_secs_f64() * 1e6 / f64::from(tiles),
            std::thread::available_parallelism().map_or(1, usize::from),
        );
    }
    Ok(())
}

/// The cost of one `render_tile` call alone, on one thread, without the host's
/// reading and compositing.
#[test]
#[ignore = "measurement"]
fn measure_one_tile_call() -> io::Result<()> {
    use openpaintr_engine::operations::TileView;
    let registry = registry()?;
    let size = (TILE, TILE);
    let source = picture(size);
    let view = TileView {
        origin: (0, 0),
        size,
        halo: 0,
        pixels: &source,
        sources: &[],
    };
    let mut out = vec![Pixel::default(); source.len()];
    for id in ["openpaintr.invert_colors", "org.example.invert-colors"] {
        let entry = registry.get(id).expect("entry");
        let context = ctx(size, None);
        let cancel = CancelToken::new();
        entry.render_tile(&context, &ParamBag::new(), None, &view, &mut out, &cancel)?;
        let calls = 2000;
        let start = Instant::now();
        for _ in 0..calls {
            entry.render_tile(&context, &ParamBag::new(), None, &view, &mut out, &cancel)?;
        }
        println!(
            "{id}: {:.1} µs per render_tile call",
            start.elapsed().as_secs_f64() * 1e6 / f64::from(calls)
        );
    }
    Ok(())
}
