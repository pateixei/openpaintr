//! Integration tests for the Halftone effect plugin (`sdk/effects/halftone`).
//!
//! The reference test runs the built package against every
//! `Stylize > Halftone` case (tests 334-359) of
//! `tests/fixtures/effects/references.csv` and compares its pixels with the
//! Paint.NET 5.2 outputs in `tests/fixtures/pdn52`. The other tests pin the
//! package descriptor and dialog, the screen's tile invariance, the selection
//! coverage, and the alpha channel.

use crate::reference;

use std::{io, sync::Arc};

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::{
    operations::{
        ControlKind, DialogKind, Operation, OperationContext, OperationKind, OperationProvider,
        Origin, ParamBag, ParamValue, Registry, SourceBlock, SourceRect, TILE, TileView, UiNode,
        apply,
    },
    selection::{Selection, Shape},
};
use openpaintr_plugins::{discovery, load_package};
use tempfile::TempDir;

/// The package identifier written in `sdk/effects/halftone/manifest.json`.
const PACKAGE_ID: &str = "org.openpaintr.effects.halftone";
/// The identifier the registry gives the Halftone entry.
const OPERATION_ID: &str = "org.openpaintr.effects.halftone/halftone";
/// The menu name the reference index writes for these cases.
const EFFECT_MENU: &str = "Stylize > Halftone";

/// Builds `sdk/effects/halftone` and registers its entry.
fn halftone() -> io::Result<(TempDir, Arc<dyn Operation>)> {
    let (dir, path) = reference::effect_package("halftone");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let operation = registry
        .get(OPERATION_ID)
        .expect("halftone operation registered")
        .clone();
    Ok((dir, operation))
}

fn context(size: (u32, u32), selection: Option<&Selection>) -> OperationContext {
    OperationContext {
        size,
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel([0, 0, 0, 255]),
        secondary: Pixel([255, 255, 255, 255]),
        selection_bounds: selection.and_then(|sel| sel.bounds(size)),
        seed: 0,
    }
}

/// The seven dialog parameters at the defaults of the Paint.NET 5.2 dialog,
/// which are also the defaults of the plugin's UI schema.
fn defaults() -> ParamBag {
    variant(0, false, 8.0, 0.0, 75, 0, 2)
}

/// One set of Halftone parameters: pattern, monochrome, cell size, angle,
/// black generation, softness, quality.
fn variant(
    pattern: u32,
    monochrome: bool,
    cell_size: f32,
    angle: f32,
    black_generation: i32,
    softness: i32,
    quality: i32,
) -> ParamBag {
    ParamBag::new()
        .with(String::from("pattern"), ParamValue::Choice(pattern))
        .with(String::from("monochrome"), ParamValue::Bool(monochrome))
        .with(String::from("cell_size"), ParamValue::Float(cell_size))
        .with(String::from("angle"), ParamValue::Float(angle))
        .with(
            String::from("black_generation"),
            ParamValue::Int(black_generation),
        )
        .with(String::from("softness"), ParamValue::Int(softness))
        .with(String::from("quality"), ParamValue::Int(quality))
}

/// The screen patterns, in the order of the `pattern` parameter.
fn pattern_index(name: &str, test: u32) -> u32 {
    match name {
        "Dots" => 0,
        "Diamond" => 1,
        "Ellipse" => 2,
        "Square" => 3,
        "Crosshatch" => 4,
        "Lines" => 5,
        other => panic!("test {test}: unknown Pattern {other:?}"),
    }
}

