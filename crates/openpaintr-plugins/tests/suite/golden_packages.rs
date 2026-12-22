//! Pins the pixel outputs of the four SDK test packages (`invert-colors`,
//! `box-blur`, `histogram-mean`, and `seeded-noise`) when run through the full
//! operation host (`openpaintr_engine::operations::apply`) across tile
//! boundaries and antialiased selections, before the plugin contract changes
//! (declared source regions, ordered strips, one entry per package), per
//! architecture rule F1.

use crate::common;

use std::{io, path::Path, sync::Arc};

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::{
    operations::{Operation, OperationContext, Origin, ParamBag, ParamValue, Registry, apply},
    selection::{Selection, Shape},
};
use openpaintr_plugins::load_package;

const SIZE: (u32, u32) = (300, 270);

/// 64-bit FNV-1a over the RGBA bytes.
fn fnv1a_pixels(pixels: &[Pixel]) -> u64 {
    pixels
        .iter()
        .flat_map(|pixel| pixel.0)
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        })
}

fn source_pixels() -> Vec<Pixel> {
    (0..SIZE.1)
        .flat_map(|y| {
            (0..SIZE.0).map(move |x| {
                let r = (20 + (x * 13 + y * 7) % 190) as u8;
                let g = (35 + (x * 11 + y * 17) % 175) as u8;
                let b = (15 + (x * 19 + y * 5) % 200) as u8;
                let a = match (x + y * 3) % 5 {
                    0 => 0,
                    1 => 64,
                    2 => 160,
                    _ => 255,
                };
                Pixel([r, g, b, a])
            })
        })
        .collect()
}

fn antialiased_selection() -> Selection {
    let selection = Selection::new(Shape::Ellipse, (40, 30), (290, 262));
    let mut partial_count = 0usize;
    let mut left_of_256 = false;
    let mut right_of_256 = false;
    let mut above_256 = false;
    let mut below_256 = false;

    for y in 0..SIZE.1 {
        for x in 0..SIZE.0 {
            let cov = selection.coverage_u8((x, y));
            if !matches!(cov, 0 | 255) {
                partial_count += 1;
            }
            if cov > 0 {
                if x < 256 {
                    left_of_256 = true;
                } else {
                    right_of_256 = true;
                }
                if y < 256 {
                    above_256 = true;
                } else {
                    below_256 = true;
                }
            }
        }
    }

    assert!(
        partial_count > 0,
        "ellipse selection must have antialiased partial coverage"
    );
    assert!(
        left_of_256 && right_of_256 && above_256 && below_256,
        "ellipse selection must cover pixels on both sides of x = 256 and y = 256"
    );

    selection
}

fn context(selection: Option<&Selection>) -> OperationContext {
    OperationContext {
        size: SIZE,
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel([0, 0, 0, 255]),
        secondary: Pixel([255, 255, 255, 255]),
        selection_bounds: selection.and_then(|sel| sel.bounds(SIZE)),
        seed: 0,
    }
}

fn entry(path: &Path, id: &str) -> io::Result<Arc<dyn Operation>> {
    let provider = load_package(path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let registered: Vec<_> = registry
        .entries()
        .map(|item| item.descriptor().id.as_str().to_owned())
        .collect();
    Ok(registry
        .get(id)
        .unwrap_or_else(|| panic!("missing operation {id}; registered: {registered:?}"))
        .clone())
}

fn run_case(
    operation: &dyn Operation,
    params: &ParamBag,
    source: &[Pixel],
    selection: Option<&Selection>,
) -> io::Result<u64> {
    let out = apply(
        operation,
        context(selection),
        params,
        source,
        selection,
        &CancelToken::new(),
    )?;
    assert_ne!(out, source, "operation must change the picture");

    if let Some(selection) = selection {
        let ((x0, y0), (x1, y1)) = selection.bounds(SIZE).expect("selection has bounds");
        let mut outside_checked = 0usize;
        for y in 0..SIZE.1 {
            for x in 0..SIZE.0 {
                if x < x0 || x > x1 || y < y0 || y > y1 {
                    let index = (y * SIZE.0 + x) as usize;
                    assert_eq!(
                        out[index], source[index],
                        "pixel outside selection bounds ({x}, {y}) changed"
                    );
                    outside_checked += 1;
                }
            }
        }
        assert!(
            outside_checked > 0,
            "selection must leave pixels outside its bounds"
        );
    }

    Ok(fnv1a_pixels(&out))
}

/// Computed by the current, unchanged code on Linux x86_64. It must be
/// checked again on Windows and macOS before portability is assumed.
const INVERT_FULL_HASH: u64 = 0x83ba_14fc_02dd_ec7d;
const INVERT_SELECTED_HASH: u64 = 0xa436_54d5_7619_879a;
const BOX_BLUR_R1_FULL_HASH: u64 = 0x5524_9f09_3b74_8e6f;
const BOX_BLUR_R1_SELECTED_HASH: u64 = 0x2e7f_1e58_9e09_7869;
const BOX_BLUR_R16_FULL_HASH: u64 = 0xb9cb_17a4_01c9_714f;
const BOX_BLUR_R16_SELECTED_HASH: u64 = 0x0cf5_858c_8552_95b6;
const HISTOGRAM_MEAN_FULL_HASH: u64 = 0x7958_d778_67e7_72d5;
const HISTOGRAM_MEAN_SELECTED_HASH: u64 = 0x9d5c_cdac_3729_955f;
const SEEDED_NOISE_COLOR_FULL_HASH: u64 = 0x8e2c_b5be_2e08_6911;
const SEEDED_NOISE_MONO_SELECTED_HASH: u64 = 0x7233_2d28_774a_3533;

#[test]
fn invert_colors_matches_golden_pixels() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("invert-colors");
    let op = entry(&path, "org.example.invert-colors/invert-colors")?;
    let source = source_pixels();
    let selection = antialiased_selection();
    let params = ParamBag::new();

    let full_hash = run_case(op.as_ref(), &params, &source, None)?;
    assert_eq!(
        full_hash, INVERT_FULL_HASH,
        "invert-colors/full hash is {full_hash:#018x}"
    );

    let selected_hash = run_case(op.as_ref(), &params, &source, Some(&selection))?;
    assert_eq!(
        selected_hash, INVERT_SELECTED_HASH,
        "invert-colors/selected hash is {selected_hash:#018x}"
    );

    Ok(())
}

