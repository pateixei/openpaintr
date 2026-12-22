use crate::reference;

use std::io;

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::{
    operations::{OperationContext, Origin, ParamBag, ParamValue, Registry, TILE, TileView, apply},
    selection::{Selection, Shape},
};
use openpaintr_plugins::load_package;

fn context(size: (u32, u32), selection: Option<&Selection>, seed: u64) -> OperationContext {
    OperationContext {
        size,
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel([0, 0, 0, 255]),
        secondary: Pixel([255, 255, 255, 255]),
        selection_bounds: selection.and_then(|sel| sel.bounds(size)),
        seed,
    }
}

fn map_matrix(name: &str, test: u32) -> u32 {
    match name {
        "Bayer 2x2" => 0,
        "Bayer 4x4" => 1,
        "Bayer 8x8" => 2,
        "Bayer 16x16" => 3,
        "Spiral 4x4" => 4,
        "Spiral 8x8" => 5,
        "Dual Spiral 4x4" => 6,
        "Dual Spiral 8x8" => 7,
        "Blue Noise 16x16" => 8,
        "Blue Noise 32x32" => 9,
        "Blue Noise 64x64" => 10,
        "White Noise 8x8" => 11,
        "White Noise 16x16" => 12,
        "White Noise 32x32" => 13,
        "White Noise 64x64" => 14,
        other => panic!("test {test}: unknown Matrix {other:?}"),
    }
}

fn map_params(case: &reference::Case) -> ParamBag {
    let mut params = ParamBag::new();
    for (key, value) in &case.parameters {
        match key.as_str() {
            "Matrix" => {
                params.set(
                    String::from("matrix"),
                    ParamValue::Choice(map_matrix(value, case.test)),
                );
            }
            "Levels" => {
                let parsed: i32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Levels {value:?}: {err}", case.test)
                });
                params.set(String::from("levels"), ParamValue::Int(parsed));
            }
            "Strength" => {
                let parsed: i32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Strength {value:?}: {err}", case.test)
                });
                params.set(String::from("strength"), ParamValue::Int(parsed));
            }
            other => panic!("test {}: unexpected parameter {other:?}", case.test),
        }
    }
    params.set(String::from("seed"), ParamValue::Seed(0));
    params
}

struct CaseTolerance {
    test: u32,
    max: [u8; 4],
    mean: [f64; 4],
}

// Measured on Linux x86_64 on 2026-12-10 with the fitted Paint.NET 5.2
// model (straight sRGB per channel, centered threshold (m + 0.5) / denom - 0.5
// anchored at document (0, 0), IEEE 754 ties-to-even quantization, alpha
// preserved). Max tolerances are the measured per-channel maxima; mean
// tolerances are the measured per-channel means rounded up to two decimal
// places.
//
// Target: max <= 2 and mean <= 0.50 per channel. All 15 verified cases match
// bit-for-bit (max = 0, mean = 0.00, differing = 0). Dual Spiral 8x8, Blue Noise
// 16x16/32x32/64x64, and White Noise 8x8/16x16/32x32/64x64 have no Paint.NET
// reference and are unverified against Paint.NET outputs.
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 319,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 320,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 321,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 322,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 323,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 324,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 325,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 326,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 327,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 328,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 329,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 330,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 331,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 332,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 333,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
];

#[test]
fn ordered_dither_matches_paint_net_references() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("ordered-dither");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.ordered-dither/ordered-dither")
        .expect("ordered-dither operation registered");

    let cancel = CancelToken::new();
    let mut tested = 0_usize;

    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("Ordered Dither"))
    {
        let params = map_params(&case);
        let (size, input_pixels) = reference::input(&case);
        let (exp_size, expected_pixels) = reference::expected(&case);
        assert_eq!(size, exp_size, "test {} size mismatch", case.test);

        let actual = apply(
            op.as_ref(),
            context(size, None, 0),
            &params,
            &input_pixels,
            None,
            &cancel,
        )?;
        let diff = reference::fidelity(&actual, &expected_pixels);
        println!(
            "case {:3} | {:52} | max=[{:3}, {:3}, {:3}, {:3}] | mean=[{:.4}, {:.4}, {:.4}, {:.4}] | differing={}",
            case.test,
            case.output,
            diff.max[0],
            diff.max[1],
            diff.max[2],
            diff.max[3],
            diff.mean[0],
            diff.mean[1],
            diff.mean[2],
            diff.mean[3],
            diff.differing,
        );

        let tol = TOLERANCES
            .iter()
            .find(|t| t.test == case.test)
            .unwrap_or_else(|| panic!("missing tolerance entry for test {}", case.test));
        for c in 0..4 {
            assert!(
                diff.max[c] <= tol.max[c],
                "test {} ({}) channel {c} max {} exceeds tolerance {}",
                case.test,
                case.output,
                diff.max[c],
                tol.max[c]
            );
            assert!(
                diff.mean[c] <= tol.mean[c],
                "test {} ({}) channel {c} mean {:.6} exceeds tolerance {:.2}",
                case.test,
                case.output,
                diff.mean[c],
                tol.mean[c]
            );
        }
        tested += 1;
    }

    assert_eq!(tested, TOLERANCES.len());
    assert_eq!(tested, 15);
    Ok(())
}

