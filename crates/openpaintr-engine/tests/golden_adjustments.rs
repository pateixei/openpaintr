//! Pins the pixel outputs of every native adjustment run through the
//! operation host (default and non-default parameters, without and with an
//! antialiased selection), as well as the history label and memory accounted
//! for an applied adjustment, before plugin-engine changes touch host execution
//! and owned history labels.

use std::io;

use openpaintr_core::{CancelToken, Document, Pixel};
use openpaintr_engine::{
    editor::Editor,
    operations::{OperationContext, ParamBag, ParamValue, Registry, apply, apply_to_editor},
    selection::{Selection, Shape},
};

const SIZE: (u32, u32) = (17, 11);

/// 64-bit FNV-1a.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

fn hash_pixels(pixels: &[Pixel]) -> u64 {
    let bytes: Vec<u8> = pixels.iter().flat_map(|pixel| pixel.0).collect();
    hash(&bytes)
}

fn source_pixels() -> Vec<Pixel> {
    (0..SIZE.1)
        .flat_map(|y| {
            (0..SIZE.0).map(move |x| {
                let r = (20 + (x * 13 + y * 7) % 190) as u8;
                let g = (35 + (x * 11 + y * 17) % 175) as u8;
                let b = (15 + (x * 19 + y * 5) % 200) as u8;
                let a = match (x + y * 3) % 5 {
                    0 => 0,
                    1 => 64,
                    2 => 160,
                    _ => 255,
                };
                Pixel([r, g, b, a])
            })
        })
        .collect()
}

fn antialiased_selection() -> Selection {
    Selection::new(Shape::Ellipse, (2, 1), (14, 9))
}

fn custom_params(id: &str) -> ParamBag {
    match id {
        "openpaintr.brightness_contrast" => ParamBag::new()
            .with("brightness", ParamValue::Int(35))
            .with("contrast", ParamValue::Int(-40)),
        "openpaintr.curves" => ParamBag::new().with("mode", ParamValue::Choice(0)).with(
            "luminosity",
            ParamValue::Curve(
                openpaintr_engine::operations::CurvePoints::new(&[(0, 0), (128, 176), (255, 255)])
                    .expect("valid curve"),
            ),
        ),
        "openpaintr.exposure" => ParamBag::new().with("exposure", ParamValue::Int(85)),
        "openpaintr.hue_saturation" => ParamBag::new()
            .with("hue", ParamValue::Int(45))
            .with("saturation", ParamValue::Int(140))
            .with("lightness", ParamValue::Int(-25)),
        "openpaintr.levels" => ParamBag::new()
            .with("red_input_low", ParamValue::Int(20))
            .with("red_input_high", ParamValue::Int(210))
            .with("red_gamma", ParamValue::Float(1.4))
            .with("green_output_low", ParamValue::Int(15))
            .with("green_output_high", ParamValue::Int(230))
            .with("blue_input_low", ParamValue::Int(10))
            .with("blue_gamma", ParamValue::Float(0.7)),
        "openpaintr.posterize" => ParamBag::new()
            .with("linked", ParamValue::Bool(false))
            .with("red", ParamValue::Int(4))
            .with("green", ParamValue::Int(6))
            .with("blue", ParamValue::Int(5))
            .with("alpha_on", ParamValue::Bool(false))
            .with("alpha", ParamValue::Int(8)),
        "openpaintr.sepia" => ParamBag::new().with("intensity", ParamValue::Int(85)),
        "openpaintr.temperature_tint" => ParamBag::new()
            .with("temperature", ParamValue::Int(40))
            .with("tint", ParamValue::Int(-30)),
        other => panic!("missing custom parameter set for native adjustment {other}"),
    }
}

