//! Fragment Blur: fidelity against the Paint.NET 5.2 references, tiling,
//! selection clipping, and package metadata.

use crate::reference;

use std::io;

use openpaintr_core::{CancelToken, Pixel, math};
use openpaintr_engine::{
    operations::{
        ControlKind, ControlSpec, OperationContext, OperationProvider as _, Origin, ParamBag,
        ParamValue, Registry, UiNode, apply,
    },
    selection::{Selection, Shape},
};
use openpaintr_plugins::load_package;

const PACKAGE_ID: &str = "org.openpaintr.effects.fragment-blur";
const ENTRY_ID: &str = "org.openpaintr.effects.fragment-blur/fragment-blur";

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
            "Fragment Count" => {
                let parsed: i32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Fragment Count {value:?}: {err}", case.test)
                });
                params.set(String::from("fragment_count"), ParamValue::Int(parsed));
            }
            "Distance" => {
                let parsed: i32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Distance {value:?}: {err}", case.test)
                });
                params.set(String::from("distance"), ParamValue::Int(parsed));
            }
            "Rotation" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Rotation {value:?}: {err}", case.test)
                });
                params.set(String::from("rotation"), ParamValue::Float(parsed));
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

// Measured on Linux x86_64 on 2026-12-15, with the fitted Paint.NET 5.2
// model (Fragment Count integer offsets evenly spaced on a ring of radius
// Distance, rotated by Rotation; a fragment whose offset leaves the document is
// dropped rather than clamped; linear-light premultiplied averaging over the
// fragments that stayed; transparent border). Max tolerances are the measured
// per-channel maxima; mean tolerances are the measured per-channel means rounded
// up to two decimal places.
//
// Target: max <= 7 and mean <= 0.19 per channel. All 11 cases meet the target,
// and five of them (432, 433, 438, 439, 440) match Paint.NET 5.2 byte for byte.
// The two cases with the largest Fragment Count (436 at 200 and 437 at 69) keep
// Paint.NET's own accumulated rounding error at its extreme settings.
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 431,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    CaseTolerance {
        test: 432,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 433,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 434,
        max: [1, 0, 0, 0],
        mean: [0.01, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 435,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 436,
        max: [5, 6, 6, 1],
        mean: [0.06, 0.07, 0.05, 0.02],
    },
    CaseTolerance {
        test: 437,
        max: [5, 1, 7, 5],
        mean: [0.09, 0.02, 0.10, 0.19],
    },
    CaseTolerance {
        test: 438,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 439,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 440,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 441,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
];

#[test]
fn fragment_blur_matches_paint_net_references() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("fragment-blur");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get(ENTRY_ID)
        .expect("fragment-blur operation registered");

    let cancel = CancelToken::new();
    let mut tested = 0_usize;

    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("Fragment Blur"))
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
    assert_eq!(tested, 11);
    Ok(())
}

/// Paint.NET's Fragment Blur over the whole document: every fragment whose
/// offset leaves the document is dropped, the color is the alpha-weighted mean
/// of the linear-light channels of the fragments that stayed, and the alpha is
/// the mean of their alphas.
fn fragment_blur_reference(
    size: (u32, u32),
    pixels: &[Pixel],
    count: i32,
    distance: i32,
    rotation: f32,
) -> Vec<Pixel> {
    let (w, h) = (size.0 as usize, size.1 as usize);
    let count = count.clamp(2, 200) as usize;
    let distance = distance.clamp(0, 400);
    let rotation = if rotation.is_finite() {
        rotation.clamp(0.0, 360.0)
    } else {
        0.0
    };

    let mut lut = [0.0_f64; 256];
    for (index, slot) in lut.iter_mut().enumerate() {
        let c = (index as f64) / 255.0;
        *slot = if c <= 0.04045 {
            c / 12.92
        } else {
            math::powf((c + 0.055) / 1.055, 2.4)
        };
    }

    let step = 2.0 * core::f64::consts::PI / count as f64;
    let start = f64::from(rotation) * (core::f64::consts::PI / 180.0);
    let radius = f64::from(distance);
    let mut taps = Vec::with_capacity(count);
    for i in 0..count {
        let angle = start + (i as f64) * step;
        let (sin_angle, cos_angle) = math::sin_cos(angle);
        taps.push((
            (radius * cos_angle).round() as i32,
            (-radius * sin_angle).round() as i32,
        ));
    }

    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (mut sr, mut sg, mut sb, mut sa) = (0.0_f64, 0.0, 0.0, 0.0);
            let mut hits = 0_u32;
            for &(dx, dy) in &taps {
                let sx = x as i64 + i64::from(dx);
                let sy = y as i64 + i64::from(dy);
                if sx < 0 || sx >= w as i64 || sy < 0 || sy >= h as i64 {
                    continue;
                }
                let px = pixels[sy as usize * w + sx as usize];
                let af = f64::from(px.0[3]) / 255.0;
                sr += lut[usize::from(px.0[0])] * af;
                sg += lut[usize::from(px.0[1])] * af;
                sb += lut[usize::from(px.0[2])] * af;
                sa += af;
                hits += 1;
            }
            out.push(if hits == 0 || sa <= 0.0 {
                Pixel([0, 0, 0, 0])
            } else {
                let mut rgb = [0_u8; 3];
                for (channel, acc) in rgb.iter_mut().zip([sr, sg, sb]) {
                    let linear = (acc / sa).clamp(0.0, 1.0);
                    let srgb = if linear <= 0.0031308 {
                        12.92 * linear
                    } else {
                        1.055 * math::powf(linear, 1.0 / 2.4) - 0.055
                    };
                    *channel = (srgb * 255.0).clamp(0.0, 255.0).round() as u8;
                }
                Pixel([
                    rgb[0],
                    rgb[1],
                    rgb[2],
                    ((sa / f64::from(hits)) * 255.0).clamp(0.0, 255.0).round() as u8,
                ])
            });
        }
    }
    out
}