#[test]
fn ordered_dither_tiled_matches_single_tile_whole_image() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("ordered-dither");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.ordered-dither/ordered-dither")
        .expect("ordered-dither operation registered");

    let source_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let ((src_w, src_h), src_pixels) = reference::input(&source_case);

    // 533 x 307 exceeds TILE (256) and avoids aligning with any matrix period (2, 4, 8, 16, 32, 64).
    let (w, h) = (533_u32, 307_u32);
    assert!(w > TILE && h > TILE);
    let mut tiled_input = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let sy = (y % src_h) as usize;
        for x in 0..w {
            let sx = (x % src_w) as usize;
            tiled_input.push(src_pixels[sy * (src_w as usize) + sx]);
        }
    }

    let cancel = CancelToken::new();
    for (matrix, levels, strength, seed) in [
        (2_u32, 4_i32, 100_i32, 0_u64), // Bayer 8x8
        (3, 4, 100, 0),                 // Bayer 16x16
        (5, 6, 80, 0),                  // Spiral 8x8
        (7, 4, 100, 0),                 // Dual Spiral 8x8
        (8, 4, 100, 42),                // Blue Noise 16x16
        (12, 4, 100, 42),               // White Noise 16x16
    ] {
        let ctx = context((w, h), None, 7);
        let mut params = ParamBag::new();
        params.set(String::from("matrix"), ParamValue::Choice(matrix));
        params.set(String::from("levels"), ParamValue::Int(levels));
        params.set(String::from("strength"), ParamValue::Int(strength));
        params.set(String::from("seed"), ParamValue::Seed(seed));

        let tiled = apply(
            op.as_ref(),
            ctx.clone(),
            &params,
            &tiled_input,
            None,
            &cancel,
        )?;
        let validated = op.validate(&ctx, &params, &cancel)?;
        let view = TileView {
            origin: (0, 0),
            size: (w, h),
            halo: 0,
            pixels: &tiled_input,
            sources: &[],
        };
        let mut single = vec![Pixel::default(); (w * h) as usize];
        op.render_tile(&ctx, &validated, None, &view, &mut single, &cancel)?;
        assert_eq!(
            tiled, single,
            "tiled output differed from single-tile whole-image for matrix={matrix}"
        );
    }

    // Explicit non-aligned 37 x 29 tiles over a 100 x 90 image: tile origins (37, 0), (74, 29), etc.
    // never align with matrix periods 2, 4, 8, 16, 32, or 64.
    let (cw, ch) = (100_u32, 90_u32);
    let mut crop = Vec::with_capacity((cw * ch) as usize);
    for y in 0..ch {
        let row_start = (y * src_w) as usize;
        crop.extend_from_slice(&src_pixels[row_start..row_start + cw as usize]);
    }

    for (matrix, seed) in [(2_u32, 0_u64), (3, 0), (5, 0), (8, 42), (12, 42)] {
        let ctx = context((cw, ch), None, 11);
        let mut params = ParamBag::new();
        params.set(String::from("matrix"), ParamValue::Choice(matrix));
        params.set(String::from("levels"), ParamValue::Int(4));
        params.set(String::from("strength"), ParamValue::Int(100));
        params.set(String::from("seed"), ParamValue::Seed(seed));
        let validated = op.validate(&ctx, &params, &cancel)?;

        let whole_view = TileView {
            origin: (0, 0),
            size: (cw, ch),
            halo: 0,
            pixels: &crop,
            sources: &[],
        };
        let mut whole = vec![Pixel::default(); (cw * ch) as usize];
        op.render_tile(&ctx, &validated, None, &whole_view, &mut whole, &cancel)?;

        let mut stitched = vec![Pixel::default(); (cw * ch) as usize];
        let (tw, th) = (37_u32, 29_u32);
        let mut ty = 0_u32;
        while ty < ch {
            let tile_h = (ch - ty).min(th);
            let mut tx = 0_u32;
            while tx < cw {
                let tile_w = (cw - tx).min(tw);
                let mut tile_in = Vec::with_capacity((tile_w * tile_h) as usize);
                for y in ty..ty + tile_h {
                    let row_start = (y * cw + tx) as usize;
                    tile_in.extend_from_slice(&crop[row_start..row_start + tile_w as usize]);
                }
                let view = TileView {
                    origin: (tx, ty),
                    size: (tile_w, tile_h),
                    halo: 0,
                    pixels: &tile_in,
                    sources: &[],
                };
                let mut tile_out = vec![Pixel::default(); (tile_w * tile_h) as usize];
                op.render_tile(&ctx, &validated, None, &view, &mut tile_out, &cancel)?;
                for row in 0..tile_h {
                    let dst_start = ((ty + row) * cw + tx) as usize;
                    let src_start = (row * tile_w) as usize;
                    stitched[dst_start..dst_start + tile_w as usize]
                        .copy_from_slice(&tile_out[src_start..src_start + tile_w as usize]);
                }
                tx += tw;
            }
            ty += th;
        }

        assert_eq!(
            stitched, whole,
            "non-aligned 37x29 tiles differed from whole image for matrix={matrix}"
        );
    }

    Ok(())
}

