use crate::reference;

use std::io;

fn round(x: f64) -> f64 {
    x.round()
}

use openpaintr_core::{CancelToken, Pixel, math};
use openpaintr_engine::{
    operations::{
        OperationContext, OperationProvider as _, Origin, ParamBag, ParamValue, Registry, apply,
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

// Measured on Linux x86_64 on 2026-12-15 against the fitted Paint.NET 5.2
// Emboss model: a 3x3 kernel weighted by cos(angle + k * 45deg) with the
// rows above and below the centre offset by one quarter turn each way, the
// centre row [cos(r), 0, cos(r + 180deg)], neighbour luma divided by the
// square of its alpha fraction, Clamp border, output alpha = source alpha,
// and [128, 128, 128, 0] where the source alpha is zero. Tests 392-394 are
// bit-exact; 391 and 395 differ by at most 1 level on a few pixels (mean
// 0.0073). Target: max <= 1 and mean <= 0.05 per channel, alpha bit-exact.
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 391,
        max: [1, 1, 1, 0],
        mean: [0.05, 0.05, 0.05, 0.0],
    },
    CaseTolerance {
        test: 392,
        max: [1, 1, 1, 0],
        mean: [0.05, 0.05, 0.05, 0.0],
    },
    CaseTolerance {
        test: 393,
        max: [1, 1, 1, 0],
        mean: [0.05, 0.05, 0.05, 0.0],
    },
    CaseTolerance {
        test: 394,
        max: [1, 1, 1, 0],
        mean: [0.05, 0.05, 0.05, 0.0],
    },
    CaseTolerance {
        test: 395,
        max: [1, 1, 1, 0],
        mean: [0.05, 0.05, 0.05, 0.0],
    },
];

#[test]
fn emboss_matches_paint_net_references() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("emboss");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.emboss/emboss")
        .expect("emboss operation registered");

    let cancel = CancelToken::new();
    let mut tested = 0_usize;

    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("Emboss"))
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

        for (index, (actual_pixel, expected_pixel)) in
            actual.iter().zip(&expected_pixels).enumerate()
        {
            assert_eq!(
                actual_pixel.0[3], expected_pixel.0[3],
                "test {} ({}) alpha differs at pixel {index}",
                case.test, case.output
            );
        }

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
    assert_eq!(tested, 5);
    Ok(())
}

fn clamp_coord(at: i32, len: usize) -> usize {
    at.clamp(0, len as i32 - 1) as usize
}

fn sample(px: Pixel) -> f64 {
    let [r, g, b, a] = px.0;
    if a == 0 {
        0.0
    } else {
        let af = f64::from(a) / 255.0;
        (0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b)) / (af * af)
    }
}

fn emboss_reference(size: (u32, u32), pixels: &[Pixel], angle_deg: f32) -> Vec<Pixel> {
    let w = size.0 as usize;
    let h = size.1 as usize;
    let angle = f64::from(angle_deg.clamp(0.0, 360.0)).to_radians();
    let quarter = core::f64::consts::FRAC_PI_4;
    let kernel = [
        [
            math::sin_cos(angle + quarter).1,
            math::sin_cos(angle + 2.0 * quarter).1,
            math::sin_cos(angle + 3.0 * quarter).1,
        ],
        [
            math::sin_cos(angle).1,
            0.0,
            math::sin_cos(angle + 4.0 * quarter).1,
        ],
        [
            math::sin_cos(angle - quarter).1,
            math::sin_cos(angle - 2.0 * quarter).1,
            math::sin_cos(angle - 3.0 * quarter).1,
        ],
    ];

    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let centre = pixels[y * w + x];
            let a0 = centre.0[3];
            if a0 == 0 {
                out.push(Pixel([128, 128, 128, 0]));
                continue;
            }
            let mut sum = 0.0;
            for (ky, row) in kernel.iter().enumerate() {
                let sy = clamp_coord(y as i32 + ky as i32 - 1, h);
                for (kx, &weight) in row.iter().enumerate() {
                    let sx = clamp_coord(x as i32 + kx as i32 - 1, w);
                    sum += weight * sample(pixels[sy * w + sx]);
                }
            }
            let v = round(128.0 + sum * (f64::from(a0) / 255.0)).clamp(0.0, 255.0) as u8;
            out.push(Pixel([v, v, v, a0]));
        }
    }
    out
}

fn load_plugin() -> io::Result<openpaintr_plugins::WasmProvider> {
    let (_dir, path) = reference::effect_package("emboss");
    load_package(&path)
}

#[test]
fn emboss_tiled_matches_whole_image_reference() -> io::Result<()> {
    let provider = load_plugin()?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.emboss/emboss")
        .expect("emboss operation registered");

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
    for angle in [0.0_f32, 45.0_f32, 180.0_f32, 315.0_f32] {
        let mut params = ParamBag::new();
        params.set(String::from("angle"), ParamValue::Float(angle));

        let actual = apply(
            op.as_ref(),
            context((w, h), None, 0),
            &params,
            &tiled_input,
            None,
            &cancel,
        )?;
        let expected = emboss_reference((w, h), &tiled_input, angle);
        assert_eq!(
            actual, expected,
            "tiled plugin output differed from whole-image reference for angle={angle}"
        );
    }
    Ok(())
}

#[test]
fn emboss_is_deterministic() -> io::Result<()> {
    let provider = load_plugin()?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.emboss/emboss")
        .expect("emboss operation registered");

    let source_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let (size, input_pixels) = reference::input(&source_case);

    let cancel = CancelToken::new();
    for angle in [0.0_f32, 90.0_f32] {
        let mut params = ParamBag::new();
        params.set(String::from("angle"), ParamValue::Float(angle));
        let first = apply(
            op.as_ref(),
            context(size, None, 7),
            &params,
            &input_pixels,
            None,
            &cancel,
        )?;
        let second = apply(
            op.as_ref(),
            context(size, None, 99),
            &params,
            &input_pixels,
            None,
            &cancel,
        )?;
        assert_eq!(
            first, second,
            "emboss is not deterministic for angle={angle}"
        );
    }
    Ok(())
}

#[test]
fn emboss_respects_antialiased_selection() -> io::Result<()> {
    let provider = load_plugin()?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.emboss/emboss")
        .expect("emboss operation registered");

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
    params.set(String::from("angle"), ParamValue::Float(45.0));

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
fn emboss_package_exposes_metadata_and_catalogs() -> io::Result<()> {
    let provider = load_plugin()?;
    assert_eq!(provider.id(), "org.openpaintr.effects.emboss");

    let entries = provider.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].descriptor().id.as_str(),
        "org.openpaintr.effects.emboss/emboss"
    );
    assert_eq!(entries[0].descriptor().label_key.as_ref(), "menu.emboss");
    assert!(entries[0].descriptor().supports_repeat);

    let catalogs = &provider.translations().catalogs;
    for lang in [
        "en-us", "fr-fr", "es-es", "de-de", "pt-br", "it-it", "ru-ru", "ar-sa", "zh-cn", "ja-jp",
    ] {
        let catalog = catalogs
            .get(lang)
            .unwrap_or_else(|| panic!("catalog {lang} is missing"));
        assert!(
            catalog.contains_key("menu.emboss") && catalog.contains_key("param.angle"),
            "catalog {lang} lacks the emboss keys: {catalog:?}"
        );
    }
    Ok(())
}
