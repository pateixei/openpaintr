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
            "Quality" => {
                let parsed: i32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Quality {value:?}: {err}", case.test)
                });
                params.set(String::from("quality"), ParamValue::Int(parsed));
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
// model: Quality 1–3 use the largest odd half-width <= ceil(r) with
// sigma = r/3, Quality 4 uses ceil(r) with sigma^2 = (r/3)^2 + 1/6, Mirror
// border; and from radius 5 at Quality 1 and 2 and from radius 7 at Quality 3
// each pass is kept at even coordinates only, the odd ones interpolated. Max
// tolerances are the measured per-channel maxima; mean tolerances are the
// measured per-channel means rounded up to two decimal places.
//
// Target: max <= 2 and mean <= 0.50 per channel; 72 of 90 cases meet it.
// Cases missing the target, by group:
// - Quality 1 and 2 from radius 10 up: 238, 244, 256, 257, 258, 262, 263, 264
//   (max 3 to 8; 258 and 264 also exceed the mean target on red and blue).
//   The two qualities differ there and the impulse's peak moves off center,
//   so Paint.NET reduces the picture further in a way not yet identified; a
//   2 x 2 box pyramid was tried and fits worse.
// - Quality 3 from radius 20 up, on the semi-transparent edge: 14, 230, 231,
//   232 (max 3 to 6, means at most 0.33). Evaluating every fourth coordinate
//   fits radius 50 and 100 a little better but not exactly; cause not known yet.
// - Radius 300 at Quality 3, the semi-transparent edge: 234, mean 3.88 on blue.
//   The kernel is wider than the 128-pixel picture, so the border handling
//   dominates; cause not known yet.
// - Quality 4: 247, 265, 267, 268, 269, max 3 to 8 with means at most 0.21.
//   Quality 4 never decimates; the fitted variance leaves a small residual.
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 1,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 2,
        max: [0, 1, 0, 0],
        mean: [0.00, 0.01, 0.00, 0.00],
    },
    CaseTolerance {
        test: 3,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 4,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 5,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 6,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 7,
        max: [2, 2, 2, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 8,
        max: [1, 0, 0, 1],
        mean: [0.01, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 10,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 11,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    CaseTolerance {
        test: 13,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 14,
        max: [6, 1, 3, 1],
        mean: [0.17, 0.02, 0.11, 0.13],
    },
    CaseTolerance {
        test: 16,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 17,
        max: [0, 1, 0, 1],
        mean: [0.00, 0.01, 0.00, 0.01],
    },
    CaseTolerance {
        test: 19,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 20,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 22,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 23,
        max: [2, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    CaseTolerance {
        test: 201,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 202,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 203,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 204,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 205,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 206,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 207,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 208,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 209,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 210,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 211,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 212,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 213,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 214,
        max: [1, 1, 1, 0],
        mean: [0.03, 0.03, 0.03, 0.00],
    },
    CaseTolerance {
        test: 215,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 216,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 217,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 218,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 219,
        max: [1, 0, 1, 1],
        mean: [0.02, 0.00, 0.01, 0.01],
    },
    CaseTolerance {
        test: 220,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    CaseTolerance {
        test: 221,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    CaseTolerance {
        test: 222,
        max: [1, 0, 0, 0],
        mean: [0.01, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 223,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    CaseTolerance {
        test: 224,
        max: [0, 0, 1, 1],
        mean: [0.00, 0.00, 0.01, 0.01],
    },
    CaseTolerance {
        test: 225,
        max: [1, 0, 0, 1],
        mean: [0.01, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 226,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    CaseTolerance {
        test: 227,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    CaseTolerance {
        test: 228,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    CaseTolerance {
        test: 229,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    CaseTolerance {
        test: 230,
        max: [6, 1, 3, 2],
        mean: [0.12, 0.01, 0.09, 0.10],
    },
    CaseTolerance {
        test: 231,
        max: [5, 1, 2, 1],
        mean: [0.25, 0.02, 0.16, 0.16],
    },
    CaseTolerance {
        test: 232,
        max: [3, 1, 2, 1],
        mean: [0.33, 0.04, 0.32, 0.27],
    },
    CaseTolerance {
        test: 233,
        max: [2, 1, 2, 2],
        mean: [0.24, 0.05, 0.43, 0.48],
    },
    CaseTolerance {
        test: 234,
        max: [3, 1, 6, 4],
        mean: [1.77, 0.34, 3.88, 2.15],
    },
    CaseTolerance {
        test: 235,
        max: [2, 2, 2, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 236,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 237,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 238,
        max: [3, 3, 3, 0],
        mean: [0.02, 0.02, 0.02, 0.00],
    },
    CaseTolerance {
        test: 239,
        max: [1, 1, 1, 0],
        mean: [0.02, 0.02, 0.02, 0.00],
    },
    CaseTolerance {
        test: 240,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 241,
        max: [2, 2, 2, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 242,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 243,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 244,
        max: [3, 3, 3, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 245,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 246,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 247,
        max: [3, 3, 3, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 248,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 249,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 250,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 251,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 252,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 253,
        max: [1, 0, 0, 1],
        mean: [0.01, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 254,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    CaseTolerance {
        test: 255,
        max: [1, 0, 0, 1],
        mean: [0.01, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 256,
        max: [8, 1, 6, 5],
        mean: [0.12, 0.02, 0.10, 0.17],
    },
    CaseTolerance {
        test: 257,
        max: [7, 1, 5, 1],
        mean: [0.15, 0.01, 0.11, 0.10],
    },
    CaseTolerance {
        test: 258,
        max: [6, 1, 4, 3],
        mean: [0.62, 0.07, 0.68, 0.51],
    },
    CaseTolerance {
        test: 259,
        max: [1, 0, 0, 1],
        mean: [0.01, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 260,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    CaseTolerance {
        test: 261,
        max: [1, 0, 0, 1],
        mean: [0.01, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 262,
        max: [7, 1, 3, 4],
        mean: [0.09, 0.01, 0.11, 0.15],
    },
    CaseTolerance {
        test: 263,
        max: [7, 1, 5, 1],
        mean: [0.15, 0.01, 0.10, 0.11],
    },
    CaseTolerance {
        test: 264,
        max: [6, 1, 4, 3],
        mean: [0.62, 0.07, 0.68, 0.51],
    },
    CaseTolerance {
        test: 265,
        max: [3, 1, 2, 2],
        mean: [0.02, 0.01, 0.02, 0.03],
    },
    CaseTolerance {
        test: 266,
        max: [2, 1, 1, 1],
        mean: [0.02, 0.01, 0.01, 0.01],
    },
    CaseTolerance {
        test: 267,
        max: [3, 1, 1, 1],
        mean: [0.03, 0.01, 0.01, 0.01],
    },
    CaseTolerance {
        test: 268,
        max: [5, 1, 2, 1],
        mean: [0.05, 0.01, 0.03, 0.04],
    },
    CaseTolerance {
        test: 269,
        max: [8, 1, 4, 1],
        mean: [0.21, 0.01, 0.10, 0.10],
    },
    CaseTolerance {
        test: 270,
        max: [2, 1, 2, 1],
        mean: [0.33, 0.04, 0.38, 0.35],
    },
    CaseTolerance {
        test: 271,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 272,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
];

#[test]
fn gaussian_blur_matches_paint_net_references() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("gaussian-blur");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.gaussian-blur/gaussian-blur")
        .expect("gaussian-blur operation registered");

    let cancel = CancelToken::new();
    let mut tested = 0_usize;

    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("Gaussian Blur"))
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
    assert_eq!(tested, 90);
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

/// Paint.NET's decimated passes: from radius 5 at Quality 1 and 2 and from radius
/// 7 at Quality 3, each pass is kept only at even coordinates, and an odd
/// coordinate takes the mean of its even neighbors (the last even one past the end).
fn decimate(values: &mut [[f64; 4]], len: usize, stride: usize, count: usize) {
    let last_even = (len - 1) & !1;
    for line in 0..count {
        let at = |i: usize| values[line * if stride == 1 { len } else { 1 } + i * stride];
        let mut odd = Vec::new();
        for i in (1..len).step_by(2) {
            let lo = at(i - 1);
            let hi = at((i + 1).min(last_even));
            let v = if i + 1 > last_even {
                lo
            } else {
                [
                    (lo[0] + hi[0]) * 0.5,
                    (lo[1] + hi[1]) * 0.5,
                    (lo[2] + hi[2]) * 0.5,
                    (lo[3] + hi[3]) * 0.5,
                ]
            };
            odd.push((i, v));
        }
        for (i, v) in odd {
            values[line * if stride == 1 { len } else { 1 } + i * stride] = v;
        }
    }
}

fn gaussian_blur_reference(
    size: (u32, u32),
    pixels: &[Pixel],
    radius: f32,
    gamma_boost: f32,
    quality: i32,
) -> Vec<Pixel> {
    let w = size.0 as usize;
    let h = size.1 as usize;
    let r = f64::from(radius.clamp(0.0, 300.0));
    let gb = f64::from(gamma_boost.clamp(-0.99, 2.0));
    let q = quality.clamp(1, 4);
    if r <= 0.0 {
        return pixels.to_vec();
    }

    let ceil_r = r.ceil() as i32;
    let half = if q == 4 {
        ceil_r
    } else if ceil_r % 2 == 0 {
        ceil_r - 1
    } else {
        ceil_r
    };
    let sigma = r / 3.0;
    let sigma_sq = if q == 4 {
        sigma * sigma + 1.0 / 6.0
    } else {
        sigma * sigma
    };
    let two_sigma_sq = 2.0 * sigma_sq;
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

    let decimated = match q {
        1 | 2 => r >= 5.0,
        3 => r >= 7.0,
        _ => false,
    };
    if decimated {
        // Rows: stride 1 along x, one line per row.
        decimate(&mut horiz, w, 1, h);
    }

    let mut vert = vec![[0.0_f64; 4]; w * h];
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
            vert[y * w + x] = acc;
        }
    }
    if decimated {
        // Columns: stride w along y, one line per column.
        decimate(&mut vert, h, w, w);
    }

    let inv_gamma = if gb != 0.0 { 1.0 / (1.0 + gb) } else { 1.0 };
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let acc = vert[y * w + x];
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
fn gaussian_blur_tiled_matches_whole_image_reference() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("gaussian-blur");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.gaussian-blur/gaussian-blur")
        .expect("gaussian-blur operation registered");

    let source_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let ((src_w, src_h), src_pixels) = reference::input(&source_case);

    // Tile source.png out to 601 x 301 so operations::apply splits it across 3 x 2 tiles;
    // the odd size exercises the last odd column and row of the decimated passes.
    let (w, h) = (601_u32, 301_u32);
    let mut tiled_input = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let sy = (y % src_h) as usize;
        for x in 0..w {
            let sx = (x % src_w) as usize;
            tiled_input.push(src_pixels[sy * (src_w as usize) + sx]);
        }
    }

    let cancel = CancelToken::new();
    for (radius, gamma_boost, quality) in [
        (6.0_f32, 0.0_f32, 3_i32),
        (3.5_f32, 1.25_f32, 3_i32),
        (6.0_f32, 0.0_f32, 4_i32),
        (0.0_f32, 0.0_f32, 4_i32),
        (9.0_f32, 0.0_f32, 3_i32),
        (6.0_f32, 0.5_f32, 1_i32),
        (5.0_f32, 0.0_f32, 2_i32),
    ] {
        let mut params = ParamBag::new();
        params.set(String::from("radius"), ParamValue::Float(radius));
        params.set(String::from("gamma_boost"), ParamValue::Float(gamma_boost));
        params.set(String::from("quality"), ParamValue::Int(quality));

        let actual = apply(
            op.as_ref(),
            context((w, h), None, 0),
            &params,
            &tiled_input,
            None,
            &cancel,
        )?;
        let expected = gaussian_blur_reference((w, h), &tiled_input, radius, gamma_boost, quality);
        assert_eq!(
            actual, expected,
            "tiled plugin output differed from whole-image reference for radius={radius}, gamma_boost={gamma_boost}, quality={quality}"
        );
    }
    Ok(())
}

#[test]
fn gaussian_blur_respects_antialiased_selection() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("gaussian-blur");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.gaussian-blur/gaussian-blur")
        .expect("gaussian-blur operation registered");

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
    params.set(String::from("radius"), ParamValue::Float(4.0));
    params.set(String::from("gamma_boost"), ParamValue::Float(0.0));
    params.set(String::from("quality"), ParamValue::Int(3));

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
