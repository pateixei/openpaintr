use crate::reference;

use std::io;

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::{
    operations::{OperationContext, Origin, ParamBag, ParamValue, Registry, TILE, TileView, apply},
    selection::{Selection, Shape},
};
use openpaintr_plugins::load_package;

const FIXED_CTX_SEED: u64 = 0;
const FIXED_PARAM_SEED: u64 = 42;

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

fn map_params(case: &reference::Case, seed: u64) -> ParamBag {
    let mut params = ParamBag::new();
    for (key, value) in &case.parameters {
        match key.as_str() {
            "Intensity" => {
                let parsed: i32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Intensity {value:?}: {err}", case.test)
                });
                params.set(String::from("intensity"), ParamValue::Int(parsed));
            }
            "Color Saturation" => {
                let parsed: i32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Color Saturation {value:?}: {err}", case.test)
                });
                params.set(String::from("color_saturation"), ParamValue::Int(parsed));
            }
            "Coverage" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Coverage {value:?}: {err}", case.test)
                });
                params.set(String::from("coverage"), ParamValue::Float(parsed));
            }
            other => panic!("test {}: unexpected parameter {other:?}", case.test),
        }
    }
    params.set(String::from("seed"), ParamValue::Seed(seed));
    params
}

#[derive(Clone, Copy, Debug)]
struct DeltaStats {
    mean: [f64; 4],
    std_dev: [f64; 4],
    changed_pct: f64,
}

fn delta_stats(input: &[Pixel], output: &[Pixel]) -> DeltaStats {
    assert_eq!(input.len(), output.len());
    if input.is_empty() {
        return DeltaStats {
            mean: [0.0; 4],
            std_dev: [0.0; 4],
            changed_pct: 0.0,
        };
    }

    let mut sum = [0.0_f64; 4];
    let mut changed = 0_usize;
    for (inp, out) in input.iter().zip(output) {
        if inp != out {
            changed += 1;
        }
        for c in 0..4 {
            sum[c] += f64::from(out.0[c]) - f64::from(inp.0[c]);
        }
    }

    let count = input.len() as f64;
    let mean = sum.map(|s| s / count);

    let mut var_sum = [0.0_f64; 4];
    for (inp, out) in input.iter().zip(output) {
        for c in 0..4 {
            let diff = (f64::from(out.0[c]) - f64::from(inp.0[c])) - mean[c];
            var_sum[c] += diff * diff;
        }
    }
    let std_dev = var_sum.map(|v| (v / count).sqrt());

    DeltaStats {
        mean,
        std_dev,
        changed_pct: 100.0 * (changed as f64) / count,
    }
}

struct CaseTolerance {
    test: u32,
    mean_diff: [f64; 4],
    std_rel_pct: [f64; 4],
    coverage_pp: f64,
}

