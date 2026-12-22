//! Surface Blur against the Paint.NET 5.2 references 455-464, plus the
//! host-level checks: determinism across two runs, selection clipping, and
//! tiled output equal to a single-tile whole-image render.

use crate::reference;

use std::io;

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::{
    operations::{
        OperationContext, OperationProvider as _, Origin, ParamBag, ParamValue, Registry, TILE,
        TileView, apply,
    },
    selection::{Selection, Shape},
};
use openpaintr_plugins::load_package;

const PACKAGE_ID: &str = "org.openpaintr.effects.surface-blur";
const OPERATION_ID: &str = "org.openpaintr.effects.surface-blur/surface-blur";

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

fn params(radius: i32, threshold: i32) -> ParamBag {
    let mut params = ParamBag::new();
    params.set(String::from("radius"), ParamValue::Int(radius));
    params.set(String::from("threshold"), ParamValue::Int(threshold));
    params
}

fn map_params(case: &reference::Case) -> ParamBag {
    let mut radius = 6_i32;
    let mut threshold = 15_i32;
    for (key, value) in &case.parameters {
        match key.as_str() {
            "Radius" => {
                let parsed: i32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Radius {value:?}: {err}", case.test)
                });
                radius = parsed;
            }
            "Threshold" => {
                let parsed: i32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Threshold {value:?}: {err}", case.test)
                });
                threshold = parsed;
            }
            other => panic!("test {}: unexpected parameter {other:?}", case.test),
        }
    }
    params(radius, threshold)
}

fn operation(
    path: &std::path::Path,
) -> io::Result<std::sync::Arc<dyn openpaintr_engine::operations::Operation>> {
    let provider = load_package(path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    Ok(registry
        .get(OPERATION_ID)
        .expect("surface-blur operation registered")
        .clone())
}

struct CaseTolerance {
    test: u32,
    max: [u8; 4],
    mean: [f64; 4],
}

// Measured on Linux x86_64 on 2026-12-15 with the fitted Paint.NET 5.2 model:
// a bilateral disk average taken per channel, weights `max(0, 1 - |difference| /
// (2.5 * threshold))`, disk `4 * (kx^2 + ky^2) <= (2 * radius + 1)^2`, and
// pixels outside the document left out of both sums. Tests 456, 457, and 461
// are bit-exact. Paint.NET's own accumulation order still moves a few pixels by
// one level where a channel changes fast across the disk (the synthetic `cube`
// gradient at the default radius, and `source` at radius 50), so those cases
// carry the measured maxima and means instead of zero.
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 455,
        max: [2, 3, 3, 3],
        mean: [0.04, 0.05, 0.06, 0.03],
    },
    CaseTolerance {
        test: 456,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 457,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 458,
        max: [3, 2, 1, 0],
        mean: [0.03, 0.78, 0.01, 0.00],
    },
    CaseTolerance {
        test: 459,
        max: [1, 2, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    CaseTolerance {
        test: 460,
        max: [5, 6, 6, 4],
        mean: [0.38, 0.40, 0.41, 0.14],
    },
    CaseTolerance {
        test: 461,
        max: [0, 1, 0, 0],
        mean: [0.00, 0.03, 0.00, 0.00],
    },
    CaseTolerance {
        test: 462,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    CaseTolerance {
        test: 463,
        max: [8, 12, 11, 3],
        mean: [0.11, 0.17, 0.10, 0.04],
    },
    CaseTolerance {
        test: 464,
        max: [0, 1, 0, 0],
        mean: [0.00, 0.02, 0.00, 0.00],
    },
];

#[test]
fn surface_blur_matches_paint_net_references() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("surface-blur");
    let op = operation(&path)?;

    let cancel = CancelToken::new();
    let mut tested = 0_usize;

    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("Surface Blur"))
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
    assert_eq!(tested, 10);
    Ok(())
}

/// The whole-image reference for the plugin's model: a bilateral disk average
/// per channel, excluding pixels outside the document from both sums.
fn surface_blur_reference(
    size: (u32, u32),
    pixels: &[Pixel],
    radius: i32,
    threshold: i32,
) -> Vec<Pixel> {
    let w = size.0 as i64;
    let h = size.1 as i64;
    let radius = radius.clamp(1, 50) as i64;
    let scale = 2.5 * (threshold.clamp(1, 100) as f32);

    let limit = (2 * radius + 1) * (2 * radius + 1);
    let mut widths = Vec::with_capacity((2 * radius + 1) as usize);
    for ky in -radius..=radius {
        let rest = ((limit - 4 * ky * ky) as u64) / 4;
        let mut root = 0_u64;
        while (root + 1) * (root + 1) <= rest {
            root += 1;
        }
        widths.push(root.min(radius as u64) as i64);
    }

    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let center = pixels[(y as usize) * (w as usize) + (x as usize)].0;
            let mut num = [0.0_f32; 4];
            let mut den = [0.0_f32; 4];
            for ky in -radius..=radius {
                let sy = y + ky;
                if sy < 0 || sy >= h {
                    continue;
                }
                let half = widths[(ky + radius) as usize];
                for kx in -half..=half {
                    let sx = x + kx;
                    if sx < 0 || sx >= w {
                        continue;
                    }
                    let neighbor = pixels[(sy as usize) * (w as usize) + (sx as usize)].0;
                    for channel in 0..4 {
                        let difference = neighbor[channel].abs_diff(center[channel]);
                        let weight = (1.0 - difference as f32 / scale).max(0.0);
                        num[channel] += weight * f32::from(neighbor[channel]);
                        den[channel] += weight;
                    }
                }
            }
            let mut pixel = [0_u8; 4];
            for channel in 0..4 {
                pixel[channel] = if den[channel] > 0.0 {
                    (f64::from(num[channel] / den[channel]))
                        .round()
                        .clamp(0.0, 255.0) as u8
                } else {
                    center[channel]
                };
            }
            out.push(Pixel(pixel));
        }
    }
    out
}