fn default_params() -> ParamBag {
    let mut params = ParamBag::new();
    params.set(String::from("fragment_count"), ParamValue::Int(4));
    params.set(String::from("distance"), ParamValue::Int(8));
    params.set(String::from("rotation"), ParamValue::Float(0.0));
    params
}

/// Loads the package and returns it with its registry, so that the temporary
/// directory holding the package outlives the operations taken from it.
fn load() -> io::Result<(tempfile::TempDir, Registry)> {
    let (dir, path) = reference::effect_package("fragment-blur");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    assert!(
        registry.get(ENTRY_ID).is_some(),
        "fragment-blur operation registered"
    );
    Ok((dir, registry))
}

#[test]
fn fragment_blur_tiled_matches_single_tile_whole_image() -> io::Result<()> {
    let (_dir, registry) = load()?;
    let op = registry
        .get(ENTRY_ID)
        .expect("fragment-blur operation registered");

    let source_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let ((src_w, src_h), src_pixels) = reference::input(&source_case);

    // Tile source.png out to 600 x 300 so `apply` splits it across several
    // tiles whose halos overlap the document edge.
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
    for (count, distance, rotation) in [
        (4_i32, 8_i32, 0.0_f32),
        (4, 8, 137.5),
        (2, 400, 0.0),
        (69, 139, 25.0),
        (200, 3, 300.0),
        (4, 0, 90.0),
    ] {
        let mut params = ParamBag::new();
        params.set(String::from("fragment_count"), ParamValue::Int(count));
        params.set(String::from("distance"), ParamValue::Int(distance));
        params.set(String::from("rotation"), ParamValue::Float(rotation));

        let actual = apply(
            op.as_ref(),
            context((w, h), None, 0),
            &params,
            &tiled_input,
            None,
            &cancel,
        )?;
        let expected = fragment_blur_reference((w, h), &tiled_input, count, distance, rotation);
        assert_eq!(
            actual, expected,
            "tiled plugin output differed from the whole-image reference for count={count}, distance={distance}, rotation={rotation}"
        );
    }
    Ok(())
}

#[test]
fn fragment_blur_is_deterministic() -> io::Result<()> {
    let (_dir, registry) = load()?;
    let op = registry
        .get(ENTRY_ID)
        .expect("fragment-blur operation registered");

    let source_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "edge-alpha.png")
        .expect("edge-alpha.png case");
    let (size, input_pixels) = reference::input(&source_case);

    let cancel = CancelToken::new();
    let params = default_params();
    let first = apply(
        op.as_ref(),
        context(size, None, 0),
        &params,
        &input_pixels,
        None,
        &cancel,
    )?;
    let second = apply(
        op.as_ref(),
        context(size, None, 0),
        &params,
        &input_pixels,
        None,
        &cancel,
    )?;
    assert_eq!(first, second, "two identical calls gave different pixels");
    assert_ne!(
        first, input_pixels,
        "the default settings change the picture"
    );
    Ok(())
}

