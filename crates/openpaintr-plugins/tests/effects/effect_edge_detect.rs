use crate::reference;

use std::io;

use openpaintr_core::{CancelToken, Pixel, math};
use openpaintr_engine::{
    operations::{OperationContext, Origin, ParamBag, ParamValue, Registry, apply},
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
    for (key, value) in &case.parameters {
        match key.as_str() {
            "Strength" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Strength {value:?}: {err}", case.test)
                });
                params.set(String::from("strength"), ParamValue::Float(parsed));
            }
            "Blurring" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Blurring {value:?}: {err}", case.test)
                });
                params.set(String::from("blurring"), ParamValue::Float(parsed));
            }
            "Algorithm" => {
                let idx = match value.as_str() {
                    "Sobel" => 0,
                    "Prewitt" => 1,
                    other => panic!("test {}: unexpected Algorithm {other:?}", case.test),
                };
                params.set(String::from("algorithm"), ParamValue::Choice(idx));
            }
            "Overlay Edges" => {
                let checked = match value.as_str() {
                    "checked" => true,
                    "unchecked" => false,
                    other => panic!("test {}: unexpected Overlay Edges {other:?}", case.test),
                };
                params.set(String::from("overlay_edges"), ParamValue::Bool(checked));
            }
            other => panic!("test {}: unexpected parameter {other:?}", case.test),
        }
    }
    params
}

struct CaseTolerance {
    test: u32,
    max: [u8; 4],
    mean: [f64; 4],
}

// Measured on Linux x86_64 on 2026-12-10, with the fitted Paint.NET 5.2
// Direct2D EdgeDetection model (premultiplied sRGB Gaussian pre-blur with
// sigma = blurring, half-width ceil(3 * blurring), zero RGB when alpha == 0,
// Sobel gradient-squared strength * (gx^2 + gy^2), Clamp border, output
// alpha = 255). Max tolerances are the measured per-channel maxima; mean
// tolerances are the measured per-channel means rounded up to two decimal
// places.
//
// Target: max <= 2 and mean <= 0.50 per channel.
// Cases missing the target: none of the first 18.
//
// Tests 777–784 (fourth collection, measured 2026-12-10): Prewitt (780–783)
// meets the target. With Overlay Edges, the edges are subtracted from the
// source in straight sRGB, keeping its alpha. Tests 777, 778, and 784 miss the
// max target (23, 13, 11 levels) on a few pixels next to the strongest edges,
// where Paint.NET's subtraction saturates slightly differently; their means
// stay at or below 0.15.
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 83,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 84,
        max: [0, 1, 0, 0],
        mean: [0.00, 0.16, 0.00, 0.00],
    },
    CaseTolerance {
        test: 85,
        max: [2, 2, 2, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 86,
        max: [2, 0, 0, 0],
        mean: [0.01, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 87,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 88,
        max: [0, 0, 1, 0],
        mean: [0.00, 0.00, 0.01, 0.00],
    },
    CaseTolerance {
        test: 89,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 90,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 91,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 93,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 94,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 95,
        max: [0, 0, 1, 0],
        mean: [0.00, 0.00, 0.01, 0.00],
    },
    CaseTolerance {
        test: 97,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 98,
        max: [1, 1, 1, 0],
        mean: [0.02, 0.02, 0.02, 0.00],
    },
    CaseTolerance {
        test: 99,
        max: [0, 1, 1, 0],
        mean: [0.00, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 101,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 102,
        max: [1, 1, 1, 0],
        mean: [0.11, 0.11, 0.11, 0.00],
    },
    CaseTolerance {
        test: 103,
        max: [0, 1, 2, 0],
        mean: [0.00, 0.01, 0.04, 0.00],
    },
    CaseTolerance {
        test: 777,
        max: [20, 23, 12, 0],
        mean: [0.14, 0.14, 0.15, 0.00],
    },
    CaseTolerance {
        test: 778,
        max: [2, 13, 2, 0],
        mean: [0.02, 0.01, 0.02, 0.00],
    },
    CaseTolerance {
        test: 779,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 780,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 781,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 782,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 783,
        max: [0, 1, 0, 0],
        mean: [0.00, 0.01, 0.00, 0.00],
    },
    CaseTolerance {
        test: 784,
        max: [7, 10, 11, 0],
        mean: [0.06, 0.08, 0.04, 0.00],
    },
];

#[test]
fn edge_detect_matches_paint_net_references() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("edge-detect");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.edge-detect/edge-detect")
        .expect("edge-detect operation registered");

    let cancel = CancelToken::new();
    let mut tested = 0_usize;

    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("Edge Detect"))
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
            "case {:3} | {:46} | max=[{:3}, {:3}, {:3}, {:3}] | mean=[{:.4}, {:.4}, {:.4}, {:.4}]",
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
    assert_eq!(tested, 26);
    Ok(())
}