const EXPECTED: &[(&str, &str, u64)] = &[
    ("openpaintr.auto_level", "default/full", 0x4144a3d328a3cc89),
    (
        "openpaintr.auto_level",
        "default/selected",
        0x4222262471954b22,
    ),
    (
        "openpaintr.black_and_white",
        "default/full",
        0x4c07aec23d1405b4,
    ),
    (
        "openpaintr.black_and_white",
        "default/selected",
        0x2f12fd9e627728b4,
    ),
    (
        "openpaintr.brightness_contrast",
        "default/full",
        0xb556e589df311c2e,
    ),
    (
        "openpaintr.brightness_contrast",
        "default/selected",
        0x9ecd155bdd743b35,
    ),
    (
        "openpaintr.brightness_contrast",
        "custom/full",
        0x40a969c02870265f,
    ),
    (
        "openpaintr.brightness_contrast",
        "custom/selected",
        0x08323e246b15e552,
    ),
    ("openpaintr.curves", "default/full", 0xb556e589df311c2e),
    ("openpaintr.curves", "default/selected", 0x9ecd155bdd743b35),
    ("openpaintr.curves", "custom/full", 0x84c03f343ca43dd1),
    ("openpaintr.curves", "custom/selected", 0x38a0c34d7e4566a2),
    ("openpaintr.exposure", "default/full", 0xda0f8749e5a6b317),
    (
        "openpaintr.exposure",
        "default/selected",
        0x45c1c3ca5d7f367c,
    ),
    ("openpaintr.exposure", "custom/full", 0x89f9232dbcb13a29),
    ("openpaintr.exposure", "custom/selected", 0xa2688c7ef41f2708),
    (
        "openpaintr.hue_saturation",
        "default/full",
        0xda0f8749e5a6b317,
    ),
    (
        "openpaintr.hue_saturation",
        "default/selected",
        0x45c1c3ca5d7f367c,
    ),
    (
        "openpaintr.hue_saturation",
        "custom/full",
        0x8846709e58e7af15,
    ),
    (
        "openpaintr.hue_saturation",
        "custom/selected",
        0xd2aed9910a243f6f,
    ),
    (
        "openpaintr.invert_alpha",
        "default/full",
        0xa59e09d61b37e337,
    ),
    (
        "openpaintr.invert_alpha",
        "default/selected",
        0x843bf0c1690da59d,
    ),
    (
        "openpaintr.invert_colors",
        "default/full",
        0x4b30b19fed4656c3,
    ),
    (
        "openpaintr.invert_colors",
        "default/selected",
        0xd642df6ca6920175,
    ),
    ("openpaintr.levels", "default/full", 0xb556e589df311c2e),
    ("openpaintr.levels", "default/selected", 0x9ecd155bdd743b35),
    ("openpaintr.levels", "custom/full", 0x9752b07400682625),
    ("openpaintr.levels", "custom/selected", 0xc952e99d40169b8d),
    ("openpaintr.posterize", "default/full", 0xa97db4a7efa56bfb),
    (
        "openpaintr.posterize",
        "default/selected",
        0x1ef03e872a400516,
    ),
    ("openpaintr.posterize", "custom/full", 0x9f15ce5d8997e85c),
    (
        "openpaintr.posterize",
        "custom/selected",
        0x2fa6ce2374b1c554,
    ),
    ("openpaintr.sepia", "default/full", 0xf6c63e072be8798b),
    ("openpaintr.sepia", "default/selected", 0x9e36e1cd31ffc965),
    ("openpaintr.sepia", "custom/full", 0x59ce0dbaca9dfe3f),
    ("openpaintr.sepia", "custom/selected", 0xfe0a9007d09b6ae9),
    (
        "openpaintr.temperature_tint",
        "default/full",
        0xda0f8749e5a6b317,
    ),
    (
        "openpaintr.temperature_tint",
        "default/selected",
        0x45c1c3ca5d7f367c,
    ),
    (
        "openpaintr.temperature_tint",
        "custom/full",
        0xb2382a612b2bfc58,
    ),
    (
        "openpaintr.temperature_tint",
        "custom/selected",
        0xe8980d89e8d59345,
    ),
];

#[test]
fn every_native_adjustment_matches_golden_pixels() -> io::Result<()> {
    let source = source_pixels();
    let selection = antialiased_selection();
    let sel_ref = &selection;
    let partial_count = (0..SIZE.1)
        .flat_map(|y| (0..SIZE.0).map(move |x| sel_ref.coverage_u8((x, y))))
        .filter(|coverage| !matches!(coverage, 0 | 255))
        .count();
    assert!(
        partial_count > 0,
        "ellipse selection must have antialiased partial coverage"
    );

    let registry = Registry::builtin();
    let cancel = CancelToken::default();
    let full_ctx = OperationContext {
        size: SIZE,
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel([20, 40, 60, 255]),
        secondary: Pixel([220, 200, 180, 255]),
        selection_bounds: None,
        seed: 0,
    };
    let selected_ctx = OperationContext {
        selection_bounds: selection.bounds(SIZE),
        ..full_ctx.clone()
    };

    let mut actual: Vec<(String, String, u64)> = Vec::new();
    for entry in registry.entries() {
        let id = entry.descriptor().id.as_str().to_owned();
        let mut param_cases = vec![("default", ParamBag::new())];
        if !entry.schema().is_empty() {
            param_cases.push(("custom", custom_params(&id)));
        }
        for (param_name, params) in param_cases {
            for (scope_name, ctx, sel) in [
                ("full", &full_ctx, None),
                ("selected", &selected_ctx, Some(&selection)),
            ] {
                let out = apply(entry.as_ref(), ctx.clone(), &params, &source, sel, &cancel)?;
                actual.push((
                    id.clone(),
                    format!("{param_name}/{scope_name}"),
                    hash_pixels(&out),
                ));
            }
        }
    }

    let format_table = |rows: &[(&str, &str, u64)]| -> String {
        rows.iter()
            .map(|(id, case, h)| format!("(\"{id}\", \"{case}\", 0x{h:016x}),"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let actual_refs: Vec<(&str, &str, u64)> = actual
        .iter()
        .map(|(id, case, h)| (id.as_str(), case.as_str(), *h))
        .collect();
    assert_eq!(
        actual_refs,
        EXPECTED,
        "actual golden table:\n{}",
        format_table(&actual_refs)
    );
    Ok(())
}

#[test]
fn applied_adjustment_records_history_label_and_memory() -> io::Result<()> {
    let mut document = Document::new(SIZE.0, SIZE.1)?;
    document
        .layer_pixels_mut(0)?
        .copy_from_slice(&source_pixels());
    let mut editor = Editor::new(document);
    assert_eq!(editor.history().len(), 0);
    assert_eq!(editor.history_bytes(), 0);

    let registry = Registry::builtin();
    let entry = registry
        .get("openpaintr.brightness_contrast")
        .expect("registered");
    let params = custom_params("openpaintr.brightness_contrast");
    apply_to_editor(
        &mut editor,
        entry.as_ref(),
        (Pixel([20, 40, 60, 255]), Pixel([220, 200, 180, 255]), 0),
        &params,
        &CancelToken::default(),
    )?;

    assert_eq!(
        editor.history().collect::<Vec<_>>(),
        ["brightness-contrast"]
    );
    assert_eq!(editor.history_bytes(), 876);
    Ok(())
}