#[test]
fn fragment_blur_respects_antialiased_selection() -> io::Result<()> {
    let (_dir, registry) = load()?;
    let op = registry
        .get(ENTRY_ID)
        .expect("fragment-blur operation registered");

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

    let params = default_params();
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
                        "pixel fully inside selection ({x}, {y}) differed from the unselected blur"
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
fn fragment_blur_package_describes_itself_and_is_translated() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("fragment-blur");
    let provider = load_package(&path)?;
    assert_eq!(provider.id(), PACKAGE_ID);
    assert_eq!(provider.version(), "1.0.0");

    let expected_keys = [
        "menu.fragment_blur",
        "param.distance",
        "param.fragment_count",
        "param.rotation",
    ];
    for language in [
        "en-us", "fr-fr", "es-es", "de-de", "pt-br", "it-it", "ru-ru", "ar-sa", "zh-cn", "ja-jp",
    ] {
        let catalog = provider
            .translations()
            .catalogs
            .get(language)
            .unwrap_or_else(|| panic!("missing catalog {language}"));
        let keys: Vec<&str> = catalog.keys().map(String::as_str).collect();
        assert_eq!(
            keys, expected_keys,
            "catalog {language} has unexpected keys"
        );
        for (key, value) in catalog {
            assert!(
                !value.trim().is_empty(),
                "catalog {language} has an empty value for {key}"
            );
        }
    }
    let english = provider
        .translations()
        .catalogs
        .get("en-us")
        .expect("the English catalog");
    assert_eq!(
        english.get("menu.fragment_blur"),
        Some(&String::from("Fragment Blur"))
    );
    assert_eq!(
        english.get("param.fragment_count"),
        Some(&String::from("Fragment Count"))
    );

    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let operations: Vec<_> = provider.entries();
    assert_eq!(operations.len(), 1, "the package holds one entry");
    let op = registry.get(ENTRY_ID).expect("fragment-blur entry");
    let descriptor = op.descriptor();
    assert_eq!(descriptor.id.as_str(), ENTRY_ID);
    assert_eq!(descriptor.label_key.as_ref(), "menu.fragment_blur");
    assert_eq!(descriptor.category_key.as_deref(), Some("blurs"));
    assert_eq!(
        descriptor.shortcut_action.as_deref(),
        Some("plugin.fragment-blur")
    );
    assert!(descriptor.supports_repeat);

    // The dialog matches Paint.NET 5.2's controls: two integers and a rotation
    // that runs from 0 to 360 rather than the SDK's -180..=180 angle.
    let controls = collect_controls(op.schema().nodes.as_slice());
    assert_eq!(controls.len(), 3, "the dialog holds three controls");
    match &controls[0].kind {
        ControlKind::Int { min, max, default } => {
            assert_eq!(controls[0].key.as_ref(), "fragment_count");
            assert_eq!(controls[0].label_key.as_ref(), "param.fragment_count");
            assert_eq!((*min, *max, *default), (2, 200, 4));
        }
        other => panic!("unexpected first control {other:?}"),
    }
    match &controls[1].kind {
        ControlKind::Int { min, max, default } => {
            assert_eq!(controls[1].key.as_ref(), "distance");
            assert_eq!(controls[1].label_key.as_ref(), "param.distance");
            assert_eq!((*min, *max, *default), (0, 400, 8));
        }
        other => panic!("unexpected second control {other:?}"),
    }
    match &controls[2].kind {
        ControlKind::Float {
            min, max, default, ..
        } => {
            assert_eq!(controls[2].key.as_ref(), "rotation");
            assert_eq!(controls[2].label_key.as_ref(), "param.rotation");
            assert_eq!((*min, *max, *default), (0.0, 360.0, 0.0));
        }
        other => panic!("unexpected third control {other:?}"),
    }
    Ok(())
}

fn collect_controls(nodes: &[UiNode]) -> Vec<ControlSpec> {
    let mut out = Vec::new();
    for node in nodes {
        match node {
            UiNode::Section { children, .. } => out.extend(collect_controls(children)),
            UiNode::Row(children) => out.extend(collect_controls(children)),
            UiNode::Linked { children, .. } => out.extend(collect_controls(children)),
            UiNode::Control(control) => out.push(control.clone()),
            UiNode::Separator | UiNode::Info { .. } => {}
        }
    }
    out
}