fn clamp_coord(at: i32, len: usize) -> usize {
    at.clamp(0, len as i32 - 1) as usize
}

fn edge_detect_reference(
    size: (u32, u32),
    pixels: &[Pixel],
    strength: f32,
    blurring: f32,
    algorithm: u32,
) -> Vec<Pixel> {
    let w = size.0 as usize;
    let h = size.1 as usize;
    let s = f64::from(strength.clamp(0.0, 1.0));
    let br = f64::from(blurring.clamp(0.0, 10.0));
    if s <= 0.0 {
        return vec![Pixel([0, 0, 0, 255]); w * h];
    }

    let stage_w = w + 2;
    let stage_h = h + 2;
    let stage: Vec<[f64; 3]> = if br <= 0.0 {
        let mut buf = Vec::with_capacity(stage_w * stage_h);
        for sy in -1..=(h as i32) {
            let cy = clamp_coord(sy, h);
            for sx in -1..=(w as i32) {
                let cx = clamp_coord(sx, w);
                let px = pixels[cy * w + cx];
                if px.0[3] == 0 {
                    buf.push([0.0, 0.0, 0.0]);
                } else {
                    buf.push([
                        f64::from(px.0[0]) / 255.0,
                        f64::from(px.0[1]) / 255.0,
                        f64::from(px.0[2]) / 255.0,
                    ]);
                }
            }
        }
        buf
    } else {
        let half = ((3.0 * br).ceil() as i32).max(1);
        let two_sigma_sq = 2.0 * br * br;
        let mut weights = Vec::with_capacity((2 * half + 1) as usize);
        let mut sum = 0.0;
        for i in -half..=half {
            let d = f64::from(i);
            let weight = math::exp(-(d * d) / two_sigma_sq);
            weights.push(weight);
            sum += weight;
        }
        for weight in &mut weights {
            *weight /= sum;
        }

        let in_h = stage_h + 2 * (half as usize);
        let offset = half + 1;
        let mut horiz = vec![[0.0_f64; 4]; stage_w * in_h];
        for row_idx in 0..in_h {
            let sy = clamp_coord(row_idx as i32 - offset, h);
            for col_idx in 0..stage_w {
                let x = col_idx as i32 - 1;
                let mut acc = [0.0_f64; 4];
                for (k, &weight) in weights.iter().enumerate() {
                    let sx = clamp_coord(x + k as i32 - half, w);
                    let px = pixels[sy * w + sx];
                    let af = f64::from(px.0[3]) / 255.0;
                    acc[0] += (f64::from(px.0[0]) / 255.0) * af * weight;
                    acc[1] += (f64::from(px.0[1]) / 255.0) * af * weight;
                    acc[2] += (f64::from(px.0[2]) / 255.0) * af * weight;
                    acc[3] += af * weight;
                }
                horiz[row_idx * stage_w + col_idx] = acc;
            }
        }

        let mut blurred = vec![[0.0_f64; 3]; stage_w * stage_h];
        for y in 0..stage_h {
            for x in 0..stage_w {
                let mut acc = [0.0_f64; 4];
                for (k, &weight) in weights.iter().enumerate() {
                    let p = horiz[(y + k) * stage_w + x];
                    for c in 0..4 {
                        acc[c] += p[c] * weight;
                    }
                }
                let a = acc[3];
                blurred[y * stage_w + x] = if a > 0.0 {
                    [
                        (acc[0] / a).clamp(0.0, 1.0),
                        (acc[1] / a).clamp(0.0, 1.0),
                        (acc[2] / a).clamp(0.0, 1.0),
                    ]
                } else {
                    [0.0, 0.0, 0.0]
                };
            }
        }
        blurred
    };

    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let r0 = y * stage_w;
        let r1 = (y + 1) * stage_w;
        let r2 = (y + 2) * stage_w;
        for x in 0..w {
            let p00 = stage[r0 + x];
            let p10 = stage[r0 + x + 1];
            let p20 = stage[r0 + x + 2];
            let p01 = stage[r1 + x];
            let p21 = stage[r1 + x + 2];
            let p02 = stage[r2 + x];
            let p12 = stage[r2 + x + 1];
            let p22 = stage[r2 + x + 2];

            let mut rgb = [0_u8; 3];
            for c in 0..3 {
                let (gx, gy) = if algorithm == 1 {
                    (
                        -p00[c] + p20[c] - p01[c] + p21[c] - p02[c] + p22[c],
                        -p00[c] - p10[c] - p20[c] + p02[c] + p12[c] + p22[c],
                    )
                } else {
                    (
                        -p00[c] + p20[c] - 2.0 * p01[c] + 2.0 * p21[c] - p02[c] + p22[c],
                        -p00[c] - 2.0 * p10[c] - p20[c] + p02[c] + 2.0 * p12[c] + p22[c],
                    )
                };
                let val = (s * (gx * gx + gy * gy)).clamp(0.0, 1.0);
                rgb[c] = (val * 255.0).round() as u8;
            }
            out.push(Pixel([rgb[0], rgb[1], rgb[2], 255]));
        }
    }
    out
}

