use crate::kernel;
use crate::reference;

use std::io;

use kernel::Kind;
use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue, apply};

const PACKAGE: &str = "frosted-glass";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Maximum Scatter Radius", "max_radius", Kind::Float),
    ("Minimum Scatter Radius", "min_radius", Kind::Float),
    ("Diffusion", "diffusion", Kind::Float),
    ("Smoothness", "smoothness", Kind::Int),
];

/// Paint.NET draws a new seed every time the dialog opens (1027 and its repeat
/// 1028 differ), so pixels cannot match. The test compares the change each
/// output makes to its input instead: the mean absolute RGB change, its
/// standard deviation, and the mean absolute alpha change.
struct Change {
    rgb_mean: f64,
    rgb_std: f64,
    alpha_mean: f64,
}

/// Color counts only where both pixels are visible (alpha of at least 32, as in
/// `reference::fidelity`): the color under a transparent pixel is arbitrary.
fn change(input: &[Pixel], output: &[Pixel]) -> Change {
    let (mut n, mut sum, mut abs, mut sq, mut alpha) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (i, o) in input.iter().zip(output) {
        alpha += (f64::from(o.0[3]) - f64::from(i.0[3])).abs();
        if i.0[3] < 32 || o.0[3] < 32 {
            continue;
        }
        for c in 0..3 {
            let d = f64::from(o.0[c]) - f64::from(i.0[c]);
            sum += d;
            abs += d.abs();
            sq += d * d;
            n += 1.0;
        }
    }
    let mean: f64 = sum / n;
    Change {
        rgb_mean: abs / n,
        rgb_std: (sq / n - mean * mean).max(0.0).sqrt(),
        alpha_mean: alpha / input.len() as f64,
    }
}

/// Relative tolerance on each statistic, and an absolute floor for the
/// smallest ones (alpha changes near 0.2 levels).
const RELATIVE: f64 = 0.25;
const FLOOR: f64 = 0.3;

fn close(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() <= (expected.abs() * RELATIVE).max(FLOOR)
}

fn params(pairs: &[(&str, ParamValue)]) -> ParamBag {
    let mut bag = ParamBag::new();
    for (key, value) in pairs {
        bag.set((*key).to_owned(), value.clone());
    }
    bag
}

#[test]
fn frosted_glass_matches_paint_net_statistics() -> io::Result<()> {
    let loaded = kernel::load(PACKAGE)?;
    let cancel = CancelToken::new();
    let mut tested = 0;
    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("> Frosted Glass"))
    {
        let bag = kernel::map_params(&case, PARAMS);
        let (size, input) = reference::input(&case);
        let (_, expected) = reference::expected(&case);
        let actual = apply(
            loaded.op.as_ref(),
            kernel::context(size, None),
            &bag,
            &input,
            None,
            &cancel,
        )?;
        let want = change(&input, &expected);
        let got = change(&input, &actual);
        println!(
            "MEASURE {} rgb_mean {:.2}/{:.2} rgb_std {:.2}/{:.2} alpha_mean {:.2}/{:.2}",
            case.test,
            got.rgb_mean,
            want.rgb_mean,
            got.rgb_std,
            want.rgb_std,
            got.alpha_mean,
            want.alpha_mean
        );
        for (name, g, w) in [
            ("rgb mean", got.rgb_mean, want.rgb_mean),
            ("rgb std", got.rgb_std, want.rgb_std),
            ("alpha mean", got.alpha_mean, want.alpha_mean),
        ] {
            assert!(
                close(g, w),
                "test {} ({}): {name} change {g:.2} is not within {:.0}% of Paint.NET's {w:.2}",
                case.test,
                case.output,
                RELATIVE * 100.0
            );
        }
        tested += 1;
    }
    assert_eq!(tested, 7);
    Ok(())
}

#[test]
fn frosted_glass_is_deterministic_for_a_seed() -> io::Result<()> {
    let loaded = kernel::load(PACKAGE)?;
    let cancel = CancelToken::new();
    let (size, input) = kernel::tiled_source();
    let run = |seed: u64| {
        let bag = params(&[("seed", ParamValue::Seed(seed))]);
        apply(
            loaded.op.as_ref(),
            kernel::context(size, None),
            &bag,
            &input,
            None,
            &cancel,
        )
    };
    let a = run(1)?;
    assert_eq!(a, run(1)?, "the same seed must give the same pixels");
    assert_ne!(a, run(2)?, "another seed must scatter differently");
    Ok(())
}

#[test]
fn frosted_glass_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (params(&[]), 3, BorderMode::Clamp),
            (
                params(&[
                    ("max_radius", ParamValue::Float(20.0)),
                    ("min_radius", ParamValue::Float(10.0)),
                    ("diffusion", ParamValue::Float(3.0)),
                    ("smoothness", ParamValue::Int(5)),
                ]),
                20,
                BorderMode::Clamp,
            ),
        ],
    )
}

#[test]
fn frosted_glass_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}

/// The color under a transparent pixel must not reach its neighbors: next to
/// opaque red, Paint.NET's output is red at every alpha (reference 1029).
#[test]
fn frosted_glass_does_not_bleed_transparent_color() -> io::Result<()> {
    let loaded = kernel::load(PACKAGE)?;
    let size = (64, 64);
    let input: Vec<Pixel> = (0..size.0 * size.1)
        .map(|i| {
            if i % size.0 < 32 {
                Pixel([220, 40, 30, 255])
            } else {
                Pixel([30, 60, 220, 0])
            }
        })
        .collect();
    let output = apply(
        loaded.op.as_ref(),
        kernel::context(size, None),
        &params(&[("smoothness", ParamValue::Int(4))]),
        &input,
        None,
        &CancelToken::new(),
    )?;
    let mut partial = 0;
    for pixel in &output {
        let [r, g, b, a] = pixel.0;
        if a > 0 {
            assert_eq!([r, g, b], [220, 40, 30], "alpha {a}");
        }
        partial += usize::from(a > 0 && a < 255);
    }
    assert!(partial > 50, "only {partial} pixels mix both sides");
    Ok(())
}
