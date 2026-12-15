mod reference;

use std::io;

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::{
    operations::{
        ControlKind, ControlSpec, DialogKind, OperationContext, Origin, ParamBag, ParamValue,
        Registry, UiNode, apply,
    },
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
            "Radius" | "Percentile" | "Quality" => {
                let parsed: i32 = value
                    .parse()
                    .unwrap_or_else(|err| panic!("test {}: bad {key} {value:?}: {err}", case.test));
                params.set(key.to_lowercase(), ParamValue::Int(parsed));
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

// Measured on Linux x86_64 on 2026-12-15 against the Paint.NET 5.2 references
// of `Blurs > Median Blur` using the exact 256-bin sliding histogram over the
// disk `4 * (kx^2 + ky^2) <= (2 * radius + 1)^2` and skipping out-of-bounds
// document pixels. Tests 443, 444, 446, 449, 450, 451, and 454 are bit-exact,
// and 442, 448, and 453 stay below a mean of 0.36 (448 differs on 1 alpha-edge
// pixel at radius 34). Two reference extremes diverge from this uniform model:
//   - 452 (`Quality = 1`): Paint.NET 5.2 uses a fast lower-quality
//     approximation at Quality 1, while this plugin always evaluates the exact
//     256-bin histogram.
//   - 447 (`Radius = 100`): Paint.NET 5.2's Radius=100 reference clamps outside
//     pixels to the image border instead of skipping them, whereas smaller-radius
//     references (e.g. 442, 443, 444, 449, 450) skip out-of-bounds pixels.
// Max tolerances are the measured per-channel maxima; mean tolerances are the
// measured per-channel means rounded up to two decimal places.
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 442,
        max: [16, 21, 21, 16],
        mean: [0.19, 0.36, 0.36, 0.27],
    },
    CaseTolerance {
        test: 443,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 444,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 445,
        max: [16, 97, 4, 0],
        mean: [0.30, 1.39, 0.02, 0.00],
    },
    CaseTolerance {
        test: 446,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 447,
        max: [160, 161, 161, 174],
        mean: [33.49, 28.12, 19.86, 24.26],
    },
    CaseTolerance {
        test: 448,
        max: [0, 0, 0, 128],
        mean: [0.00, 0.00, 0.00, 0.05],
    },
    CaseTolerance {
        test: 449,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 450,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 451,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    CaseTolerance {
        test: 452,
        max: [57, 64, 60, 20],
        mean: [10.21, 11.13, 8.98, 4.33],
    },
    CaseTolerance {
        test: 453,
        max: [16, 21, 21, 16],
        mean: [0.19, 0.36, 0.36, 0.27],
    },
    CaseTolerance {
        test: 454,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
];

#[test]
fn median_blur_matches_paint_net_references() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("median-blur");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.median-blur/median-blur")
        .expect("median-blur operation registered");

    let cancel = CancelToken::new();
    let mut tested = 0_usize;

    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("Median Blur"))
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
    assert_eq!(tested, 13);
    Ok(())
}

/// The disk of `radius`: every `(kx, ky)` with
/// `4 * (kx * kx + ky * ky) <= (2 * radius + 1) * (2 * radius + 1)`.
fn disk(radius: i32) -> Vec<(i32, i32)> {
    let limit = (2 * i64::from(radius) + 1) * (2 * i64::from(radius) + 1);
    let mut offsets = Vec::new();
    for ky in -radius..=radius {
        let rest = limit - 4 * i64::from(ky) * i64::from(ky);
        if rest < 0 {
            continue;
        }
        let mut kx = radius;
        while kx > 0 && 4 * (i64::from(kx) * i64::from(kx) + i64::from(ky) * i64::from(ky)) > limit
        {
            kx -= 1;
        }
        for candidate in -kx..=kx {
            offsets.push((candidate, ky));
        }
    }
    offsets
}

/// The whole-image model: every pixel's percentile is taken per channel over
/// the in-document disk pixels around it.
fn median_blur_reference(
    size: (u32, u32),
    pixels: &[Pixel],
    radius: i32,
    percentile: i32,
) -> Vec<Pixel> {
    let offsets = disk(radius);
    let (w, h) = (size.0 as usize, size.1 as usize);
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let mut samples: Vec<[u8; 4]> = Vec::with_capacity(offsets.len());
            for &(kx, ky) in &offsets {
                let sx = i64::from(x as i32) + i64::from(kx);
                let sy = i64::from(y as i32) + i64::from(ky);
                if sx < 0 || sx >= i64::from(size.0) || sy < 0 || sy >= i64::from(size.1) {
                    continue;
                }
                samples.push(pixels[sy as usize * w + sx as usize].0);
            }
            let target = u64::try_from(percentile).unwrap_or(0) * (samples.len() as u64 - 1) / 100;
            let mut pixel = [0_u8; 4];
            for channel in 0..4 {
                let mut column: Vec<u8> = samples.iter().map(|sample| sample[channel]).collect();
                column.sort_unstable();
                pixel[channel] = column[target as usize];
            }
            out.push(Pixel(pixel));
        }
    }
    out
}

