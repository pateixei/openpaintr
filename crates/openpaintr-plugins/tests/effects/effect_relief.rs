use crate::reference;

use std::io;

use openpaintr_core::{CancelToken, Pixel, math};
use openpaintr_engine::{
    operations::{
        ControlKind, OperationContext, Origin, ParamBag, ParamValue, Registry, UiNode, apply,
    },
    selection::{Selection, Shape},
};
use openpaintr_plugins::load_package;

const OPERATION: &str = "org.openpaintr.effects.relief/relief";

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

fn params(angle: f32) -> ParamBag {
    let mut params = ParamBag::new();
    params.set(String::from("angle"), ParamValue::Float(angle));
    params
}

fn map_params(case: &reference::Case) -> ParamBag {
    let mut params = ParamBag::new();
    for (key, value) in &case.parameters {
        match key.as_str() {
            "Angle" => {
                let parsed: f32 = value
                    .parse()
                    .unwrap_or_else(|err| panic!("test {}: bad Angle {value:?}: {err}", case.test));
                params.set(String::from("angle"), ParamValue::Float(parsed));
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

// Measured on Linux x86_64 on 2026-12-15 against Paint.NET 5.2's
// `Stylize > Relief`: a 3×3 kernel whose taps are cos(r + k * pi/4) with the
// centre fixed at 1.0, r the angle in radians, applied to all four straight
// RGBA8 channels (alpha convolved like the colors) with a Clamp border and the
// result rounded and clamped to [0, 255]. Every channel of every reference
// matches exactly, so each tolerance is zero.
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 396,
        max: [0, 0, 0, 0],
        mean: [0.0, 0.0, 0.0, 0.0],
    },
    CaseTolerance {
        test: 397,
        max: [0, 0, 0, 0],
        mean: [0.0, 0.0, 0.0, 0.0],
    },
    CaseTolerance {
        test: 398,
        max: [0, 0, 0, 0],
        mean: [0.0, 0.0, 0.0, 0.0],
    },
    CaseTolerance {
        test: 399,
        max: [0, 0, 0, 0],
        mean: [0.0, 0.0, 0.0, 0.0],
    },
    CaseTolerance {
        test: 400,
        max: [0, 0, 0, 0],
        mean: [0.0, 0.0, 0.0, 0.0],
    },
    CaseTolerance {
        test: 401,
        max: [0, 0, 0, 0],
        mean: [0.0, 0.0, 0.0, 0.0],
    },
    CaseTolerance {
        test: 402,
        max: [0, 0, 0, 0],
        mean: [0.0, 0.0, 0.0, 0.0],
    },
];

/// `value` rounded half away from zero, as `openpdnr_plugin_sdk::math::round`.
fn round_half_away(value: f64) -> f64 {
    if value >= 0.0 {
        let floor = value.floor();
        if value - floor >= 0.5 {
            floor + 1.0
        } else {
            floor
        }
    } else {
        let ceil = value.ceil();
        if ceil - value >= 0.5 {
            ceil - 1.0
        } else {
            ceil
        }
    }
}

/// The 3×3 Relief kernel for `degrees`, in row order `ky = -1, 0, +1`.
fn relief_kernel(degrees: f32) -> [[f64; 3]; 3] {
    let r = f64::from(degrees.clamp(-180.0, 180.0)).to_radians();
    let step = std::f64::consts::FRAC_PI_4;
    let cos = |angle: f64| math::sin_cos(angle).1;
    [
        [cos(r + step), cos(r + 2.0 * step), cos(r + 3.0 * step)],
        [cos(r), 1.0, cos(r + 4.0 * step)],
        [cos(r - step), cos(r - 2.0 * step), cos(r - 3.0 * step)],
    ]
}

fn clamp_coord(at: i32, len: usize) -> usize {
    at.clamp(0, len as i32 - 1) as usize
}

/// The whole-image Relief reference: the same convolution the plugin runs.
fn relief_reference(size: (u32, u32), pixels: &[Pixel], angle: f32) -> Vec<Pixel> {
    let (w, h) = (size.0 as usize, size.1 as usize);
    let kernel = relief_kernel(angle);
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let mut acc = [0.0_f64; 4];
            for ky in -1_i32..=1 {
                for kx in -1_i32..=1 {
                    let px = pixels[clamp_coord(y + ky, h) * w + clamp_coord(x + kx, w)];
                    let weight = kernel[(ky + 1) as usize][(kx + 1) as usize];
                    for (channel, sample) in acc.iter_mut().zip(px.0) {
                        *channel += weight * f64::from(sample);
                    }
                }
            }
            out.push(Pixel(
                acc.map(|value| round_half_away(value).clamp(0.0, 255.0) as u8),
            ));
        }
    }
    out
}

fn relief_cases() -> Vec<reference::Case> {
    reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("Relief"))
        .collect()
}

