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

fn map_params(case: &reference::Case) -> ParamBag {
    let mut params = ParamBag::new();
    let mut cx: Option<f32> = None;
    let mut cy: Option<f32> = None;

    for (key, value) in &case.parameters {
        match key.as_str() {
            "Center X" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Center X {value:?}: {err}", case.test)
                });
                cx = Some(parsed);
            }
            "Center Y" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Center Y {value:?}: {err}", case.test)
                });
                cy = Some(parsed);
            }
            "Radius" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Radius {value:?}: {err}", case.test)
                });
                params.set(String::from("radius"), ParamValue::Float(parsed));
            }
            "Strength" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Strength {value:?}: {err}", case.test)
                });
                params.set(String::from("strength"), ParamValue::Float(parsed));
            }
            other => panic!("test {}: unexpected parameter {other:?}", case.test),
        }
    }

    if cx.is_some() || cy.is_some() {
        params.set(
            String::from("center"),
            ParamValue::Pair(cx.unwrap_or(0.0), cy.unwrap_or(0.0)),
        );
    }
    params
}

struct CaseTolerance {
    test: u32,
    max: [u8; 4],
    mean: [f64; 4],
}

// Measured on Linux x86_64 on 2026-12-10, with the fitted Paint.NET 5.2
// model (IEC 61966-2-1 linear light, center ((1+cx)*W/2, (1+cy)*H/2),
// max_r = radius * min(W, H), cos(t^2 * pi/2)^4 falloff, straight RGB with
// alpha preserved). Max tolerances are the measured per-channel maxima; mean
// tolerances are the measured per-channel means rounded up to two decimal
// places.
//
// Target: max <= 2 and mean <= 0.50 per channel. All 12 cases meet the target.
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 301,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 302,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 303,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 304,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 305,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 306,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 307,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 308,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 309,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 310,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 311,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 1015,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
];

#[test]
fn vignette_matches_paint_net_references() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("vignette");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.vignette/vignette")
        .expect("vignette operation registered");

    let cancel = CancelToken::new();
    let mut tested = 0_usize;

    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("Vignette"))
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
        if matches!(case.test, 302 | 308) {
            assert_eq!(
                actual, input_pixels,
                "test {} ({}) must preserve input identically",
                case.test, case.output
            );
        }

        let diff = reference::fidelity(&actual, &expected_pixels);
        println!(
            "case {:3} | {:44} | max=[{:3}, {:3}, {:3}, {:3}] | mean=[{:.4}, {:.4}, {:.4}, {:.4}]",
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
    assert_eq!(tested, 12);
    Ok(())
}

#[test]
fn vignette_tiled_matches_single_tile_whole_image() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("vignette");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.vignette/vignette")
        .expect("vignette operation registered");

    let source_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let ((src_w, src_h), src_pixels) = reference::input(&source_case);

    // 600 x 300 exceeds TILE (256), so operations::apply splits across 3 x 2 tiles.
    let (w, h) = (600_u32, 300_u32);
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
    for (cx, cy, radius, strength) in [
        (0.0_f32, 0.0_f32, 0.5_f32, 1.0_f32),
        (-0.3, 0.4, 0.5, 1.0),
        (0.0, 0.0, 0.1, 1.0),
        (0.0, 0.0, 1.67, 0.6),
        (0.0, 0.0, 0.5, 0.0),
    ] {
        let ctx = context((w, h), None, 0);
        let mut params = ParamBag::new();
        params.set(String::from("center"), ParamValue::Pair(cx, cy));
        params.set(String::from("radius"), ParamValue::Float(radius));
        params.set(String::from("strength"), ParamValue::Float(strength));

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
            "tiled output differed from single-tile whole-image for center=({cx},{cy}), radius={radius}, strength={strength}"
        );
    }

    Ok(())
}

#[test]
fn vignette_respects_antialiased_selection() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("vignette");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.vignette/vignette")
        .expect("vignette operation registered");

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
    params.set(String::from("center"), ParamValue::Pair(0.0, 0.0));
    params.set(String::from("radius"), ParamValue::Float(0.5));
    params.set(String::from("strength"), ParamValue::Float(1.0));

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
                        "pixel fully inside selection ({x}, {y}) differed from unselected vignette"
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