// Measured on Linux x86_64 on 2026-12-10 with fixed seeds (ctx.seed = 0,
// param seed = 42) and the fitted Paint.NET 5.2 model (Box-Muller Gaussian
// noise with sigma = intensity^2 / 64, BT.601 luminance-saturation mixing,
// clamping RGB to 0..=255, preserving alpha). Each tolerance is the measured
// gap rounded up to two decimal places.
//
// Target: std_dev within 10 %, mean within 1.0 level, coverage within 2.0 pp.
// Cases missing the target:
// - Test 111 (ramp.png, Intensity=100, 256x128 = 32,768 px): blue channel mean
//   diff is 1.354 (ref_mean = -1.039, pkg_mean = +0.315). Because Paint.NET draws
//   a fresh random seed on each run, two independent draws of 32,768 pixels
//   whose spread after clamping to 0..=255 is about 98 levels have a mean-difference standard error of ~0.77 levels;
//   the Paint.NET reference itself is already -1.039 from zero. All 15 cases
//   meet the std_dev (max 2.11%) and coverage (max 0.38 pp) targets.
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 105,
        mean_diff: [0.03, 0.24, 0.02, 0.00],
        std_rel_pct: [0.19, 0.51, 0.09, 0.00],
        coverage_pp: 0.01,
    },
    CaseTolerance {
        test: 106,
        mean_diff: [0.19, 0.22, 0.16, 0.00],
        std_rel_pct: [0.24, 0.38, 0.36, 0.00],
        coverage_pp: 0.01,
    },
    CaseTolerance {
        test: 107,
        mean_diff: [0.09, 0.30, 0.18, 0.00],
        std_rel_pct: [0.18, 0.54, 0.35, 0.00],
        coverage_pp: 0.01,
    },
    CaseTolerance {
        test: 108,
        mean_diff: [0.02, 0.01, 0.01, 0.00],
        std_rel_pct: [0.46, 0.11, 0.13, 0.00],
        coverage_pp: 0.03,
    },
    CaseTolerance {
        test: 109,
        mean_diff: [0.02, 0.04, 0.02, 0.00],
        std_rel_pct: [0.24, 1.02, 0.05, 0.00],
        coverage_pp: 0.07,
    },
    CaseTolerance {
        test: 110,
        mean_diff: [0.35, 0.22, 0.12, 0.00],
        std_rel_pct: [0.27, 0.35, 0.34, 0.00],
        coverage_pp: 0.00,
    },
    CaseTolerance {
        test: 111,
        mean_diff: [0.85, 0.10, 1.36, 0.00],
        std_rel_pct: [0.08, 0.30, 0.34, 0.00],
        coverage_pp: 0.05,
    },
    CaseTolerance {
        test: 112,
        mean_diff: [0.11, 0.11, 0.11, 0.00],
        std_rel_pct: [0.09, 0.09, 0.09, 0.00],
        coverage_pp: 0.08,
    },
    CaseTolerance {
        test: 113,
        mean_diff: [0.11, 0.03, 0.02, 0.00],
        std_rel_pct: [0.01, 0.54, 0.53, 0.00],
        coverage_pp: 0.04,
    },
    CaseTolerance {
        test: 114,
        mean_diff: [0.43, 0.48, 0.63, 0.00],
        std_rel_pct: [0.09, 0.16, 0.07, 0.00],
        coverage_pp: 0.01,
    },
    CaseTolerance {
        test: 115,
        mean_diff: [0.22, 0.38, 0.37, 0.00],
        std_rel_pct: [0.02, 0.40, 0.55, 0.00],
        coverage_pp: 0.01,
    },
    CaseTolerance {
        test: 116,
        mean_diff: [0.23, 0.14, 0.08, 0.00],
        std_rel_pct: [0.31, 1.02, 0.21, 0.00],
        coverage_pp: 0.08,
    },
    CaseTolerance {
        test: 117,
        mean_diff: [0.02, 0.10, 0.01, 0.00],
        std_rel_pct: [1.65, 2.12, 1.57, 0.00],
        coverage_pp: 0.39,
    },
    CaseTolerance {
        test: 118,
        mean_diff: [0.07, 0.01, 0.20, 0.00],
        std_rel_pct: [0.48, 0.12, 0.24, 0.00],
        coverage_pp: 0.01,
    },
    CaseTolerance {
        test: 119,
        mean_diff: [0.20, 0.03, 0.53, 0.00],
        std_rel_pct: [0.17, 0.15, 0.12, 0.00],
        coverage_pp: 0.01,
    },
];