#[test]
fn ordered_dither_respects_antialiased_selection() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("ordered-dither");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.ordered-dither/ordered-dither")
        .expect("ordered-dither operation registered");

    let source_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let (size, input_pixels) = reference::input(&source_case);

    let selection = Selection::new(Shape::Ellipse, (40, 30), (216, 226));
    let mut outside_count = 0_usize;
    let mut partial_count = 0_usize;
    let mut inside_count = 0_usize;
    for y in 0..size.1 {
        for x in 0..size.0 {
            match selection.coverage_u8((x, y)) {
                0 => outside_count += 1,
                255 => inside_count += 1,
                _ => partial_count += 1,
            }
        }
    }
    assert!(outside_count > 0 && partial_count > 0 && inside_count > 0);

    let mut params = ParamBag::new();
    params.set(String::from("matrix"), ParamValue::Choice(2));
    params.set(String::from("levels"), ParamValue::Int(4));
    params.set(String::from("strength"), ParamValue::Int(100));
    params.set(String::from("seed"), ParamValue::Seed(0));

    let cancel = CancelToken::new();
    let full = apply(
        op.as_ref(),
        context(size, None, 0),
        &params,
        &input_pixels,
        None,
        &cancel,
    )?;
    let selected = apply(
        op.as_ref(),
        context(size, Some(&selection), 0),
        &params,
        &input_pixels,
        Some(&selection),
        &cancel,
    )?;
    assert_ne!(full, input_pixels);
    assert_ne!(selected, input_pixels);
    assert_ne!(selected, full);

    let mut inside_changed = 0_usize;
    let mut partial_blended = 0_usize;
    for y in 0..size.1 {
        for x in 0..size.0 {
            let idx = (y * size.0 + x) as usize;
            match selection.coverage_u8((x, y)) {
                0 => assert_eq!(
                    selected[idx], input_pixels[idx],
                    "pixel outside selection ({x}, {y}) changed"
                ),
                255 => {
                    assert_eq!(
                        selected[idx], full[idx],
                        "pixel fully inside selection ({x}, {y}) differed from unselected ordered-dither"
                    );
                    if selected[idx] != input_pixels[idx] {
                        inside_changed += 1;
                    }
                }
                _ => {
                    if selected[idx] != input_pixels[idx] && selected[idx] != full[idx] {
                        partial_blended += 1;
                    }
                }
            }
        }
    }
    assert!(inside_changed > 0);
    assert!(partial_blended > 0);
    Ok(())
}
