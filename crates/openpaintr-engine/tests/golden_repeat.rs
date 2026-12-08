//! Pins the engine-level building blocks of Repeat (`LastOperation`,
//! `apply_to_editor`, `Registry::get`, and `OperationSession::take_finished`)
//! before plugin-engine changes add seed tracking and registry-based Repeat
//! across plugins. Repeat itself currently dispatches from the interface
//! (`App::repeat_operation` in `openpaintr-gui`), with no standalone engine
//! `repeat` entry point.

use std::{io, sync::Arc, thread, time::Duration};

use openpaintr_core::{CancelToken, Document, Pixel};
use openpaintr_engine::{
    editor::Editor,
    operations::{
        LastOperation, OperationContext, OperationId, OperationSession, ParamBag, ParamValue,
        Registry, apply_to_editor,
    },
};

const SIZE: (u32, u32) = (17, 11);

/// 64-bit FNV-1a.
fn hash_pixels(pixels: &[Pixel]) -> u64 {
    pixels
        .iter()
        .flat_map(|pixel| pixel.0)
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        })
}

fn layer_zero_pixels() -> Vec<Pixel> {
    (0..SIZE.1)
        .flat_map(|y| {
            (0..SIZE.0).map(move |x| {
                Pixel([
                    (25 + (x * 13 + y * 7) % 180) as u8,
                    (40 + (x * 11 + y * 17) % 165) as u8,
                    (15 + (x * 19 + y * 5) % 190) as u8,
                    if (x + y) % 4 == 0 { 160 } else { 255 },
                ])
            })
        })
        .collect()
}

fn layer_one_pixels() -> Vec<Pixel> {
    (0..SIZE.1)
        .flat_map(|y| {
            (0..SIZE.0).map(move |x| {
                Pixel([
                    (60 + (x * 7 + y * 23) % 140) as u8,
                    (20 + (x * 17 + y * 13) % 185) as u8,
                    (80 + (x * 5 + y * 11) % 150) as u8,
                    if (x * 2 + y) % 5 == 0 { 96 } else { 255 },
                ])
            })
        })
        .collect()
}

fn two_layer_document() -> io::Result<Document> {
    let mut document = Document::new(SIZE.0, SIZE.1)?;
    document
        .layer_pixels_mut(0)?
        .copy_from_slice(&layer_zero_pixels());
    let second = document.add_layer("Second")?;
    document
        .layer_pixels_mut(second)?
        .copy_from_slice(&layer_one_pixels());
    Ok(document)
}

#[test]
fn apply_and_repeat_via_last_operation_on_second_layer() -> io::Result<()> {
    let mut editor = Editor::new(two_layer_document()?);
    let registry = Registry::builtin();
    let op = registry
        .get("openpaintr.hue_saturation")
        .expect("registered");
    let partial_params = ParamBag::new()
        .with("hue", ParamValue::Int(35))
        .with("saturation", ParamValue::Int(130));
    let expected_validated = ParamBag::new()
        .with("hue", ParamValue::Int(35))
        .with("saturation", ParamValue::Int(130))
        .with("lightness", ParamValue::Int(0));

    let colors = (Pixel([10, 20, 30, 255]), Pixel([240, 230, 220, 255]), 0);
    let last: LastOperation = apply_to_editor(
        &mut editor,
        op.as_ref(),
        colors,
        &partial_params,
        &CancelToken::default(),
    )?
    .expect("hue_saturation changes pixels and supports repeat");

    assert_eq!(last.id, OperationId::native("openpaintr.hue_saturation"));
    assert_eq!(last.params, expected_validated);
    let layer0_hash = hash_pixels(editor.active_pixels()?);

    editor.selected = 1;
    let repeated_op = registry.get(last.id.as_str()).expect("registered");
    let second_last = apply_to_editor(
        &mut editor,
        repeated_op.as_ref(),
        colors,
        &last.params,
        &CancelToken::default(),
    )?;
    assert_eq!(second_last.as_ref(), Some(&last));
    let layer1_hash = hash_pixels(editor.active_pixels()?);

    assert_eq!(
        editor.history().collect::<Vec<_>>(),
        ["hue-saturation", "hue-saturation"]
    );
    assert_eq!(
        (layer0_hash, layer1_hash),
        (0x640acbcb4b91bdeb, 0x29736dc5aeff8aac)
    );
    Ok(())
}

#[test]
fn noop_adjustment_returns_none_for_last_operation() -> io::Result<()> {
    let mut editor = Editor::new(two_layer_document()?);
    let registry = Registry::builtin();
    let op = registry
        .get("openpaintr.brightness_contrast")
        .expect("registered");
    let result = apply_to_editor(
        &mut editor,
        op.as_ref(),
        (Pixel::default(), Pixel::default(), 0),
        &ParamBag::new(),
        &CancelToken::default(),
    )?;
    assert_eq!(result, None);
    assert_eq!(editor.history().len(), 0);
    Ok(())
}

#[test]
fn operation_session_produces_same_pixels_and_validated_params_as_repeat() -> io::Result<()> {
    let registry = Registry::builtin();
    let op = registry
        .get("openpaintr.hue_saturation")
        .expect("registered")
        .clone();
    let source = layer_zero_pixels();
    let ctx = OperationContext {
        size: SIZE,
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel([10, 20, 30, 255]),
        secondary: Pixel([240, 230, 220, 255]),
        selection_bounds: None,
        seed: 0,
    };
    let mut session = OperationSession::new(op, ctx, &source, None);
    session.params = ParamBag::new()
        .with("hue", ParamValue::Int(35))
        .with("saturation", ParamValue::Int(130));
    let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    session.start_render(notify.clone());
    for _ in 0..5_000 {
        if !session.rendering() {
            break;
        }
        let _ = session.poll(notify.clone());
        thread::sleep(Duration::from_millis(2));
    }
    assert!(!session.rendering(), "session render did not finish");
    let (rendered, validated) = session.take_finished().expect("finished render");
    assert_eq!(
        validated,
        ParamBag::new()
            .with("hue", ParamValue::Int(35))
            .with("saturation", ParamValue::Int(130))
            .with("lightness", ParamValue::Int(0))
    );
    assert_eq!(hash_pixels(&rendered), 0x640acbcb4b91bdeb);
    Ok(())
}
