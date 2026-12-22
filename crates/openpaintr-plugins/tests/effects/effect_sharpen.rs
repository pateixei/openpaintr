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
            "Amount" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Amount {value:?}: {err}", case.test)
                });
                params.set(String::from("amount"), ParamValue::Float(parsed));
            }
            "Threshold" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Threshold {value:?}: {err}", case.test)
                });
                params.set(String::from("threshold"), ParamValue::Float(parsed));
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
// model (Rec.601 sRGB luminance unsharp mask with 5-tap separable Gaussian
// kernel at sigma = 0.6645, Clamp border, soft linear-ramp threshold
// min(|hp|/threshold, 1.0), scalar delta added to RGB, alpha preserved with
// alpha == 0 zeroed). Max tolerances are the measured per-channel maxima; mean
// tolerances are the measured per-channel means rounded up to two decimal
// places.
//
// Target: max <= 2 and mean <= 0.50 per channel. All 18 cases meet the target.
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 43,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 44,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 45,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 46,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 47,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 48,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 49,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 50,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 51,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 53,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 54,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 55,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 57,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 58,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 59,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 61,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 62,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 63,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
];

#[test]
fn sharpen_matches_paint_net_references() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("sharpen");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.sharpen/sharpen")
        .expect("sharpen operation registered");

    let cancel = CancelToken::new();
    let mut tested = 0_usize;

    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("Sharpen"))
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
    assert_eq!(tested, 18);
    Ok(())
}

fn clamp_coord(at: i32, len: usize) -> usize {
    at.clamp(0, len as i32 - 1) as usize
}

fn pixel_luma(px: Pixel) -> f64 {
    let [r, g, b, a] = px.0;
    if a == 0 {
        0.0
    } else {
        (0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b)) / 255.0
    }
}

fn sharpen_reference(
    size: (u32, u32),
    pixels: &[Pixel],
    amount: f32,
    threshold: f32,
) -> Vec<Pixel> {
    let w = size.0 as usize;
    let h = size.1 as usize;
    let amt = f64::from(amount.clamp(0.0, 10.0));
    let thr = f64::from(threshold.clamp(0.0, 1.0));
    if amt <= 0.0 {
        return pixels.to_vec();
    }

    let sigma = 0.6645_f64;
    let two_sigma_sq = 2.0 * sigma * sigma;
    let mut weights = [0.0_f64; 5];
    let mut sum = 0.0;
    for (idx, offset) in (-2_i32..=2).enumerate() {
        let d = f64::from(offset);
        let weight = math::exp(-(d * d) / two_sigma_sq);
        weights[idx] = weight;
        sum += weight;
    }
    for weight in &mut weights {
        *weight /= sum;
    }

    let lum: Vec<f64> = pixels.iter().copied().map(pixel_luma).collect();
    let mut horiz = vec![0.0_f64; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0;
            for (k, &weight) in weights.iter().enumerate() {
                let sx = clamp_coord(x as i32 + k as i32 - 2, w);
                acc += lum[y * w + sx] * weight;
            }
            horiz[y * w + x] = acc;
        }
    }

    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let [r, g, b, a] = pixels[idx].0;
            if a == 0 {
                out.push(Pixel([0, 0, 0, 0]));
                continue;
            }
            let mut blurred = 0.0;
            for (k, &weight) in weights.iter().enumerate() {
                let sy = clamp_coord(y as i32 + k as i32 - 2, h);
                blurred += horiz[sy * w + x] * weight;
            }
            let hp = lum[idx] - blurred;
            let gain = if thr > 0.0 {
                (hp.abs() / thr).min(1.0)
            } else {
                1.0
            };
            let delta = amt * hp * gain * 255.0;
            out.push(Pixel([
                (f64::from(r) + delta).clamp(0.0, 255.0).round() as u8,
                (f64::from(g) + delta).clamp(0.0, 255.0).round() as u8,
                (f64::from(b) + delta).clamp(0.0, 255.0).round() as u8,
                a,
            ]));
        }
    }
    out
}

#[test]
fn sharpen_tiled_matches_whole_image_reference() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("sharpen");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.sharpen/sharpen")
        .expect("sharpen operation registered");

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
    for (amount, threshold) in [
        (2.0_f32, 0.0_f32),
        (1.0_f32, 0.0_f32),
        (2.0_f32, 0.5_f32),
        (0.0_f32, 0.0_f32),
    ] {
        let mut params = ParamBag::new();
        params.set(String::from("amount"), ParamValue::Float(amount));
        params.set(String::from("threshold"), ParamValue::Float(threshold));

        let actual = apply(
            op.as_ref(),
            context((w, h), None, 0),
            &params,
            &tiled_input,
            None,
            &cancel,
        )?;
        let expected = sharpen_reference((w, h), &tiled_input, amount, threshold);
        assert_eq!(
            actual, expected,
            "tiled plugin output differed from whole-image reference for amount={amount}, threshold={threshold}"
        );
    }
    Ok(())
}

#[test]
fn sharpen_respects_antialiased_selection() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("sharpen");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.sharpen/sharpen")
        .expect("sharpen operation registered");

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
    params.set(String::from("amount"), ParamValue::Float(2.0));
    params.set(String::from("threshold"), ParamValue::Float(0.0));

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
                        "pixel fully inside selection ({x}, {y}) differed from unselected sharpen"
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