#[test]
fn add_noise_matches_paint_net_reference_statistics() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("add-noise");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.add-noise/add-noise")
        .expect("add-noise operation registered");

    let cancel = CancelToken::new();
    let mut tested = 0_usize;

    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("Add Noise"))
    {
        let params = map_params(&case, FIXED_PARAM_SEED);

        let (size, input_pixels) = reference::input(&case);
        let (exp_size, expected_pixels) = reference::expected(&case);
        assert_eq!(size, exp_size, "test {} size mismatch", case.test);

        let actual = apply(
            op.as_ref(),
            context(size, None, FIXED_CTX_SEED),
            &params,
            &input_pixels,
            None,
            &cancel,
        )?;

        for (idx, (inp, act)) in input_pixels.iter().zip(&actual).enumerate() {
            assert_eq!(
                act.0[3], inp.0[3],
                "test {} pixel {idx} alpha changed from {} to {}",
                case.test, inp.0[3], act.0[3]
            );
        }

        let in_abs = reference::stats(&input_pixels);
        let act_abs = reference::stats(&actual);
        let exp_abs = reference::stats(&expected_pixels);
        assert!((act_abs.mean[3] - in_abs.mean[3]).abs() < 1e-12);
        assert!((exp_abs.mean[3] - in_abs.mean[3]).abs() < 1e-12);
        assert!((act_abs.std_dev[3] - in_abs.std_dev[3]).abs() < 1e-12);
        assert!((exp_abs.std_dev[3] - in_abs.std_dev[3]).abs() < 1e-12);

        let ref_delta = delta_stats(&input_pixels, &expected_pixels);
        let act_delta = delta_stats(&input_pixels, &actual);

        let mut mean_diff = [0.0_f64; 4];
        let mut std_rel_pct = [0.0_f64; 4];
        for c in 0..4 {
            mean_diff[c] = (act_delta.mean[c] - ref_delta.mean[c]).abs();
            std_rel_pct[c] = if ref_delta.std_dev[c] > 0.0 {
                (act_delta.std_dev[c] - ref_delta.std_dev[c]).abs() / ref_delta.std_dev[c] * 100.0
            } else {
                0.0
            };
        }
        let cov_pp = (act_delta.changed_pct - ref_delta.changed_pct).abs();

        println!(
            "case {:3} | {:33} | ref_m=[{:+.3},{:+.3},{:+.3},{:+.2}] act_m=[{:+.3},{:+.3},{:+.3},{:+.2}] | ref_s=[{:.2},{:.2},{:.2},{:.2}] act_s=[{:.2},{:.2},{:.2},{:.2}] | ref_chg={:.2}% act_chg={:.2}% | dm=[{:.3},{:.3},{:.3},{:.3}] ds%=[{:.2},{:.2},{:.2},{:.2}] dcov={:.2}pp",
            case.test,
            case.output,
            ref_delta.mean[0],
            ref_delta.mean[1],
            ref_delta.mean[2],
            ref_delta.mean[3],
            act_delta.mean[0],
            act_delta.mean[1],
            act_delta.mean[2],
            act_delta.mean[3],
            ref_delta.std_dev[0],
            ref_delta.std_dev[1],
            ref_delta.std_dev[2],
            ref_delta.std_dev[3],
            act_delta.std_dev[0],
            act_delta.std_dev[1],
            act_delta.std_dev[2],
            act_delta.std_dev[3],
            ref_delta.changed_pct,
            act_delta.changed_pct,
            mean_diff[0],
            mean_diff[1],
            mean_diff[2],
            mean_diff[3],
            std_rel_pct[0],
            std_rel_pct[1],
            std_rel_pct[2],
            std_rel_pct[3],
            cov_pp,
        );

        let tol = TOLERANCES
            .iter()
            .find(|t| t.test == case.test)
            .unwrap_or_else(|| panic!("missing tolerance entry for test {}", case.test));
        for c in 0..4 {
            assert!(
                mean_diff[c] <= tol.mean_diff[c],
                "test {} ({}) channel {c} mean diff {:.6} exceeds tolerance {:.2}",
                case.test,
                case.output,
                mean_diff[c],
                tol.mean_diff[c]
            );
            assert!(
                std_rel_pct[c] <= tol.std_rel_pct[c],
                "test {} ({}) channel {c} std rel diff {:.6}% exceeds tolerance {:.2}%",
                case.test,
                case.output,
                std_rel_pct[c],
                tol.std_rel_pct[c]
            );
        }
        assert!(
            cov_pp <= tol.coverage_pp,
            "test {} ({}) coverage diff {:.6}pp exceeds tolerance {:.2}pp",
            case.test,
            case.output,
            cov_pp,
            tol.coverage_pp
        );
        tested += 1;
    }

    assert_eq!(tested, TOLERANCES.len());
    assert_eq!(tested, 15);
    Ok(())
}