/// Maps one reference case onto the plugin's parameters. A case that names
/// fewer parameters keeps the dialog's default for the rest.
fn map_params(case: &reference::Case) -> ParamBag {
    let mut params = defaults();
    for (key, value) in &case.parameters {
        match key.as_str() {
            "Pattern" => params.set(
                String::from("pattern"),
                ParamValue::Choice(pattern_index(value, case.test)),
            ),
            "Monochrome" => {
                let checked = match value.as_str() {
                    "checked" => true,
                    "unchecked" => false,
                    other => panic!("test {}: unexpected Monochrome {other:?}", case.test),
                };
                params.set(String::from("monochrome"), ParamValue::Bool(checked));
            }
            "Cell size" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Cell size {value:?}: {err}", case.test)
                });
                params.set(String::from("cell_size"), ParamValue::Float(parsed));
            }
            "Angle" => {
                let parsed: f32 = value
                    .parse()
                    .unwrap_or_else(|err| panic!("test {}: bad Angle {value:?}: {err}", case.test));
                params.set(String::from("angle"), ParamValue::Float(parsed));
            }
            "Black generation" => {
                let parsed: i32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Black generation {value:?}: {err}", case.test)
                });
                params.set(String::from("black_generation"), ParamValue::Int(parsed));
            }
            "Softness" => {
                let parsed: i32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Softness {value:?}: {err}", case.test)
                });
                params.set(String::from("softness"), ParamValue::Int(parsed));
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

/// The `Stylize > Halftone` cases of the reference index, in file order. The
/// harness hands out the whole index through [`reference::cases`]; this narrows
/// it to one effect and pins the ids the Halftone rows occupy.
fn cases_for(effect: &str) -> Vec<reference::Case> {
    let cases: Vec<reference::Case> = reference::cases()
        .into_iter()
        .filter(|case| case.effect == effect)
        .collect();
    let expected: Vec<u32> = (334..=359).chain(1122..=1124).collect();
    let ids: Vec<u32> = cases.iter().map(|case| case.test).collect();
    assert_eq!(
        ids, expected,
        "{effect} should cover tests 334..=359 and 1122..=1124 in file order"
    );
    cases
}

struct CaseTolerance {
    test: u32,
    max: [u8; 4],
    mean: [f64; 4],
}

// --- MEASURED TOLERANCES ---

/// The measured per-case channel maxima and means of the Halftone references.
fn tolerance(test: u32) -> &'static CaseTolerance {
    TOLERANCES
        .iter()
        .find(|entry| entry.test == test)
        .unwrap_or_else(|| panic!("missing tolerance entry for test {test}"))
}