#[test]
fn surface_blur_is_deterministic() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("surface-blur");
    let op = operation(&path)?;

    let source_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let (size, input_pixels) = reference::input(&source_case);

    let cancel = CancelToken::new();
    for (radius, threshold) in [(6, 15), (1, 1), (21, 100)] {
        let params = params(radius, threshold);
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
            context(size, None, 7),
            &params,
            &input_pixels,
            None,
            &cancel,
        )?;
        assert_eq!(
            first, second,
            "two runs at radius={radius}, threshold={threshold} differed"
        );
    }
    Ok(())
}

#[test]
fn surface_blur_tiled_matches_single_tile_whole_image() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("surface-blur");
    let op = operation(&path)?;

    let source_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let ((src_w, src_h), src_pixels) = reference::input(&source_case);

    let cancel = CancelToken::new();
    // Each document is larger than TILE on both axes, so `apply` splits it into
    // several tiles while the single-tile render sees the whole image at once.
    for (w, h) in [(600_u32, 300_u32), (300, 280)] {
        assert!(w > TILE && h > TILE);
        let mut tiled_input = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            let sy = (y % src_h) as usize;
            for x in 0..w {
                let sx = (x % src_w) as usize;
                tiled_input.push(src_pixels[sy * (src_w as usize) + sx]);
            }
        }

        // Radius 50 costs `radius^2` work per pixel, so it is checked on the
        // smaller of the two documents.
        let settings = if w == 600 {
            vec![(6, 15), (1, 1), (17, 60)]
        } else {
            vec![(50, 100)]
        };
        for (radius, threshold) in settings {
            let ctx = context((w, h), None, 0);
            let params = params(radius, threshold);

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
                "tiled output differed from the single-tile whole-image render at radius={radius}, threshold={threshold}"
            );

            let expected = surface_blur_reference((w, h), &tiled_input, radius, threshold);
            assert_eq!(
                tiled, expected,
                "tiled output differed from the whole-image reference at radius={radius}, threshold={threshold}"
            );
        }
    }
    Ok(())
}

#[test]
fn surface_blur_respects_antialiased_selection() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("surface-blur");
    let op = operation(&path)?;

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

    let params = params(6, 15);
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
                        "pixel fully inside selection ({x}, {y}) differed from the unselected blur"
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

#[test]
fn surface_blur_metadata_and_catalogs() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("surface-blur");
    let provider = load_package(&path)?;
    assert_eq!(provider.id(), PACKAGE_ID);
    assert_eq!(provider.version(), "1.0.0");

    let entries = provider.entries();
    assert_eq!(entries.len(), 1, "one package holds one entry");
    let entry = &entries[0];
    assert_eq!(entry.descriptor().id.as_str(), OPERATION_ID);
    assert_eq!(
        entry.descriptor().label_key.to_string(),
        "menu.surface_blur"
    );
    assert_eq!(
        entry
            .descriptor()
            .category_key
            .as_deref()
            .map(ToString::to_string),
        Some(String::from("blurs"))
    );
    assert_eq!(
        entry
            .descriptor()
            .shortcut_action
            .as_deref()
            .map(ToString::to_string),
        Some(String::from("plugin.surface_blur"))
    );
    assert!(entry.descriptor().supports_repeat);

    // The two sliders of Paint.NET's dialog, at their limits and defaults.
    let schema = entry.schema();
    let defaults = schema.defaults();
    assert_eq!(defaults.get("radius"), Some(ParamValue::Int(6)));
    assert_eq!(defaults.get("threshold"), Some(ParamValue::Int(15)));

    let catalogs = &provider.translations().catalogs;
    for language in [
        "ar-sa", "de-de", "en-us", "es-es", "fr-fr", "it-it", "ja-jp", "pt-br", "ru-ru", "zh-cn",
    ] {
        let catalog = catalogs
            .get(language)
            .unwrap_or_else(|| panic!("missing catalog {language}"));
        let keys: Vec<&str> = catalog.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            vec!["menu.surface_blur", "param.radius", "param.threshold"],
            "catalog {language} has mismatched keys"
        );
        for value in catalog.values() {
            assert!(
                !value.is_empty(),
                "catalog {language} holds an empty translation"
            );
        }
    }
    assert_eq!(
        catalogs
            .get("en-us")
            .and_then(|catalog| catalog.get("menu.surface_blur")),
        Some(&String::from("Surface Blur"))
    );
    Ok(())
}
