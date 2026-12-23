use crate::kernel;
use crate::reference;

use std::io;

use kernel::Kind;
use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue, apply};

const PACKAGE: &str = "dents";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Scale", "scale", Kind::Float),
    ("Refraction", "refraction", Kind::Float),
    ("Detail", "detail", Kind::Float),
    ("Turbulence", "turbulence", Kind::Float),
    ("Angle", "angle", Kind::Float),
    ("Quality", "quality", Kind::Int),
];

/// Paint.NET draws a new seed every time the dialog opens (1017 and its repeat
/// 1018 differ), so pixels cannot match. The test compares the change each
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
const RELATIVE: f64 = 0.3;
const FLOOR: f64 = 0.3;

/// One seed's alpha change on the small `edge-alpha.png` varies by about 18%
/// around its mean, so the test compares the average over several seeds.
const SEEDS: u64 = 8;

fn close(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() <= (expected.abs() * RELATIVE).max(FLOOR)
}

/// The plans' halos for the tiled test's two parameter sets on the 600 × 300
/// tiled source; see the spec's halo formula.
const HALO_DEFAULT: u32 = 16;
const HALO_SECOND: u32 = 27;

fn params(pairs: &[(&str, ParamValue)]) -> ParamBag {
    let mut bag = ParamBag::new();
    for (key, value) in pairs {
        bag.set((*key).to_owned(), value.clone());
    }
    bag
}

#[test]
fn dents_matches_paint_net_statistics() -> io::Result<()> {
    let loaded = kernel::load(PACKAGE)?;
    let cancel = CancelToken::new();
    let mut tested = 0;
    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("> Dents"))
    {
        let bag = kernel::map_params(&case, PARAMS);
        let (size, input) = reference::input(&case);
        let (_, expected) = reference::expected(&case);
        let want = change(&input, &expected);
        let mut got = Change {
            rgb_mean: 0.0,
            rgb_std: 0.0,
            alpha_mean: 0.0,
        };
        for seed in 1..=SEEDS {
            let mut bag = bag.clone();
            bag.set("seed".to_owned(), ParamValue::Seed(seed));
            let actual = apply(
                loaded.op.as_ref(),
                kernel::context(size, None),
                &bag,
                &input,
                None,
                &cancel,
            )?;
            let one = change(&input, &actual);
            got.rgb_mean += one.rgb_mean / SEEDS as f64;
            got.rgb_std += one.rgb_std / SEEDS as f64;
            got.alpha_mean += one.alpha_mean / SEEDS as f64;
        }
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
    assert_eq!(tested, 9);
    Ok(())
}

#[test]
fn dents_is_deterministic_for_a_seed() -> io::Result<()> {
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
fn dents_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (params(&[]), HALO_DEFAULT, BorderMode::Clamp),
            (
                params(&[
                    ("scale", ParamValue::Float(10.0)),
                    ("refraction", ParamValue::Float(80.0)),
                    ("detail", ParamValue::Float(50.0)),
                    ("turbulence", ParamValue::Float(50.0)),
                    ("angle", ParamValue::Float(30.0)),
                    ("quality", ParamValue::Int(2)),
                ]),
                HALO_SECOND,
                BorderMode::Clamp,
            ),
        ],
    )
}

#[test]
fn dents_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