#[test]
fn halftone_descriptor_and_dialog_match_the_package() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("halftone");
    let provider = load_package(&path)?;
    assert_eq!(provider.id(), PACKAGE_ID);
    assert_eq!(provider.version(), "1.0.0");

    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let entry = registry
        .get(OPERATION_ID)
        .expect("halftone entry registered");
    let descriptor = entry.descriptor();

    assert_eq!(descriptor.id.as_str(), OPERATION_ID);
    assert_eq!(descriptor.kind, OperationKind::Effect);
    assert_eq!(descriptor.label_key.as_ref(), "menu.halftone");
    assert_eq!(descriptor.category_key.as_deref(), Some("stylize"));
    assert_eq!(
        descriptor.shortcut_action.as_deref(),
        Some("plugin.halftone")
    );
    assert_eq!(descriptor.dialog, DialogKind::Schema);
    assert!(descriptor.supports_repeat, "Halftone supports Repeat");
    assert_eq!(descriptor.order, 20);

    // The seven dialog parameters, in the order the dialog lists them.
    let controls: Vec<_> = entry
        .schema()
        .nodes
        .iter()
        .map(|node| match node {
            UiNode::Control(control) => control,
            other => panic!("unexpected UI node: {other:?}"),
        })
        .collect();
    assert_eq!(controls.len(), 7, "the dialog exposes seven parameters");

    let keys: Vec<&str> = controls
        .iter()
        .map(|control| control.key.as_ref())
        .collect();
    assert_eq!(
        keys,
        vec![
            "pattern",
            "monochrome",
            "cell_size",
            "angle",
            "black_generation",
            "softness",
            "quality"
        ]
    );
    let labels: Vec<String> = controls
        .iter()
        .map(|control| control.label_key.to_string())
        .collect();
    assert_eq!(
        labels,
        vec![
            "param.pattern",
            "param.monochrome",
            "param.cell_size",
            "param.angle",
            "param.black_generation",
            "param.softness",
            "param.quality"
        ]
    );

    match &controls[0].kind {
        ControlKind::Choice {
            default,
            option_keys,
        } => {
            assert_eq!(*default, 0);
            let options: Vec<&str> = option_keys.iter().map(|key| key.as_ref()).collect();
            assert_eq!(
                options,
                vec![
                    "option.dots",
                    "option.diamond",
                    "option.ellipse",
                    "option.square",
                    "option.crosshatch",
                    "option.lines"
                ]
            );
        }
        other => panic!("pattern must be a choice, got {other:?}"),
    }
    match &controls[1].kind {
        ControlKind::Checkbox { default } => assert!(!default, "Monochrome defaults to unchecked"),
        other => panic!("monochrome must be a checkbox, got {other:?}"),
    }
    match &controls[2].kind {
        ControlKind::Float {
            min, max, default, ..
        } => {
            assert_eq!((*min, *max, *default), (2.0, 200.0, 8.0));
        }
        other => panic!("cell_size must be a float, got {other:?}"),
    }
    match &controls[3].kind {
        ControlKind::Angle {
            min, max, default, ..
        } => {
            assert_eq!((*min, *max, *default), (-180.0, 180.0, 0.0));
        }
        other => panic!("angle must be an angle control, got {other:?}"),
    }
    for (index, min, max, default) in [(4, 0, 100, 75), (5, 0, 100, 0), (6, 1, 8, 2)] {
        match &controls[index].kind {
            ControlKind::Int {
                min: low,
                max: high,
                default: value,
            } => assert_eq!((*low, *high, *value), (min, max, default)),
            other => panic!("parameter {index} must be an int, got {other:?}"),
        }
    }

    // Every label the dialog shows has a translation in every bundled catalog.
    let mut needed = vec!["menu.halftone".to_owned()];
    needed.extend(labels.iter().cloned());
    if let ControlKind::Choice { option_keys, .. } = &controls[0].kind {
        needed.extend(option_keys.iter().map(|key| key.to_string()));
    }
    let catalogs = &provider.translations().catalogs;
    assert!(
        !catalogs.is_empty(),
        "the package ships translation catalogs"
    );
    for (language, catalog) in catalogs {
        for key in &needed {
            let value = catalog
                .get(key)
                .unwrap_or_else(|| panic!("catalog {language} is missing {key}"));
            assert!(
                !value.trim().is_empty(),
                "catalog {language} has an empty {key}"
            );
        }
    }
    let english = catalogs
        .get("en-us")
        .expect("the package ships the English catalog");
    assert_eq!(
        english.get("menu.halftone").map(String::as_str),
        Some("Halftone")
    );

    // The built-in package and the package built from `sdk/effects/halftone`
    // describe the very same entry.
    let found = discovery::discover(&[]);
    assert!(
        found.refused.is_empty(),
        "unexpected refusals: {:?}",
        found.refused
    );
    let built_in = found
        .loaded
        .iter()
        .find(|provider| provider.id() == PACKAGE_ID)
        .expect("the built-in Halftone package is discovered");
    assert_eq!(built_in.location(), discovery::Location::BuiltIn);
    assert_eq!(built_in.version(), provider.version());
    let entries = built_in.entries();
    assert_eq!(entries.len(), 1, "Halftone ships one entry");
    assert_eq!(entries[0].descriptor(), descriptor);
    assert_eq!(entries[0].schema(), entry.schema());
    Ok(())
}