#[test]
fn relief_matches_paint_net_references() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("relief");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get(OPERATION)
        .expect("relief operation registered");

    let cancel = CancelToken::new();
    let mut tested = 0_usize;

    for case in relief_cases() {
        let case_params = map_params(&case);

        let (size, input_pixels) = reference::input(&case);
        let (exp_size, expected_pixels) = reference::expected(&case);
        assert_eq!(size, exp_size, "test {} size mismatch", case.test);

        let actual = apply(
            op.as_ref(),
            context(size, None, 0),
            &case_params,
            &input_pixels,
            None,
            &cancel,
        )?;
        let diff = reference::difference(&actual, &expected_pixels);
        println!(
            "case {:3} | {:52} | max=[{:3}, {:3}, {:3}, {:3}] | mean=[{:.4}, {:.4}, {:.4}, {:.4}]",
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
        assert_eq!(
            diff.differing, 0,
            "test {} ({}) differs from Paint.NET on {} pixels",
            case.test, case.output, diff.differing
        );
        tested += 1;
    }

    assert_eq!(tested, TOLERANCES.len());
    assert_eq!(tested, 7);
    Ok(())
}

#[test]
fn relief_tiled_matches_single_tile_whole_image() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("relief");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get(OPERATION)
        .expect("relief operation registered");

    let source_case = relief_cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let ((src_w, src_h), src_pixels) = reference::input(&source_case);

    // Tile source.png out to 600 × 300 so `apply` splits it into several tiles.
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
    for angle in [-180.0_f32, -90.0, 0.0, 45.0, 90.0, 180.0] {
        let actual = apply(
            op.as_ref(),
            context((w, h), None, 0),
            &params(angle),
            &tiled_input,
            None,
            &cancel,
        )?;
        let expected = relief_reference((w, h), &tiled_input, angle);
        assert_eq!(
            actual, expected,
            "tiled plugin output differed from whole-image reference for angle={angle}"
        );
    }
    Ok(())
}

#[test]
fn relief_is_deterministic() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("relief");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get(OPERATION)
        .expect("relief operation registered");

    let case = relief_cases()
        .into_iter()
        .find(|case| case.input == "edge-alpha.png")
        .expect("edge-alpha.png case");
    let (size, input_pixels) = reference::input(&case);

    let cancel = CancelToken::new();
    let first = apply(
        op.as_ref(),
        context(size, None, 0),
        &params(45.0),
        &input_pixels,
        None,
        &cancel,
    )?;
    for angle in [45.0_f32, -180.0, 180.0] {
        let again = apply(
            op.as_ref(),
            context(size, None, 0),
            &params(angle),
            &input_pixels,
            None,
            &cancel,
        )?;
        if angle == 45.0 {
            assert_eq!(first, again, "relief is not deterministic at 45°");
        } else {
            assert_eq!(again, relief_reference(size, &input_pixels, angle));
        }
    }
    assert_ne!(first, input_pixels, "relief left the image untouched");
    Ok(())
}

#[test]
fn relief_respects_antialiased_selection() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("relief");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get(OPERATION)
        .expect("relief operation registered");

    let case = relief_cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let (size, input_pixels) = reference::input(&case);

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

    let cancel = CancelToken::new();
    let full = apply(
        op.as_ref(),
        context(size, None, 0),
        &params(45.0),
        &input_pixels,
        None,
        &cancel,
    )?;
    let selected = apply(
        op.as_ref(),
        context(size, Some(&selection), 0),
        &params(45.0),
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

#[test]
fn relief_metadata_and_catalogs_match_the_package() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("relief");
    let provider = load_package(&path)?;
    assert_eq!(provider.id(), "org.openpaintr.effects.relief");
    assert_eq!(provider.version(), "1.0.0");

    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get(OPERATION)
        .expect("relief operation registered");

    let descriptor = op.descriptor();
    assert_eq!(&*descriptor.label_key, "menu.relief");
    assert_eq!(descriptor.category_key.as_deref(), Some("stylize"));
    assert_eq!(descriptor.shortcut_action.as_deref(), Some("plugin.relief"));
    assert!(descriptor.supports_repeat);

    // One `angle` control from -180° to 180°, defaulting to 45°.
    let controls: Vec<_> = op
        .schema()
        .nodes
        .iter()
        .filter_map(|node| match node {
            UiNode::Control(spec) => Some(spec),
            _ => None,
        })
        .collect();
    assert_eq!(controls.len(), 1, "relief has exactly one control");
    let spec = controls[0];
    assert_eq!(&*spec.key, "angle");
    assert_eq!(&*spec.label_key, "param.angle");
    match &spec.kind {
        ControlKind::Angle {
            min, max, default, ..
        } => {
            assert_eq!(*min, -180.0);
            assert_eq!(*max, 180.0);
            assert_eq!(*default, 45.0);
        }
        other => panic!("unexpected control kind {other:?}"),
    }

    // Every bundled catalog carries the two keys, in each of its languages.
    let catalogs = provider.translations().catalogs.clone();
    assert_eq!(
        catalogs.keys().cloned().collect::<Vec<_>>(),
        vec![
            "ar-sa", "de-de", "en-us", "es-es", "fr-fr", "it-it", "ja-jp", "pt-br", "ru-ru",
            "zh-cn"
        ]
    );
    for (lang, catalog) in &catalogs {
        assert_eq!(
            catalog.keys().cloned().collect::<Vec<_>>(),
            vec!["menu.relief", "param.angle"],
            "catalog {lang} has unexpected keys"
        );
        assert!(
            !catalog["menu.relief"].is_empty(),
            "catalog {lang} has an empty label"
        );
        assert!(
            !catalog["param.angle"].is_empty(),
            "catalog {lang} has an empty label"
        );
    }
    assert_eq!(catalogs["en-us"]["menu.relief"], "Relief");
    assert_eq!(catalogs["en-us"]["param.angle"], "Angle");
    Ok(())
}