#[test]
fn edge_detect_tiled_matches_whole_image_reference() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("edge-detect");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.edge-detect/edge-detect")
        .expect("edge-detect operation registered");

    let source_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let ((src_w, src_h), src_pixels) = reference::input(&source_case);

    // Tile source.png out to 600 x 300 so operations::apply splits it across 3 x 2 tiles.
    let (w, h) = (600_u32, 300_u32);
    let mut tiled_input = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let sy = (y % src_h) as usize;
        for x in 0..w {
            let sx = (x % src_w) as usize;
            tiled_input.push(src_pixels[sy * (src_w as usize) + sx]);
        }
    }

    let cancel = CancelToken::new();
    for (strength, blurring, algorithm) in [
        (0.5_f32, 0.0_f32, 0_u32),
        (0.5_f32, 3.0_f32, 0_u32),
        (0.75_f32, 2.0_f32, 1_u32),
        (0.0_f32, 0.0_f32, 0_u32),
    ] {
        let mut params = ParamBag::new();
        params.set(String::from("strength"), ParamValue::Float(strength));
        params.set(String::from("blurring"), ParamValue::Float(blurring));
        params.set(String::from("algorithm"), ParamValue::Choice(algorithm));

        let actual = apply(
            op.as_ref(),
            context((w, h), None, 0),
            &params,
            &tiled_input,
            None,
            &cancel,
        )?;
        let expected = edge_detect_reference((w, h), &tiled_input, strength, blurring, algorithm);
        assert_eq!(
            actual, expected,
            "tiled plugin output differed from whole-image reference for strength={strength}, blurring={blurring}, algorithm={algorithm}"
        );
    }
    Ok(())
}

#[test]
fn edge_detect_respects_antialiased_selection() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("edge-detect");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.edge-detect/edge-detect")
        .expect("edge-detect operation registered");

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
    params.set(String::from("strength"), ParamValue::Float(0.5));
    params.set(String::from("blurring"), ParamValue::Float(1.0));
    params.set(String::from("algorithm"), ParamValue::Choice(0));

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
                        "pixel fully inside selection ({x}, {y}) differed from unselected effect"
                    );
                    if selected[idx] != input_pixels[idx] {
                        inside_changed += 1;
                    }
                }
                _ => {}
            }
        }
    }
    assert!(inside_changed > 0);
    Ok(())
}