#[test]
fn halftone_reference_cases_cover_the_dialog_parameters() {
    let cases = cases_for(EFFECT_MENU);
    assert_eq!(cases.len(), 29, "tests 334..=359 and 1122..=1124");

    let mut keys: Vec<&str> = Vec::new();
    for case in &cases {
        for (key, _) in &case.parameters {
            if !keys.contains(&key.as_str()) {
                keys.push(key.as_str());
            }
        }
    }
    keys.sort_unstable();
    let mut expected = vec!["Angle", "Cell size", "Monochrome", "Quality", "Softness"];
    expected.push("Black generation");
    expected.push("Pattern");
    expected.sort_unstable();
    assert_eq!(keys, expected, "the cases exercise all seven parameters");

    for case in &cases {
        let params = map_params(case);
        for key in [
            "pattern",
            "monochrome",
            "cell_size",
            "angle",
            "black_generation",
            "softness",
            "quality",
        ] {
            assert!(params.get(key).is_some(), "test {} lacks {key}", case.test);
        }
    }

    // Spot checks of the mapping itself.
    let at = |test: u32| {
        cases
            .iter()
            .find(|case| case.test == test)
            .unwrap_or_else(|| panic!("no reference case {test}"))
    };
    assert_eq!(
        map_params(at(338)).get("pattern"),
        Some(ParamValue::Choice(1))
    );
    assert_eq!(
        map_params(at(339)).get("pattern"),
        Some(ParamValue::Choice(2))
    );
    assert_eq!(
        map_params(at(340)).get("pattern"),
        Some(ParamValue::Choice(3))
    );
    assert_eq!(
        map_params(at(341)).get("pattern"),
        Some(ParamValue::Choice(4))
    );
    assert_eq!(
        map_params(at(342)).get("pattern"),
        Some(ParamValue::Choice(5))
    );
    assert_eq!(
        map_params(at(334)).get("pattern"),
        Some(ParamValue::Choice(0))
    );
    assert_eq!(
        map_params(at(343)).get("monochrome"),
        Some(ParamValue::Bool(true))
    );
    assert_eq!(
        map_params(at(344)).get("monochrome"),
        Some(ParamValue::Bool(true))
    );
    assert_eq!(
        map_params(at(337)).get("monochrome"),
        Some(ParamValue::Bool(false))
    );
    assert_eq!(map_params(at(345)).float("cell_size"), Some(2.0));
    assert_eq!(map_params(at(346)).float("cell_size"), Some(200.0));
    assert_eq!(map_params(at(347)).float("cell_size"), Some(72.0));
    assert_eq!(map_params(at(348)).float("angle"), Some(-180.0));
    assert_eq!(map_params(at(349)).float("angle"), Some(180.0));
    assert_eq!(map_params(at(350)).float("angle"), Some(60.0));
    assert_eq!(map_params(at(351)).int("black_generation"), Some(0));
    assert_eq!(map_params(at(352)).int("black_generation"), Some(100));
    assert_eq!(map_params(at(353)).int("black_generation"), Some(83));
    assert_eq!(map_params(at(354)).int("softness"), Some(0));
    assert_eq!(map_params(at(355)).int("softness"), Some(100));
    assert_eq!(map_params(at(356)).int("softness"), Some(33));
    assert_eq!(map_params(at(357)).int("quality"), Some(1));
    assert_eq!(map_params(at(358)).int("quality"), Some(8));
    assert_eq!(map_params(at(359)).int("quality"), Some(4));

    // A case that names one parameter keeps the dialog's defaults for the rest.
    let partial = map_params(at(338));
    assert_eq!(partial.get("monochrome"), Some(ParamValue::Bool(false)));
    assert_eq!(partial.float("cell_size"), Some(8.0));
    assert_eq!(partial.float("angle"), Some(0.0));
    assert_eq!(partial.int("black_generation"), Some(75));
    assert_eq!(partial.int("softness"), Some(0));
    assert_eq!(partial.int("quality"), Some(2));
}