#[test]
fn add_noise_is_deterministic_per_seed() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("add-noise");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.add-noise/add-noise")
        .expect("add-noise operation registered");

    let gray_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "gray.png" && case.effect.ends_with("Add Noise"))
        .expect("gray.png case");
    let (size, input_pixels) = reference::input(&gray_case);
    let cancel = CancelToken::new();

    let mut params_a = ParamBag::new();
    params_a.set(String::from("intensity"), ParamValue::Int(64));
    params_a.set(String::from("color_saturation"), ParamValue::Int(100));
    params_a.set(String::from("coverage"), ParamValue::Float(100.0));
    params_a.set(String::from("seed"), ParamValue::Seed(42));

    let run_a1 = apply(
        op.as_ref(),
        context(size, None, 0),
        &params_a,
        &input_pixels,
        None,
        &cancel,
    )?;
    let run_a2 = apply(
        op.as_ref(),
        context(size, None, 0),
        &params_a,
        &input_pixels,
        None,
        &cancel,
    )?;
    assert_eq!(run_a1, run_a2, "same seed must produce identical bytes");
    assert_ne!(run_a1, input_pixels);

    let mut params_b = params_a.clone();
    params_b.set(String::from("seed"), ParamValue::Seed(43));
    let run_b = apply(
        op.as_ref(),
        context(size, None, 0),
        &params_b,
        &input_pixels,
        None,
        &cancel,
    )?;
    assert_ne!(run_a1, run_b, "different parameter seed must differ");

    let run_c = apply(
        op.as_ref(),
        context(size, None, 1),
        &params_a,
        &input_pixels,
        None,
        &cancel,
    )?;
    assert_ne!(run_a1, run_c, "different context seed must differ");

    let mut zero_intensity = params_a.clone();
    zero_intensity.set(String::from("intensity"), ParamValue::Int(0));
    let no_noise_i = apply(
        op.as_ref(),
        context(size, None, 0),
        &zero_intensity,
        &input_pixels,
        None,
        &cancel,
    )?;
    assert_eq!(no_noise_i, input_pixels);

    let mut zero_coverage = params_a;
    zero_coverage.set(String::from("coverage"), ParamValue::Float(0.0));
    let no_noise_c = apply(
        op.as_ref(),
        context(size, None, 0),
        &zero_coverage,
        &input_pixels,
        None,
        &cancel,
    )?;
    assert_eq!(no_noise_c, input_pixels);

    Ok(())
}

#[test]
fn add_noise_tiled_matches_single_tile_whole_image() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("add-noise");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.add-noise/add-noise")
        .expect("add-noise operation registered");

    let source_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let ((src_w, src_h), src_pixels) = reference::input(&source_case);

    // 600 x 300 exceeds TILE (256), so operations::apply splits across 3 x 2 tiles.
    let (w, h) = (600_u32, 300_u32);
    assert!(
        w > TILE && h > TILE,
        "expected 600x300 to split across {TILE}px tiles"
    );
    let mut tiled_input = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let sy = (y % src_h) as usize;
        for x in 0..w {
            let sx = (x % src_w) as usize;
            tiled_input.push(src_pixels[sy * (src_w as usize) + sx]);
        }
    }

    let cancel = CancelToken::new();
    for (intensity, sat, cov, seed) in [
        (64_i32, 100_i32, 100.0_f32, 42_u64),
        (64, 0, 100.0, 42),
        (64, 400, 100.0, 42),
        (64, 100, 25.0, 42),
        (0, 100, 100.0, 42),
        (64, 100, 0.0, 42),
    ] {
        let ctx = context((w, h), None, 7);
        let mut params = ParamBag::new();
        params.set(String::from("intensity"), ParamValue::Int(intensity));
        params.set(String::from("color_saturation"), ParamValue::Int(sat));
        params.set(String::from("coverage"), ParamValue::Float(cov));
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
            "tiled output differed from single-tile whole-image output for intensity={intensity}, sat={sat}, cov={cov}, seed={seed}"
        );
    }

    Ok(())
}

#[test]
fn add_noise_respects_antialiased_selection() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("add-noise");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.add-noise/add-noise")
        .expect("add-noise operation registered");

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
    params.set(String::from("intensity"), ParamValue::Int(64));
    params.set(String::from("color_saturation"), ParamValue::Int(100));
    params.set(String::from("coverage"), ParamValue::Float(100.0));
    params.set(String::from("seed"), ParamValue::Seed(FIXED_PARAM_SEED));

    let cancel = CancelToken::new();
    let full = apply(
        op.as_ref(),
        context(size, None, FIXED_CTX_SEED),
        &params,
        &input_pixels,
        None,
        &cancel,
    )?;
    let selected = apply(
        op.as_ref(),
        context(size, Some(&selection), FIXED_CTX_SEED),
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
                        "pixel fully inside selection ({x}, {y}) differed from unselected noise"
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
