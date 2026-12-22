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
            "Radius" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Radius {value:?}: {err}", case.test)
                });
                params.set(String::from("radius"), ParamValue::Float(parsed));
            }
            "Gamma Boost" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Gamma Boost {value:?}: {err}", case.test)
                });
                params.set(String::from("gamma_boost"), ParamValue::Float(parsed));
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
// model (linear light, premultiplied alpha, Gamma Boost, separable box kernel
// of half-width ceil(r) with edge tap weight r - floor(r) when fractional,
// Mirror border). Max tolerances are the measured per-channel maxima; mean
// tolerances are the measured per-channel means rounded up to two decimal
// places.
//
// Target: max <= 2 and mean <= 0.50 per channel. All 14 cases meet the target.
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 25,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 26,
        max: [1, 1, 1, 0],
        mean: [0.02, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 27,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 28,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 29,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 30,
        max: [1, 0, 0, 1],
        mean: [0.01, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 31,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 32,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 34,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 35,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 37,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 38,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    CaseTolerance {
        test: 40,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 41,
        max: [0, 0, 1, 1],
        mean: [0.00, 0.00, 0.01, 0.01],
    },
];

#[test]
fn square_blur_matches_paint_net_references() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("square-blur");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.square-blur/square-blur")
        .expect("square-blur operation registered");

    let cancel = CancelToken::new();
    let mut tested = 0_usize;

    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("Square Blur"))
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
    assert_eq!(tested, 14);
    Ok(())
}

/// Mirror border matching the host (`BorderMode::Mirror`): the edge pixel repeats,
/// giving period `2 * len`.
fn mirror_coord(at: i32, len: usize) -> usize {
    let len = len as i64;
    let period = 2 * len;
    let folded = i64::from(at).rem_euclid(period);
    if folded < len {
        folded as usize
    } else {
        (period - 1 - folded) as usize
    }
}

fn square_blur_reference(
    size: (u32, u32),
    pixels: &[Pixel],
    radius: f32,
    gamma_boost: f32,
) -> Vec<Pixel> {
    let w = size.0 as usize;
    let h = size.1 as usize;
    let r = f64::from(radius.clamp(0.0, 300.0));
    let gb = f64::from(gamma_boost.clamp(-0.99, 2.0));
    if r <= 0.0 {
        return pixels.to_vec();
    }

    let half = r.ceil() as i32;
    let frac = r - r.floor();
    let edge_weight = if frac > 0.0 { frac } else { 1.0 };
    let mut weights = vec![1.0; (2 * half + 1) as usize];
    weights[0] = edge_weight;
    let last = weights.len() - 1;
    weights[last] = edge_weight;
    let sum: f64 = weights.iter().sum();
    for weight in &mut weights {
        *weight /= sum;
    }

    let mut lut = [0.0_f64; 256];
    let gamma_exp = 1.0 + gb;
    for (i, slot) in lut.iter_mut().enumerate() {
        let c = (i as f64) / 255.0;
        let linear = if c <= 0.04045 {
            c / 12.92
        } else {
            math::powf((c + 0.055) / 1.055, 2.4)
        };
        *slot = if gb != 0.0 {
            math::powf(linear, gamma_exp)
        } else {
            linear
        };
    }

    let mut horiz = vec![[0.0_f64; 4]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0_f64; 4];
            for (k, &weight) in weights.iter().enumerate() {
                let sx = mirror_coord(x as i32 + k as i32 - half, w);
                let px = pixels[y * w + sx];
                let af = f64::from(px.0[3]) / 255.0;
                acc[0] += lut[usize::from(px.0[0])] * af * weight;
                acc[1] += lut[usize::from(px.0[1])] * af * weight;
                acc[2] += lut[usize::from(px.0[2])] * af * weight;
                acc[3] += af * weight;
            }
            horiz[y * w + x] = acc;
        }
    }

    let inv_gamma = if gb != 0.0 { 1.0 / (1.0 + gb) } else { 1.0 };
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0_f64; 4];
            for (k, &weight) in weights.iter().enumerate() {
                let sy = mirror_coord(y as i32 + k as i32 - half, h);
                let p = horiz[sy * w + x];
                for c in 0..4 {
                    acc[c] += p[c] * weight;
                }
            }
            let a = acc[3];
            let rgb = if a > 0.0 {
                let mut out_rgb = [0_u8; 3];
                for c in 0..3 {
                    let mut v = (acc[c] / a).clamp(0.0, 1.0);
                    if gb != 0.0 {
                        v = math::powf(v, inv_gamma);
                    }
                    let l = v.clamp(0.0, 1.0);
                    let srgb = if l <= 0.0031308 {
                        12.92 * l
                    } else {
                        1.055 * math::powf(l, 1.0 / 2.4) - 0.055
                    };
                    out_rgb[c] = (srgb * 255.0).clamp(0.0, 255.0).round() as u8;
                }
                out_rgb
            } else {
                [0, 0, 0]
            };
            let out_a = (a * 255.0).clamp(0.0, 255.0).round() as u8;
            out.push(Pixel([rgb[0], rgb[1], rgb[2], out_a]));
        }
    }
    out
}

#[test]
fn square_blur_tiled_matches_whole_image_reference() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("square-blur");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.square-blur/square-blur")
        .expect("square-blur operation registered");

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
    for (radius, gamma_boost) in [
        (6.0_f32, 0.0_f32),
        (2.5_f32, 0.0_f32),
        (3.5_f32, 1.25_f32),
        (0.0_f32, 0.0_f32),
    ] {
        let mut params = ParamBag::new();
        params.set(String::from("radius"), ParamValue::Float(radius));
        params.set(String::from("gamma_boost"), ParamValue::Float(gamma_boost));

        let actual = apply(
            op.as_ref(),
            context((w, h), None, 0),
            &params,
            &tiled_input,
            None,
            &cancel,
        )?;
        let expected = square_blur_reference((w, h), &tiled_input, radius, gamma_boost);
        assert_eq!(
            actual, expected,
            "tiled plugin output differed from whole-image reference for radius={radius}, gamma_boost={gamma_boost}"
        );
    }
    Ok(())
}

#[test]
fn square_blur_respects_antialiased_selection() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("square-blur");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.square-blur/square-blur")
        .expect("square-blur operation registered");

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
    params.set(String::from("radius"), ParamValue::Float(6.0));
    params.set(String::from("gamma_boost"), ParamValue::Float(0.0));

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
                        "pixel fully inside selection ({x}, {y}) differed from unselected blur"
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