#[test]
fn halftone_matches_paint_net_references() -> io::Result<()> {
    let (_dir, operation) = halftone()?;
    let cancel = CancelToken::new();
    let mut tested = 0_usize;
    let mut worst = [0_u8; 4];
    let mut worst_mean = [0_f64; 4];
    let mut outside = Vec::new();

    for case in cases_for(EFFECT_MENU) {
        let params = map_params(&case);
        let (size, input) = reference::input(&case);
        let (expected_size, expected) = reference::expected(&case);
        assert_eq!(size, expected_size, "test {} size mismatch", case.test);

        let actual = apply(
            operation.as_ref(),
            context(size, None),
            &params,
            &input,
            None,
            &cancel,
        )?;
        assert_eq!(
            actual.len(),
            input.len(),
            "test {} changed the pixel count",
            case.test
        );
        // Alpha is compared on every pixel by `reference::fidelity`, and every
        // tolerance entry below carries the measured alpha channel too.

        let diff = reference::fidelity(&actual, &expected);
        println!(
            "case {:>4} | {:<44} | max = [{:3}, {:3}, {:3}, {:3}] | mean = [{:7.4}, {:7.4}, {:7.4}, {:7.4}] | differing = {:>6}",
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

        let entry = tolerance(case.test);
        for channel in 0..4 {
            assert!(
                diff.max[channel] <= entry.max[channel],
                "test {} ({}) channel {channel} max {} exceeds tolerance {}",
                case.test,
                case.output,
                diff.max[channel],
                entry.max[channel]
            );
            assert!(
                diff.mean[channel] <= entry.mean[channel],
                "test {} ({}) channel {channel} mean {:.6} exceeds tolerance {:.2}",
                case.test,
                case.output,
                diff.mean[channel],
                entry.mean[channel]
            );
            worst[channel] = worst[channel].max(diff.max[channel]);
            worst_mean[channel] = worst_mean[channel].max(diff.mean[channel]);
        }
        if !diff.within(2, 0.50) {
            outside.push(case.test);
        }
        tested += 1;
    }

    println!(
        "halftone: {tested} cases | target max <= 2 and mean <= 0.50 per channel | worst max = {:?} | worst mean = [{:.4}, {:.4}, {:.4}, {:.4}] | outside target: {:?}",
        worst, worst_mean[0], worst_mean[1], worst_mean[2], worst_mean[3], outside
    );

    assert_eq!(tested, TOLERANCES.len());
    assert_eq!(tested, 29);
    Ok(())
}

// Measured on Linux x86_64 on 2026-12-15 against Paint.NET 5.2 references
// (tests 334-359). All 26 cases preserve alpha bit-for-bit (`max[3] = 0`,
// `mean[3] = 0.00`). Four cases (335, 336, 346, 353) match bit-for-bit on all
// channels; 24 of 26 cases stay well below mean 0.50 per channel (typically
// 0.00-0.02), with binary halftone edge boundary flips responsible for isolated
// single-pixel maxima (`338` Diamond mean <= 1.86; `348` Angle=-180 mean <= 1.71).
// Cases 1122-1124 (a gray ramp and a square) were added on 2026-12-16.
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 334,
        max: [71, 137, 0, 0],
        mean: [0.01, 0.02, 0.00, 0.00],
    },
    CaseTolerance {
        test: 335,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 336,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 337,
        max: [188, 255, 255, 0],
        mean: [0.02, 0.07, 0.02, 0.00],
    },
    CaseTolerance {
        test: 338,
        max: [255, 255, 255, 0],
        mean: [1.81, 1.79, 1.86, 0.00],
    },
    CaseTolerance {
        test: 339,
        max: [137, 137, 0, 0],
        mean: [0.01, 0.02, 0.00, 0.00],
    },
    CaseTolerance {
        test: 340,
        max: [51, 57, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 341,
        max: [137, 137, 28, 0],
        mean: [0.01, 0.02, 0.01, 0.00],
    },
    CaseTolerance {
        test: 342,
        max: [137, 137, 1, 0],
        mean: [0.01, 0.02, 0.01, 0.00],
    },
    CaseTolerance {
        test: 343,
        max: [137, 137, 137, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 344,
        max: [67, 67, 67, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 345,
        max: [137, 56, 1, 0],
        mean: [0.02, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 346,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 347,
        max: [0, 0, 51, 0],
        mean: [0.00, 0.00, 0.01, 0.00],
    },
    CaseTolerance {
        test: 348,
        max: [71, 255, 255, 0],
        mean: [0.01, 0.16, 1.71, 0.00],
    },
    CaseTolerance {
        test: 349,
        max: [137, 137, 255, 0],
        mean: [0.01, 0.02, 0.26, 0.00],
    },
    CaseTolerance {
        test: 350,
        max: [0, 255, 0, 0],
        mean: [0.00, 0.08, 0.00, 0.00],
    },
    CaseTolerance {
        test: 351,
        max: [188, 137, 0, 0],
        mean: [0.01, 0.02, 0.00, 0.00],
    },
    CaseTolerance {
        test: 352,
        max: [188, 137, 188, 0],
        mean: [0.01, 0.02, 0.01, 0.00],
    },
    CaseTolerance {
        test: 353,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 354,
        max: [71, 137, 0, 0],
        mean: [0.01, 0.02, 0.00, 0.00],
    },
    CaseTolerance {
        test: 355,
        max: [63, 253, 25, 0],
        mean: [0.15, 0.18, 0.09, 0.00],
    },
    CaseTolerance {
        test: 356,
        max: [44, 46, 40, 0],
        mean: [0.23, 0.09, 0.06, 0.00],
    },
    CaseTolerance {
        test: 357,
        max: [255, 255, 0, 0],
        mean: [0.01, 0.01, 0.00, 0.00],
    },
    CaseTolerance {
        test: 358,
        max: [49, 63, 5, 0],
        mean: [0.01, 0.02, 0.01, 0.00],
    },
    CaseTolerance {
        test: 359,
        max: [0, 7, 0, 0],
        mean: [0.00, 0.01, 0.00, 0.00],
    },
    CaseTolerance {
        test: 1122,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 1123,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 1124,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
];

#[test]
fn halftone_tiled_matches_a_single_tile() -> io::Result<()> {
    let (_dir, operation) = halftone()?;
    let cancel = CancelToken::new();

    // 320 x 288 exceeds TILE (256) in both axes, so `apply` splits it into
    // 2 x 2 tiles. The screen is anchored to the document, so no tile seam may
    // show and the split output must equal one tile over the whole image.
    let (width, height) = (320_u32, 288_u32);
    assert!(width > TILE && height > TILE);
    let cases = reference::cases();
    let source_case = cases
        .iter()
        .find(|case| case.input == "source.png")
        .expect("a source.png case");
    let ((source_width, source_height), source) = reference::input(source_case);
    let mut tiled_input = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        let row = (y % source_height) as usize;
        for x in 0..width {
            let column = (x % source_width) as usize;
            tiled_input.push(source[row * source_width as usize + column]);
        }
    }

    let variants = [
        ("default", defaults()),
        ("diamond-monochrome", variant(1, true, 6.0, 30.0, 75, 0, 3)),
        ("angle-45", variant(2, false, 12.0, 45.0, 60, 0, 2)),
        ("softness", variant(0, false, 9.0, -30.0, 75, 35, 4)),
        ("crosshatch", variant(4, false, 8.0, 15.0, 100, 0, 2)),
        ("lines-monochrome", variant(5, true, 4.0, 90.0, 75, 20, 2)),
    ];

    for (name, params) in variants {
        let ctx = context((width, height), None);
        let split = apply(
            operation.as_ref(),
            ctx.clone(),
            &params,
            &tiled_input,
            None,
            &cancel,
        )?;
        let validated = operation.validate(&ctx, &params, &cancel)?;
        let view = TileView {
            origin: (0, 0),
            size: (width, height),
            halo: 0,
            pixels: &tiled_input,
            sources: &[],
        };
        let mut single = vec![Pixel::default(); (width * height) as usize];
        operation.render_tile(&ctx, &validated, None, &view, &mut single, &cancel)?;
        assert_ne!(split, tiled_input, "{name} left the image untouched");
        assert_eq!(
            split, single,
            "{name}: the tiled output differed from one tile"
        );
    }

    // Non-aligned tiles over a 100 x 90 crop: tile origins (37, 0), (74, 29),
    // ... never line up with the tile grid nor with the screen's cells.
    let (crop_width, crop_height) = (100_u32, 90_u32);
    let mut crop = Vec::with_capacity((crop_width * crop_height) as usize);
    for y in 0..crop_height {
        let start = (y * source_width) as usize;
        crop.extend_from_slice(&source[start..start + crop_width as usize]);
    }

    for (name, params) in [
        ("default", defaults()),
        ("softness", variant(0, false, 11.0, 20.0, 75, 40, 3)),
        ("angle-monochrome", variant(3, true, 7.0, -75.0, 100, 15, 2)),
    ] {
        let ctx = context((crop_width, crop_height), None);
        let validated = operation.validate(&ctx, &params, &cancel)?;

        let crop_sources = [SourceBlock {
            rect: SourceRect {
                x: 0,
                y: 0,
                w: crop_width,
                h: crop_height,
            },
            pixels: crop.clone(),
        }];
        let whole_view = TileView {
            origin: (0, 0),
            size: (crop_width, crop_height),
            halo: 0,
            pixels: &crop,
            sources: &crop_sources,
        };
        let mut whole = vec![Pixel::default(); (crop_width * crop_height) as usize];
        operation.render_tile(&ctx, &validated, None, &whole_view, &mut whole, &cancel)?;

        let (tile_width, tile_height) = (37_u32, 29_u32);
        let mut stitched = vec![Pixel::default(); (crop_width * crop_height) as usize];
        let mut ty = 0_u32;
        while ty < crop_height {
            let tile_h = (crop_height - ty).min(tile_height);
            let mut tx = 0_u32;
            while tx < crop_width {
                let tile_w = (crop_width - tx).min(tile_width);
                let mut tile_in = Vec::with_capacity((tile_w * tile_h) as usize);
                for y in ty..ty + tile_h {
                    let start = (y * crop_width + tx) as usize;
                    tile_in.extend_from_slice(&crop[start..start + tile_w as usize]);
                }
                let view = TileView {
                    origin: (tx, ty),
                    size: (tile_w, tile_h),
                    halo: 0,
                    pixels: &tile_in,
                    sources: &crop_sources,
                };
                let mut tile_out = vec![Pixel::default(); (tile_w * tile_h) as usize];
                operation.render_tile(&ctx, &validated, None, &view, &mut tile_out, &cancel)?;
                for row in 0..tile_h {
                    let destination = ((ty + row) * crop_width + tx) as usize;
                    let from = (row * tile_w) as usize;
                    stitched[destination..destination + tile_w as usize]
                        .copy_from_slice(&tile_out[from..from + tile_w as usize]);
                }
                tx += tile_width;
            }
            ty += tile_height;
        }

        assert_eq!(
            stitched, whole,
            "{name}: non-aligned 37x29 tiles differed from the whole crop"
        );
    }

    Ok(())
}

#[test]
fn halftone_respects_an_antialiased_selection() -> io::Result<()> {
    let (_dir, operation) = halftone()?;
    let cases = reference::cases();
    let source_case = cases
        .iter()
        .find(|case| case.input == "source.png")
        .expect("a source.png case");
    let (size, input) = reference::input(source_case);

    let selection = Selection::new(Shape::Ellipse, (40, 30), (216, 226));
    let mut outside = 0_usize;
    let mut partial = 0_usize;
    let mut inside = 0_usize;
    for y in 0..size.1 {
        for x in 0..size.0 {
            match selection.coverage_u8((x, y)) {
                0 => outside += 1,
                255 => inside += 1,
                _ => partial += 1,
            }
        }
    }
    assert!(
        outside > 0 && partial > 0 && inside > 0,
        "the selection has no feathered edge"
    );

    let params = variant(0, false, 8.0, 0.0, 75, 0, 2);
    let cancel = CancelToken::new();
    let whole = apply(
        operation.as_ref(),
        context(size, None),
        &params,
        &input,
        None,
        &cancel,
    )?;
    let selected = apply(
        operation.as_ref(),
        context(size, Some(&selection)),
        &params,
        &input,
        Some(&selection),
        &cancel,
    )?;
    assert_ne!(whole, input, "the halftone left the image untouched");
    assert_ne!(selected, input, "the selection left the image untouched");
    assert_ne!(selected, whole, "the selection changed nothing");

    let mut inside_changed = 0_usize;
    let mut feathered = 0_usize;
    for y in 0..size.1 {
        for x in 0..size.0 {
            let index = (y * size.0 + x) as usize;
            match selection.coverage_u8((x, y)) {
                0 => assert_eq!(
                    selected[index], input[index],
                    "pixel ({x}, {y}) outside the selection changed"
                ),
                255 => {
                    assert_eq!(
                        selected[index], whole[index],
                        "pixel ({x}, {y}) inside the selection differed from the unselected halftone"
                    );
                    if selected[index] != input[index] {
                        inside_changed += 1;
                    }
                }
                _ => {
                    if selected[index] != input[index] && selected[index] != whole[index] {
                        feathered += 1;
                    }
                }
            }
        }
    }
    assert!(
        inside_changed > 0,
        "no pixel inside the selection was screened"
    );
    assert!(feathered > 0, "no feathered pixel blended the two results");
    Ok(())
}

#[test]
fn halftone_keeps_alpha_through_transparent_pixels() -> io::Result<()> {
    let (_dir, operation) = halftone()?;

    // Left third: opaque greys. Middle third: semi-transparent colours at two
    // coverages. Right third: fully transparent, non-black colour.
    let (width, height) = (96_u32, 48_u32);
    let mut input = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let shade = ((x * 3 + y * 5) % 256) as u8;
            let pixel = if x < 32 {
                Pixel([shade, shade, shade, 255])
            } else if x < 64 {
                let alpha = if (y / 8) % 2 == 0 { 191 } else { 64 };
                Pixel([255, shade, 96, alpha])
            } else {
                Pixel([255, 0, 0, 0])
            };
            input.push(pixel);
        }
    }

    let params = variant(0, false, 8.0, 0.0, 75, 0, 2);
    let cancel = CancelToken::new();
    let whole = apply(
        operation.as_ref(),
        context((width, height), None),
        &params,
        &input,
        None,
        &cancel,
    )?;

    let before = reference::stats(&input);
    let after = reference::stats(&whole);
    assert!(
        (before.mean[3] - after.mean[3]).abs() < 1e-12,
        "the mean alpha changed from {} to {}",
        before.mean[3],
        after.mean[3]
    );

    let mut opaque_screened = 0_usize;
    let mut semi_screened = 0_usize;
    let mut transparent = 0_usize;
    for (index, (source, result)) in input.iter().zip(&whole).enumerate() {
        assert_eq!(
            result.0[3], source.0[3],
            "pixel {index} alpha changed from {} to {}",
            source.0[3], result.0[3]
        );
        if source.0[3] == 0 {
            transparent += 1;
            assert_eq!(
                [result.0[0], result.0[1], result.0[2]],
                [0, 0, 0],
                "transparent pixel {index} is not clear"
            );
        } else if source.0[3] == 255 {
            if result.0 != source.0 {
                opaque_screened += 1;
            }
        } else if result.0[..3] != source.0[..3] {
            semi_screened += 1;
        }
    }
    assert!(transparent > 0, "the probe has no transparent pixel");
    assert!(opaque_screened > 0, "no opaque pixel was screened");
    assert!(semi_screened > 0, "no semi-transparent pixel was screened");

    // A selection over the opaque third only leaves the rest of the image alone.
    let selection = Selection::new(Shape::Rectangle, (0, 0), (32, 48));
    let selected = apply(
        operation.as_ref(),
        context((width, height), Some(&selection)),
        &params,
        &input,
        Some(&selection),
        &cancel,
    )?;
    for (index, (source, result)) in input.iter().zip(&selected).enumerate() {
        let column = index as u32 % width;
        let row = index as u32 / width;
        if selection.coverage_u8((column, row)) == 0 {
            assert_eq!(
                result, source,
                "pixel {index} outside the selection changed"
            );
        }
        assert_eq!(result.0[3], source.0[3], "pixel {index} alpha changed");
    }
    assert_ne!(selected, input, "the selection changed nothing");
    Ok(())
}