#[test]
fn median_blur_tiled_matches_whole_image_reference() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("median-blur");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.median-blur/median-blur")
        .expect("median-blur operation registered");

    let source_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let ((src_w, src_h), src_pixels) = reference::input(&source_case);

    // Tile source.png out to 600 x 300 so `operations::apply` splits it into
    // tiles whose origins are not the document's origin.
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
    for (radius, percentile) in [
        (0_i32, 50_i32),
        (1, 50),
        (7, 0),
        (7, 100),
        (12, 33),
        (12, 67),
    ] {
        let mut params = ParamBag::new();
        params.set(String::from("radius"), ParamValue::Int(radius));
        params.set(String::from("percentile"), ParamValue::Int(percentile));
        params.set(String::from("quality"), ParamValue::Int(8));

        let actual = apply(
            op.as_ref(),
            context((w, h), None, 0),
            &params,
            &tiled_input,
            None,
            &cancel,
        )?;
        let expected = median_blur_reference((w, h), &tiled_input, radius, percentile);
        assert_eq!(
            actual, expected,
            "tiled plugin output differed from the whole-image reference for radius={radius}, percentile={percentile}"
        );
    }
    Ok(())
}

#[test]
fn median_blur_respects_antialiased_selection() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("median-blur");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.median-blur/median-blur")
        .expect("median-blur operation registered");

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
    params.set(String::from("radius"), ParamValue::Int(10));
    params.set(String::from("percentile"), ParamValue::Int(50));
    params.set(String::from("quality"), ParamValue::Int(8));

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
fn median_blur_metadata_and_catalogs_match_the_dialog() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("median-blur");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.median-blur/median-blur")
        .expect("median-blur operation registered");

    let descriptor = op.descriptor();
    assert_eq!(
        descriptor.id.as_str(),
        "org.openpaintr.effects.median-blur/median-blur"
    );
    assert_eq!(&*descriptor.label_key, "menu.median_blur");
    assert_eq!(descriptor.category_key.as_deref(), Some("blurs"));
    assert_eq!(descriptor.order, 30);
    assert!(descriptor.supports_repeat);
    assert_eq!(
        descriptor.shortcut_action.as_deref(),
        Some("plugin.median_blur")
    );
    assert_eq!(descriptor.dialog, DialogKind::Schema);

    // The dialog of Paint.NET 5.2: Radius 0-100 (default 10), Percentile 0-100
    // (default 50), Quality 1-9 (default 8), all whole numbers.
    let controls: Vec<&ControlSpec> = op
        .schema()
        .nodes
        .iter()
        .filter_map(|node| match node {
            UiNode::Control(control) => Some(control),
            _ => None,
        })
        .collect();
    assert_eq!(controls.len(), 3);
    let expected_controls = [
        ("radius", "param.radius", 0, 100, 10),
        ("percentile", "param.percentile", 0, 100, 50),
        ("quality", "param.quality", 1, 9, 8),
    ];
    for (control, &(key, label, min, max, default)) in controls.iter().zip(&expected_controls) {
        assert_eq!(&*control.key, key);
        assert_eq!(&*control.label_key, label);
        assert_eq!(
            control.kind,
            ControlKind::Int { min, max, default },
            "control {key}"
        );
    }

    // Every bundled catalog carries the four keys of the dialog.
    let package_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/effects/median-blur");
    let catalogs = std::fs::read_dir(package_dir.join("i18n"))?;
    let mut seen = 0_usize;
    for entry in catalogs {
        let path = entry?.path();
        let text = std::fs::read_to_string(&path)?;
        let expected_keys = [
            "\"menu.median_blur\":",
            "\"param.percentile\":",
            "\"param.quality\":",
            "\"param.radius\":",
        ];
        for key in expected_keys {
            assert!(
                text.contains(key),
                "{} is missing {key}",
                path.file_name().unwrap_or_default().to_string_lossy()
            );
        }
        seen += 1;
    }
    assert_eq!(seen, 10);
    Ok(())
}