#[test]
fn box_blur_matches_golden_pixels() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("box-blur");
    let op = entry(&path, "org.example.box-blur/box-blur")?;
    let source = source_pixels();
    let selection = antialiased_selection();
    let r1 = ParamBag::new().with("radius", ParamValue::Int(1));
    let r16 = ParamBag::new().with("radius", ParamValue::Int(16));

    let r1_full_hash = run_case(op.as_ref(), &r1, &source, None)?;
    assert_eq!(
        r1_full_hash, BOX_BLUR_R1_FULL_HASH,
        "box-blur/r1/full hash is {r1_full_hash:#018x}"
    );

    let r1_selected_hash = run_case(op.as_ref(), &r1, &source, Some(&selection))?;
    assert_eq!(
        r1_selected_hash, BOX_BLUR_R1_SELECTED_HASH,
        "box-blur/r1/selected hash is {r1_selected_hash:#018x}"
    );

    let r16_full_hash = run_case(op.as_ref(), &r16, &source, None)?;
    assert_eq!(
        r16_full_hash, BOX_BLUR_R16_FULL_HASH,
        "box-blur/r16/full hash is {r16_full_hash:#018x}"
    );

    let r16_selected_hash = run_case(op.as_ref(), &r16, &source, Some(&selection))?;
    assert_eq!(
        r16_selected_hash, BOX_BLUR_R16_SELECTED_HASH,
        "box-blur/r16/selected hash is {r16_selected_hash:#018x}"
    );

    Ok(())
}

#[test]
fn histogram_mean_matches_golden_pixels() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("histogram-mean");
    let op = entry(&path, "org.example.histogram-mean/histogram-mean")?;
    let source = source_pixels();
    let selection = antialiased_selection();
    let params = ParamBag::new();

    let full_hash = run_case(op.as_ref(), &params, &source, None)?;
    assert_eq!(
        full_hash, HISTOGRAM_MEAN_FULL_HASH,
        "histogram-mean/full hash is {full_hash:#018x}"
    );

    let selected_hash = run_case(op.as_ref(), &params, &source, Some(&selection))?;
    assert_eq!(
        selected_hash, HISTOGRAM_MEAN_SELECTED_HASH,
        "histogram-mean/selected hash is {selected_hash:#018x}"
    );

    Ok(())
}

#[test]
fn seeded_noise_matches_golden_pixels() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("seeded-noise");
    let op = entry(&path, "com.example.openpaintr.noise/add-noise")?;
    let source = source_pixels();
    let selection = antialiased_selection();
    let color_params = ParamBag::new()
        .with("intensity", ParamValue::Float(25.0))
        .with("mono", ParamValue::Bool(false))
        .with("seed", ParamValue::Seed(42));
    let mono_params = ParamBag::new()
        .with("intensity", ParamValue::Float(25.0))
        .with("mono", ParamValue::Bool(true))
        .with("seed", ParamValue::Seed(42));

    let color_full_hash = run_case(op.as_ref(), &color_params, &source, None)?;
    assert_eq!(
        color_full_hash, SEEDED_NOISE_COLOR_FULL_HASH,
        "seeded-noise/color/full hash is {color_full_hash:#018x}"
    );

    let mono_selected_hash = run_case(op.as_ref(), &mono_params, &source, Some(&selection))?;
    assert_eq!(
        mono_selected_hash, SEEDED_NOISE_MONO_SELECTED_HASH,
        "seeded-noise/mono/selected hash is {mono_selected_hash:#018x}"
    );

    Ok(())
}
