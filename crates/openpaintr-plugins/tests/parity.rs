mod common;

use std::io;

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::operations::{
    OperationContext, OperationKind, Origin, ParamBag, Registry, TileView,
};
use openpaintr_plugins::load_package;

fn picture(size: (u32, u32)) -> Vec<Pixel> {
    (0..size.1)
        .flat_map(|y| {
            (0..size.0)
                .map(move |x| Pixel([x as u8, y as u8, ((x * 7) ^ (y * 3)) as u8, (x + y) as u8]))
        })
        .collect()
}

fn ctx(size: (u32, u32)) -> OperationContext {
    OperationContext {
        size,
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel([0, 0, 0, 255]),
        secondary: Pixel([255, 255, 255, 255]),
        selection_bounds: None,
        seed: 0,
    }
}

#[test]
fn the_package_entry_matches_the_native_invert_colors() -> io::Result<()> {
    let (_dir, package_path) = common::build_invert_package();
    let provider = load_package(&package_path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");

    let native = registry.get("openpaintr.invert_colors").expect("native");
    let package_id = format!("{}/invert-colors", common::PACKAGE_ID);
    let wasm = registry.get(&package_id).expect("package entry");

    let size = (64, 48);
    let source = picture(size);
    let tile = TileView {
        origin: (0, 0),
        size,
        halo: 0,
        pixels: &source,
    };
    let context = ctx(size);
    let params = ParamBag::new();
    let cancel = CancelToken::new();

    let mut native_out = vec![Pixel::default(); source.len()];
    let mut wasm_out = vec![Pixel::default(); source.len()];
    native.render_tile(&context, &params, None, &tile, &mut native_out, &cancel)?;
    wasm.render_tile(&context, &params, None, &tile, &mut wasm_out, &cancel)?;

    assert_eq!(wasm_out, native_out);
    assert_ne!(wasm_out, source);
    Ok(())
}

#[test]
fn the_entry_is_an_ordinary_adjustment() -> io::Result<()> {
    let (_dir, package_path) = common::build_invert_package();
    let provider = load_package(&package_path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");

    let adjustments: Vec<_> = registry.of_kind(OperationKind::Adjustment).collect();
    let expected_id = format!("{}/invert-colors", common::PACKAGE_ID);
    let last = adjustments.last().expect("at least one adjustment");
    assert_eq!(last.descriptor().id.as_str(), expected_id);
    assert_eq!(last.descriptor().kind, OperationKind::Adjustment);
    assert!(
        adjustments[..adjustments.len() - 1]
            .iter()
            .all(|entry| entry.descriptor().id.as_str().starts_with("openpaintr."))
    );
    Ok(())
}
