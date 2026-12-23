//! Adjustments and effects reach the interface only through the operation
//! registry: a test entry, named nowhere but here, appears in the menus,
//! the shortcuts, Repeat, and its previewed session.

use std::{io, sync::Arc, time::Duration};

use openpaintr_core::CancelToken;

use super::driver::{TestDriver, text_rects};
use super::*;
use crate::operations::{
    ControlKind, ControlSpec, DefaultShortcuts, DialogKind, Operation, OperationContext,
    OperationDescriptor, OperationId, OperationKind, OperationProvider, Origin, ParamBag,
    ParamValue, Registry as Operations, TileView, UiNode, UiSchema,
};
use crate::shortcuts::OperationAction;

/// Sets the red channel to `amount` of full.
struct Tint {
    descriptor: OperationDescriptor,
    schema: UiSchema,
}

impl Tint {
    fn not_repeatable() -> Self {
        let mut tint = Self::new();
        tint.descriptor.supports_repeat = false;
        tint
    }

    fn new() -> Self {
        Self {
            descriptor: OperationDescriptor {
                id: OperationId::new("org.example.tint"),
                label_key: "test-tint".into(),
                kind: OperationKind::Effect,
                category_key: Some("test-category".into()),
                shortcut_action: Some("org.example.tint".into()),
                shortcuts: DefaultShortcuts {
                    paint_net: vec!["Ctrl+Alt+Shift+T".into()],
                    adobe: Vec::new(),
                },
                dialog: DialogKind::Schema,
                supports_repeat: true,
                order: 0,
            },
            schema: UiSchema {
                nodes: vec![UiNode::Control(ControlSpec {
                    key: "amount".into(),
                    label_key: "test-amount".into(),
                    enabled_if: None,
                    kind: ControlKind::Float {
                        min: 0.0,
                        max: 1.0,
                        default: 0.5,
                        decimals: 2,
                    },
                })],
            },
        }
    }
}

impl Operation for Tint {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn render_tile(
        &self,
        _: &OperationContext,
        params: &ParamBag,
        _: Option<&[u8]>,
        src: &TileView<'_>,
        out: &mut [Pixel],
        _: &CancelToken,
    ) -> io::Result<()> {
        let red = (params.float("amount").unwrap_or(0.0) * 255.0).round() as u8;
        for (out, pixel) in out.iter_mut().zip(src.pixels) {
            *out = Pixel([red, pixel.0[1], pixel.0[2], pixel.0[3]]);
        }
        Ok(())
    }
}

struct TestProvider;

impl OperationProvider for TestProvider {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        vec![Arc::new(Tint::new())]
    }
}

fn gray_document() -> Document {
    let mut document = Document::new(64, 48).expect("document");
    document
        .layer_pixels_mut(0)
        .expect("layer")
        .fill(Pixel([40, 80, 120, 255]));
    document
}

/// A driver whose registry also holds the test entry.
fn driver() -> TestDriver {
    driver_with(&TestProvider)
}

fn driver_with(provider: &dyn OperationProvider) -> TestDriver {
    let mut driver = TestDriver::new(gray_document());
    let mut operations = Operations::builtin();
    assert!(operations.add(provider, Origin::External).is_empty());
    driver.app.shortcuts = Shortcuts::with_operations(OperationAction::from_registry(&operations));
    driver.app.operations = Arc::new(operations);
    driver.step();
    driver
}

fn ctrl_alt_shift() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        alt: true,
        shift: true,
        ..egui::Modifiers::NONE
    }
}

fn ctrl_shift() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..egui::Modifiers::NONE
    }
}

fn first_pixel(driver: &TestDriver) -> Pixel {
    driver.app.tab().editor.active_pixels().expect("layer")[0]
}

/// Steps frames until the session's preview has rendered.
fn wait_for_preview(driver: &mut TestDriver) {
    for _ in 0..400 {
        driver.step();
        match &driver.app.tab().session {
            Some(ActiveSession::Operation(session)) if !session.rendering() => return,
            Some(ActiveSession::Operation(_)) => std::thread::sleep(Duration::from_millis(5)),
            _ => panic!("no operation session"),
        }
    }
    panic!("the preview never finished");
}

fn click_text(driver: &mut TestDriver, text: &str) {
    let output = driver.step();
    let rect = *text_rects(&output, text)
        .first()
        .unwrap_or_else(|| panic!("{text} is not shown"));
    driver.click(rect.center(), PointerButton::Primary, egui::Modifiers::NONE);
}

#[test]
fn the_menus_list_registry_entries_by_kind_and_category() {
    let mut driver = driver();
    click_text(&mut driver, tr("adjustments"));
    let output = driver.step();
    assert!(!text_rects(&output, tr("invert-colors")).is_empty());
    assert!(!text_rects(&output, tr("invert-alpha")).is_empty());
    assert!(text_rects(&output, "test-category").is_empty());

    driver.press_key(egui::Key::Escape);
    click_text(&mut driver, tr("effects"));
    let output = driver.step();
    assert!(!text_rects(&output, "test-category").is_empty());
    assert!(!text_rects(&output, tr("repeat-operation")).is_empty());
}

#[test]
fn a_menu_entry_without_dialog_applies_at_once() {
    let mut driver = driver();
    click_text(&mut driver, tr("adjustments"));
    click_text(&mut driver, tr("invert-colors"));
    driver.step();
    assert_eq!(first_pixel(&driver), Pixel([215, 175, 135, 255]));
    assert_eq!(
        driver.app.tab().editor.history().collect::<Vec<_>>(),
        ["invert-colors"]
    );
    assert!(driver.app.tab().session.is_none());
}

#[test]
fn shortcuts_run_entries_and_repeat_applies_the_last_again() {
    let mut driver = driver();
    driver.send_key(egui::Key::I, ctrl_shift());
    assert_eq!(first_pixel(&driver), Pixel([215, 175, 135, 255]));
    driver.send_key(
        egui::Key::F,
        egui::Modifiers {
            ctrl: true,
            command: true,
            ..egui::Modifiers::NONE
        },
    );
    assert_eq!(first_pixel(&driver), Pixel([40, 80, 120, 255]));
    assert_eq!(
        driver.app.tab().editor.history().collect::<Vec<_>>(),
        ["invert-colors", "invert-colors"]
    );
}

#[test]
fn an_entry_with_a_schema_previews_then_commits_one_entry() {
    let mut driver = driver();
    driver.send_key(egui::Key::T, ctrl_alt_shift());
    wait_for_preview(&mut driver);
    // The default amount is previewed; the layer itself is untouched.
    assert_eq!(first_pixel(&driver), Pixel([40, 80, 120, 255]));
    let Some(ActiveSession::Operation(session)) = &mut driver.app.tab_mut().session else {
        panic!("no session");
    };
    let size = (64, 48);
    assert_eq!(
        session.region(size, ((0, 0), (0, 0))).unwrap(),
        [Pixel([128, 80, 120, 255])]
    );
    session.params.set("amount", ParamValue::Float(1.0));
    let ctx = driver.ctx.clone();
    session.start_render(&ctx);
    wait_for_preview(&mut driver);
    let Some(ActiveSession::Operation(session)) = &driver.app.tab().session else {
        panic!("no session");
    };
    assert_eq!(
        session.region(size, ((0, 0), (0, 0))).unwrap(),
        [Pixel([255, 80, 120, 255])]
    );

    click_text(&mut driver, tr("ok"));
    driver.step();
    assert!(driver.app.tab().session.is_none());
    assert_eq!(first_pixel(&driver), Pixel([255, 80, 120, 255]));
    assert_eq!(
        driver.app.tab().editor.history().collect::<Vec<_>>(),
        ["test-tint"]
    );
    let last = driver.app.last_operation.clone().expect("remembered");
    assert_eq!(last.params.float("amount"), Some(1.0));
    assert_eq!(last.seed, 0);
}

#[test]
fn cancelling_the_dialog_leaves_the_layer_and_history_alone() {
    let mut driver = driver();
    driver.send_key(egui::Key::T, ctrl_alt_shift());
    wait_for_preview(&mut driver);
    click_text(&mut driver, tr("cancel"));
    driver.step();
    assert!(driver.app.tab().session.is_none());
    assert_eq!(first_pixel(&driver), Pixel([40, 80, 120, 255]));
    assert_eq!(driver.app.tab().editor.history().count(), 0);
    assert!(driver.app.last_operation.is_none());
}

fn ctrl() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    }
}

/// Opens the test entry, raises its amount to full, and confirms.
fn tint_fully(driver: &mut TestDriver) {
    driver.send_key(egui::Key::T, ctrl_alt_shift());
    wait_for_preview(driver);
    let ctx = driver.ctx.clone();
    let Some(ActiveSession::Operation(session)) = &mut driver.app.tab_mut().session else {
        panic!("no session");
    };
    session.params.set("amount", ParamValue::Float(1.0));
    session.start_render(&ctx);
    wait_for_preview(driver);
    click_text(driver, tr("ok"));
    driver.step();
}

#[test]
fn repeat_applies_a_package_entry_with_its_parameters() {
    let mut driver = driver();
    tint_fully(&mut driver);
    click_text(&mut driver, tr("effects"));
    let output = driver.step();
    let label = i18n::format("repeat-operation-named", &[&"test-tint"]);
    assert!(!text_rects(&output, &label).is_empty(), "{label}");
    driver.press_key(egui::Key::Escape);
    driver.app.tab_mut().editor.undo().expect("undo");
    assert_eq!(first_pixel(&driver), Pixel([40, 80, 120, 255]));
    driver.send_key(egui::Key::F, ctrl());
    assert!(driver.app.tab().session.is_none(), "Repeat opens no dialog");
    assert_eq!(first_pixel(&driver), Pixel([255, 80, 120, 255]));
}

struct NotRepeatable;

impl OperationProvider for NotRepeatable {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        vec![Arc::new(Tint::not_repeatable())]
    }
}

#[test]
fn entries_that_refuse_repeat_leave_the_previous_target() {
    let mut driver = driver_with(&NotRepeatable);
    driver.send_key(egui::Key::I, ctrl_shift());
    tint_fully(&mut driver);
    assert_eq!(first_pixel(&driver), Pixel([255, 175, 135, 255]));
    let last = driver.app.last_operation.clone().expect("remembered");
    assert_eq!(last.id.as_str(), "openpaintr.invert_colors");
}

#[test]
fn closing_the_document_with_the_dialog_open_applies_nothing() {
    let mut driver = driver();
    driver.send_key(egui::Key::T, ctrl_alt_shift());
    wait_for_preview(&mut driver);
    driver.app.commit_active_session();
    assert!(driver.app.tab().session.is_none());
    assert_eq!(first_pixel(&driver), Pixel([40, 80, 120, 255]));
    assert_eq!(driver.app.tab().editor.history().count(), 0);
}

#[test]
fn shortcuts_run_entries_while_the_layers_panel_has_focus() {
    let mut driver = driver();
    driver.press_key(egui::Key::F7);
    assert!(driver.app.layers_clicked);
    driver.send_key(egui::Key::I, ctrl_shift());
    assert_eq!(first_pixel(&driver), Pixel([215, 175, 135, 255]));
    assert!(driver.app.layers_clicked, "the panel keeps the keyboard");
}

#[test]
fn the_adjustments_menu_lists_the_native_adjustments_in_order() {
    let mut driver = driver();
    click_text(&mut driver, tr("adjustments"));
    let output = driver.step();
    let labels = [
        tr("auto-level").to_owned(),
        tr("black-and-white").to_owned(),
        format!("{}…", tr("brightness-contrast")),
        format!("{}…", tr("curves")),
        format!("{}…", tr("exposure")),
        format!("{}…", tr("hue-saturation")),
        tr("invert-alpha").to_owned(),
        tr("invert-colors").to_owned(),
        format!("{}…", tr("levels")),
        format!("{}…", tr("posterize")),
        format!("{}…", tr("sepia")),
        format!("{}…", tr("temperature-tint")),
    ];
    let tops: Vec<f32> = labels
        .iter()
        .map(|label| {
            text_rects(&output, label)
                .first()
                .unwrap_or_else(|| panic!("{label} is not shown"))
                .top()
        })
        .collect();
    assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{tops:?}");
}

#[test]
fn sepia_from_its_dialog_matches_the_engine() {
    let mut driver = driver();
    driver.send_key(egui::Key::E, ctrl_shift());
    wait_for_preview(&mut driver);
    click_text(&mut driver, tr("ok"));
    driver.step();
    let expected = crate::operations::adjustments::sepia(Pixel([40, 80, 120, 255]), 0.5);
    assert_eq!(first_pixel(&driver), expected);
    assert_eq!(
        driver.app.tab().editor.history().collect::<Vec<_>>(),
        ["sepia"]
    );
}

/// The parameters of the open operation session.
fn session_params(driver: &TestDriver) -> ParamBag {
    let Some(ActiveSession::Operation(session)) = &driver.app.tab().session else {
        panic!("no session");
    };
    session.params.clone()
}

#[test]
fn levels_opens_its_own_dialog_where_auto_sets_what_auto_level_does() {
    let mut driver = TestDriver::new(gray_document());
    for (index, pixel) in driver
        .app
        .tab_mut()
        .editor
        .document
        .layer_pixels_mut(0)
        .expect("layer")
        .iter_mut()
        .enumerate()
    {
        let value = 60 + (index % 7) as u8 * 10;
        *pixel = Pixel([value, value / 2, 200, 255]);
    }
    driver.step();
    let before = driver
        .app
        .tab()
        .editor
        .active_pixels()
        .expect("layer")
        .to_vec();
    driver.send_key(egui::Key::L, ctrl());
    let output = driver.step();
    for key in [
        "levels-input",
        "levels-gamma",
        "levels-output",
        "levels-auto",
    ] {
        assert!(!text_rects(&output, tr(key)).is_empty(), "{key}");
    }
    let defaults = session_params(&driver);
    // Drawing the controls changes nothing.
    wait_for_preview(&mut driver);
    assert_eq!(session_params(&driver), defaults);

    click_text(&mut driver, tr("levels-auto"));
    wait_for_preview(&mut driver);
    let auto = session_params(&driver);
    assert_ne!(auto, defaults);
    let found = crate::operations::levels::histogram(
        &OperationContext::for_editor(
            &driver.app.tab().editor,
            Pixel::default(),
            Pixel::default(),
            0,
        ),
        driver.app.tab().editor.active_pixels().expect("layer"),
        None,
    );
    for (channel, histogram) in ["red", "green", "blue"].iter().zip(&found) {
        assert_eq!(
            crate::operations::levels::ChannelLevels::read(&auto, channel),
            crate::operations::levels::ChannelLevels::auto(histogram),
            "{channel}"
        );
    }
    for _ in 0..3 {
        driver.step();
    }
    assert_eq!(
        session_params(&driver),
        auto,
        "the sliders keep Auto's values"
    );
    click_text(&mut driver, tr("ok"));
    driver.step();
    let levelled = driver
        .app
        .tab()
        .editor
        .active_pixels()
        .expect("layer")
        .to_vec();
    assert_ne!(levelled, before);
    assert_eq!(
        driver.app.tab().editor.history().collect::<Vec<_>>(),
        ["levels"]
    );

    driver.app.tab_mut().editor.undo().expect("undo");
    click_text(&mut driver, tr("adjustments"));
    click_text(&mut driver, tr("auto-level"));
    driver.step();
    assert_eq!(
        driver.app.tab().editor.active_pixels().expect("layer"),
        levelled,
        "Auto-Level"
    );
}

#[test]
fn drawing_the_levels_controls_changes_nothing() {
    use crate::levels_dialog::LevelsState;
    use crate::operations::levels::ChannelLevels;
    let registry = Operations::builtin();
    let levels = registry.get("openpaintr.levels").expect("registered");
    let mut params = levels.schema().defaults();
    let mut red = ChannelLevels::read(&params, "red");
    red.input_low = 20;
    red.write(&mut params, "red");
    let mut state = LevelsState::new([[1; 256]; 3]);
    let ctx = egui::Context::default();
    let mut changed = false;
    // A frame without input changes nothing, even with unequal channels.
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            changed = state.ui(ui, &mut params);
        });
    });
    assert!(!changed);
    assert_eq!(ChannelLevels::read(&params, "red").input_low, 20);
    assert_eq!(ChannelLevels::read(&params, "green").input_low, 0);
}

#[test]
fn a_levels_change_reaches_the_checked_channels_and_pushes_limits() {
    use crate::levels_dialog::write;
    use crate::operations::levels::ChannelLevels;
    let registry = Operations::builtin();
    let levels = registry.get("openpaintr.levels").expect("registered");
    let mut params = levels.schema().defaults();
    let own = |input_low, input_high, gamma, output_low, output_high| ChannelLevels {
        input_low,
        input_high,
        gamma,
        output_low,
        output_high,
    };
    own(10, 100, 2.0, 0, 255).write(&mut params, "red");
    own(0, 255, 1.0, 50, 60).write(&mut params, "green");
    own(5, 250, 0.5, 1, 254).write(&mut params, "blue");
    let read = |params: &ParamBag, channel| ChannelLevels::read(params, channel);

    // Red and green checked, red shown: raising its low input past its high one.
    let before = read(&params, "red");
    let after = ChannelLevels {
        input_low: 120,
        ..before
    };
    write(&mut params, [true, true, false], before, after);
    assert_eq!(read(&params, "red"), own(120, 121, 2.0, 0, 255));
    assert_eq!(read(&params, "green"), own(120, 255, 1.0, 50, 60));
    assert_eq!(read(&params, "blue"), own(5, 250, 0.5, 1, 254));

    // Lowering the high output below the low one, and the high input likewise.
    let before = read(&params, "green");
    let after = ChannelLevels {
        output_high: 20,
        input_high: 90,
        ..before
    };
    write(&mut params, [false, true, false], before, after);
    assert_eq!(read(&params, "green"), own(89, 90, 1.0, 20, 20));
    assert_eq!(read(&params, "red"), own(120, 121, 2.0, 0, 255));

    // Raising the low output past the high one, and changing the gamma.
    let before = read(&params, "blue");
    let after = ChannelLevels {
        output_low: 255,
        gamma: 3.0,
        ..before
    };
    write(&mut params, [false, false, true], before, after);
    assert_eq!(read(&params, "blue"), own(5, 250, 3.0, 255, 255));
}

#[test]
fn linked_controls_take_the_value_just_set() {
    use crate::operation_ui::link;
    let registry = Operations::builtin();
    let posterize = registry.get("openpaintr.posterize").expect("registered");
    let UiNode::Linked { children, .. } = &posterize.schema().nodes[0] else {
        panic!("posterize links its channels");
    };
    let before = posterize.schema().defaults();
    let mut params = before.clone();
    params.set("green", ParamValue::Int(5));
    link(children, &before, &mut params);
    for channel in ["red", "green", "blue", "alpha"] {
        assert_eq!(params.int(channel), Some(5), "{channel}");
    }
    assert_eq!(
        params.bool("red_on"),
        Some(true),
        "checkboxes are not linked"
    );
}

/// Whether a shape covers the whole window with a see-through color, as the
/// shade behind a modal dialog does.
fn shades(shape: &egui::Shape, screen: Rect) -> bool {
    match shape {
        egui::Shape::Rect(rect) => {
            rect.rect.contains_rect(screen.shrink(1.0)) && rect.fill.a() > 0 && rect.fill.a() < 255
        }
        egui::Shape::Vec(shapes) => shapes.iter().any(|shape| shades(shape, screen)),
        _ => false,
    }
}

#[test]
fn the_levels_dialog_fits_in_the_window_and_keeps_its_size() {
    let mut driver = TestDriver::new(gray_document());
    driver.step();
    driver.send_key(egui::Key::L, ctrl());
    let mut sizes = Vec::new();
    for _ in 0..6 {
        let output = driver.step();
        let mut found = Vec::new();
        for key in ["levels", "levels-auto", "reset", "ok", "cancel"] {
            let rects = text_rects(&output, tr(key));
            let rect = *rects
                .first()
                .unwrap_or_else(|| panic!("{key} is not shown"));
            assert!(driver.screen.contains_rect(rect), "{key} at {rect:?}");
            found.push(rect);
        }
        sizes.push(found[4].bottom() - found[0].top());
    }
    assert!(sizes.windows(2).all(|pair| pair[0] == pair[1]), "{sizes:?}");
}

#[test]
fn an_operation_dialog_leaves_the_picture_unshaded() {
    let mut driver = driver();
    let screen = driver.screen;
    let output = driver.step();
    assert!(
        !output
            .shapes
            .iter()
            .any(|clipped| shades(&clipped.shape, screen))
    );
    driver.send_key(egui::Key::L, ctrl());
    driver.step();
    let output = driver.step();
    assert!(
        !text_rects(&output, tr("ok")).is_empty(),
        "a dialog is open"
    );
    assert!(
        !output
            .shapes
            .iter()
            .any(|clipped| shades(&clipped.shape, screen)),
        "the picture behind the dialog is shaded"
    );
}

#[test]
fn an_operation_dialog_waits_for_an_answer() {
    let mut driver = TestDriver::new(gray_document());
    driver.step();
    driver.send_key(egui::Key::L, ctrl());
    let output = driver.step();
    let dialog = text_rects(&output, tr("levels"))[0];
    // A click on the picture beside the dialog leaves it open.
    let outside = egui::pos2(driver.screen.left() + 40.0, driver.screen.center().y);
    assert!(!dialog.contains(outside));
    driver.click(outside, PointerButton::Primary, egui::Modifiers::NONE);
    driver.step();
    assert!(matches!(
        driver.app.tab().session,
        Some(ActiveSession::Operation(_))
    ));
    assert!(!driver.app.tab().editor.has_edits());
    // Escape cancels it, as its Cancel button does.
    driver.press_key(egui::Key::Escape);
    driver.step();
    assert!(driver.app.tab().session.is_none());
    assert!(!driver.app.tab().editor.has_edits());
}

#[test]
fn an_operation_dialog_moves_with_its_title() {
    let mut driver = TestDriver::new(gray_document());
    driver.step();
    driver.send_key(egui::Key::L, ctrl());
    driver.step();
    let output = driver.step();
    let title = text_rects(&output, tr("levels"))[0];
    let ok = text_rects(&output, tr("ok"))[0];
    // From the empty part of the header, beside the title.
    let from = title.right_center() + vec2(30.0, 0.0);
    super::driver::drag_slowly(&mut driver, from, from + vec2(-200.0, 80.0));
    driver.step();
    let output = driver.step();
    let moved = text_rects(&output, tr("ok"))[0];
    assert!(
        (moved.center() - ok.center() - vec2(-200.0, 80.0)).length() < 1.0,
        "{ok:?} -> {moved:?}"
    );
    // Dragging changes nothing else and closes nothing.
    assert!(matches!(
        driver.app.tab().session,
        Some(ActiveSession::Operation(_))
    ));
    assert!(!driver.app.tab().editor.has_edits());
}

/// The layer's pixels as the canvas shows them while the session is open.
fn shown(driver: &mut TestDriver) -> Vec<Pixel> {
    let size = driver.app.tab().editor.document.dimensions();
    let Some(ActiveSession::Operation(session)) = &driver.app.tab().session else {
        panic!("no operation session");
    };
    session
        .region(size, ((0, 0), (size.0 - 1, size.1 - 1)))
        .expect("region")
}

#[test]
fn preview_switches_between_the_result_and_the_layer_as_it_was() {
    let mut driver = driver();
    let before = driver
        .app
        .tab()
        .editor
        .active_pixels()
        .expect("layer")
        .to_vec();
    driver.send_key(egui::Key::T, ctrl_alt_shift());
    wait_for_preview(&mut driver);
    let result = shown(&mut driver);
    assert_ne!(result, before);
    click_text(&mut driver, tr("preview"));
    driver.step();
    assert_eq!(shown(&mut driver), before);
    click_text(&mut driver, tr("preview"));
    driver.step();
    assert_eq!(shown(&mut driver), result);
    // OK applies the result whether or not it is shown.
    click_text(&mut driver, tr("preview"));
    click_text(&mut driver, tr("ok"));
    driver.step();
    assert_eq!(
        driver.app.tab().editor.active_pixels().expect("layer"),
        result.as_slice()
    );
}

#[test]
fn a_number_shows_its_label_and_value_on_one_row_above_its_slider() {
    let mut driver = driver();
    driver.send_key(egui::Key::T, ctrl_alt_shift());
    driver.step();
    let output = driver.step();
    let label = *text_rects(&output, "test-amount")
        .first()
        .expect("the label is shown");
    let value = *text_rects(&output, "0.50")
        .first()
        .expect("the value is shown");
    assert!(
        (label.center().y - value.center().y).abs() < 4.0,
        "{label:?} {value:?}"
    );
    assert!(
        value.left() > label.right() + 100.0,
        "the value is at the right"
    );
}

struct Directional {
    descriptor: OperationDescriptor,
    schema: UiSchema,
}

impl Directional {
    fn new() -> Self {
        Self {
            descriptor: OperationDescriptor {
                id: OperationId::new("org.example.directional"),
                label_key: "test-directional".into(),
                kind: OperationKind::Effect,
                category_key: Some("test-category".into()),
                shortcut_action: None,
                shortcuts: DefaultShortcuts::default(),
                dialog: DialogKind::Schema,
                supports_repeat: true,
                order: 0,
            },
            schema: UiSchema {
                nodes: vec![
                    UiNode::Control(ControlSpec {
                        key: "angle".into(),
                        label_key: "test-angle".into(),
                        enabled_if: None,
                        kind: ControlKind::Angle {
                            min: -180.0,
                            max: 180.0,
                            default: 45.0,
                            decimals: 1,
                        },
                    }),
                    UiNode::Control(ControlSpec {
                        key: "center".into(),
                        label_key: "test-center".into(),
                        enabled_if: None,
                        kind: ControlKind::CenterOffset {
                            min: (-1.0, -2.0),
                            max: (1.0, 2.0),
                            default: (0.25, -0.5),
                        },
                    }),
                ],
            },
        }
    }
}

impl Operation for Directional {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn render_tile(
        &self,
        _: &OperationContext,
        _: &ParamBag,
        _: Option<&[u8]>,
        src: &TileView<'_>,
        out: &mut [Pixel],
        _: &CancelToken,
    ) -> io::Result<()> {
        out.copy_from_slice(src.pixels);
        Ok(())
    }
}

struct DirectionalProvider;

impl OperationProvider for DirectionalProvider {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        vec![Arc::new(Directional::new())]
    }
}

#[test]
fn angle_and_center_offset_controls_render_and_update_independently() {
    let mut driver = driver_with(&DirectionalProvider);
    let ctx = driver.ctx.clone();
    driver
        .app
        .run_operation(&ctx, &OperationId::new("org.example.directional"));
    wait_for_preview(&mut driver);
    let output = driver.step();

    let angle_label = i18n::format("angle-label", &[&"test-angle"]);
    assert!(
        !text_rects(&output, &angle_label).is_empty(),
        "angle label {angle_label} is shown"
    );
    assert!(
        !text_rects(&output, "45.0°").is_empty(),
        "angle value with degree suffix is shown"
    );
    assert!(
        !text_rects(&output, "test-center").is_empty(),
        "center offset label is shown"
    );

    let x_label = *text_rects(&output, tr("center-offset-x"))
        .first()
        .expect("X label is shown");
    let x_value = *text_rects(&output, "0.25")
        .first()
        .expect("X value is shown");
    let y_label = *text_rects(&output, tr("center-offset-y"))
        .first()
        .expect("Y label is shown");
    let y_value = *text_rects(&output, "-0.50")
        .first()
        .expect("Y value is shown");

    assert!(
        (x_label.center().y - y_label.center().y).abs() < 4.0
            && (x_value.center().y - y_value.center().y).abs() < 4.0,
        "X and Y fields sit on one row: x={x_value:?} y={y_value:?}"
    );
    assert!(
        x_label.right() < x_value.left()
            && x_value.right() < y_label.left()
            && y_label.right() < y_value.left(),
        "X and Y fields sit side by side"
    );

    let x_center = x_value.center();
    super::driver::drag_slowly(&mut driver, x_center, x_center + vec2(40.0, 0.0));
    driver.step();
    let (x_after_x_drag, y_after_x_drag) = session_params(&driver).pair("center").expect("pair");
    assert!(
        x_after_x_drag > 0.25 && x_after_x_drag <= 1.0,
        "dragging X changed X within bounds: {x_after_x_drag}"
    );
    assert_eq!(y_after_x_drag, -0.5, "dragging X left Y unchanged");

    let output = driver.step();
    let y_value = *text_rects(&output, "-0.50")
        .first()
        .expect("Y value is still -0.50");
    let y_center = y_value.center();
    super::driver::drag_slowly(&mut driver, y_center, y_center + vec2(40.0, 0.0));
    driver.step();
    let (x_after_y_drag, y_after_y_drag) = session_params(&driver).pair("center").expect("pair");
    assert_eq!(
        x_after_y_drag, x_after_x_drag,
        "dragging Y left X unchanged"
    );
    assert!(
        y_after_y_drag > -0.5 && y_after_y_drag <= 2.0,
        "dragging Y changed Y within bounds: {y_after_y_drag}"
    );
}

fn pixel_for_seed(seed: u64) -> Pixel {
    Pixel([
        (seed & 0xff) as u8,
        ((seed >> 8) & 0xff) as u8,
        ((seed >> 16) & 0xff) as u8,
        255,
    ])
}

struct Seeded {
    descriptor: OperationDescriptor,
    schema: UiSchema,
}

impl Seeded {
    fn new() -> Self {
        Self {
            descriptor: OperationDescriptor {
                id: OperationId::new("org.example.seeded"),
                label_key: "test-seeded".into(),
                kind: OperationKind::Effect,
                category_key: Some("test-category".into()),
                shortcut_action: None,
                shortcuts: DefaultShortcuts::default(),
                dialog: DialogKind::Schema,
                supports_repeat: true,
                order: 0,
            },
            schema: UiSchema {
                nodes: vec![UiNode::Control(ControlSpec {
                    key: "seed".into(),
                    label_key: "test-seed".into(),
                    enabled_if: None,
                    kind: ControlKind::Seed { default: 0 },
                })],
            },
        }
    }
}

impl Operation for Seeded {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn render_tile(
        &self,
        ctx: &OperationContext,
        params: &ParamBag,
        _: Option<&[u8]>,
        _: &TileView<'_>,
        out: &mut [Pixel],
        _: &CancelToken,
    ) -> io::Result<()> {
        assert_eq!(params.get("seed"), Some(ParamValue::Seed(ctx.seed)));
        out.fill(pixel_for_seed(ctx.seed));
        Ok(())
    }
}

struct SeededProvider;

impl OperationProvider for SeededProvider {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        vec![Arc::new(Seeded::new())]
    }
}

#[test]
fn seed_control_draws_on_open_reseeds_and_stores_seed_for_repeat() {
    let drawn: std::collections::BTreeSet<u64> =
        (0..8).map(|_| crate::operation_ui::draw_seed()).collect();
    assert!(
        drawn.len() > 1,
        "draw_seed should vary across calls: {drawn:?}"
    );

    let mut driver = driver_with(&SeededProvider);
    let ctx = driver.ctx.clone();
    driver
        .app
        .run_operation(&ctx, &OperationId::new("org.example.seeded"));
    wait_for_preview(&mut driver);
    let output = driver.step();

    let Some(ParamValue::Seed(initial_seed)) = session_params(&driver).get("seed") else {
        panic!("missing initial seed");
    };
    {
        let Some(ActiveSession::Operation(session)) = &driver.app.tab().session else {
            panic!("no session");
        };
        assert_eq!(session.seed(), initial_seed);
        assert_eq!(session.context().seed, initial_seed);
    }
    assert_eq!(shown(&mut driver)[0], pixel_for_seed(initial_seed));
    assert!(
        !text_rects(&output, &initial_seed.to_string()).is_empty(),
        "initial seed {initial_seed} is shown in the dialog"
    );
    assert!(!text_rects(&output, tr("reseed")).is_empty());

    click_text(&mut driver, tr("reseed"));
    wait_for_preview(&mut driver);
    let output = driver.step();
    let Some(ParamValue::Seed(reseeded)) = session_params(&driver).get("seed") else {
        panic!("missing reseeded seed");
    };
    assert_ne!(reseeded, initial_seed, "Reseed must change the seed");
    {
        let Some(ActiveSession::Operation(session)) = &driver.app.tab().session else {
            panic!("no session");
        };
        assert_eq!(session.seed(), reseeded);
        assert_eq!(session.context().seed, reseeded);
    }
    assert_eq!(shown(&mut driver)[0], pixel_for_seed(reseeded));
    assert!(
        !text_rects(&output, &reseeded.to_string()).is_empty(),
        "reseeded value {reseeded} is shown in the dialog"
    );

    click_text(&mut driver, tr("ok"));
    driver.step();
    assert!(driver.app.tab().session.is_none());
    assert_eq!(first_pixel(&driver), pixel_for_seed(reseeded));
    let last = driver.app.last_operation.clone().expect("remembered");
    assert_eq!(last.seed, reseeded);
    assert_eq!(last.params.get("seed"), Some(ParamValue::Seed(reseeded)));

    driver.app.tab_mut().editor.undo().expect("undo");
    assert_eq!(first_pixel(&driver), Pixel([40, 80, 120, 255]));
    driver.send_key(egui::Key::F, ctrl());
    assert!(driver.app.tab().session.is_none());
    assert_eq!(first_pixel(&driver), pixel_for_seed(reseeded));
    assert_eq!(
        driver.app.last_operation.as_ref().map(|last| last.seed),
        Some(reseeded)
    );
}

#[test]
fn history_panel_keeps_entry_label_and_icon_after_registry_swap() {
    let mut driver = TestDriver::new(gray_document());
    assert!(
        driver
            .app
            .rebuild_operations(&[(&TestProvider, Origin::External)])
            .is_empty()
    );
    driver.step();

    let ctx = driver.ctx.clone();
    driver
        .app
        .run_operation(&ctx, &OperationId::new("org.example.tint"));
    wait_for_preview(&mut driver);
    click_text(&mut driver, tr("ok"));
    driver.step();

    driver.app.dock.show(DockMode::History);
    let output_before = driver.step();
    let rows_before =
        crate::panels::history::history_rows(&driver.app.tab().editor, &driver.app.plugin_texts);
    assert_eq!(rows_before.len(), 2);
    assert_eq!(
        rows_before[1].glyph,
        crate::panels::history::HistoryGlyph::Action(crate::tool_icons::ActionIcon::Sparkle)
    );
    assert!(!text_rects(&output_before, "1. test-tint").is_empty());

    assert!(driver.app.rebuild_operations(&[]).is_empty());
    let output_after = driver.step();
    assert!(driver.app.operations.get("org.example.tint").is_none());
    assert_eq!(
        crate::panels::history::history_rows(&driver.app.tab().editor, &driver.app.plugin_texts),
        rows_before
    );
    assert!(!text_rects(&output_after, "1. test-tint").is_empty());
}

#[test]
fn registry_swap_happens_between_frames_and_keeps_open_dialog_working() {
    let mut driver = TestDriver::new(gray_document());
    assert!(
        driver
            .app
            .rebuild_operations(&[(&TestProvider, Origin::External)])
            .is_empty()
    );
    driver.step();

    driver.app.tab_mut().editor.add_layer().expect("layer");
    driver.app.tab_mut().editor.selected = 0;

    click_text(&mut driver, tr("effects"));
    let effects_before = driver.step();
    assert!(!text_rects(&effects_before, "test-category").is_empty());
    driver.press_key(egui::Key::Escape);
    driver.step();

    let ctx = driver.ctx.clone();
    driver
        .app
        .run_operation(&ctx, &OperationId::new("org.example.tint"));
    wait_for_preview(&mut driver);

    assert!(driver.app.rebuild_operations(&[]).is_empty());
    assert!(
        driver.app.operations.get("org.example.tint").is_some(),
        "registry swap must wait until the start of the next frame"
    );

    driver.step();
    assert!(
        driver.app.operations.get("org.example.tint").is_none(),
        "next frame swaps in the rebuilt registry"
    );
    assert_eq!(driver.app.tab().editor.document.layer_count(), 2);
    assert_eq!(
        driver.app.tab().editor.history().collect::<Vec<_>>(),
        ["add-layer"]
    );

    let Some(ActiveSession::Operation(session)) = &mut driver.app.tab_mut().session else {
        panic!("open dialog session must survive the registry swap");
    };
    session.params.set("amount", ParamValue::Float(1.0));
    session.start_render(&ctx);
    wait_for_preview(&mut driver);
    let Some(ActiveSession::Operation(session)) = &driver.app.tab().session else {
        panic!("no operation session");
    };
    assert_eq!(
        session.region((64, 48), ((0, 0), (0, 0))).unwrap(),
        [Pixel([255, 80, 120, 255])]
    );

    click_text(&mut driver, tr("ok"));
    driver.step();
    assert!(driver.app.tab().session.is_none());
    assert_eq!(first_pixel(&driver), Pixel([255, 80, 120, 255]));
    assert_eq!(
        driver
            .app
            .tab()
            .editor
            .history_entries()
            .cloned()
            .collect::<Vec<_>>(),
        [
            crate::editor::HistoryLabel::new("add-layer"),
            crate::editor::HistoryLabel::for_operation(
                "org.example.tint",
                "test-tint",
                OperationKind::Effect,
            ),
        ]
    );

    click_text(&mut driver, tr("effects"));
    let effects_after = driver.step();
    assert!(text_rects(&effects_after, "test-category").is_empty());
}

#[test]
fn plugin_choice_history_and_shortcuts_resolve_package_translations() {
    use std::collections::BTreeMap;

    struct ChoiceEffect(OperationDescriptor, UiSchema);

    impl Operation for ChoiceEffect {
        fn descriptor(&self) -> &OperationDescriptor {
            &self.0
        }

        fn schema(&self) -> &UiSchema {
            &self.1
        }

        fn render_tile(
            &self,
            _: &OperationContext,
            _: &ParamBag,
            _: Option<&[u8]>,
            _: &TileView<'_>,
            out: &mut [Pixel],
            _: &CancelToken,
        ) -> io::Result<()> {
            out.fill(Pixel([42, 84, 126, 255]));
            Ok(())
        }
    }

    struct ChoiceProvider;

    impl OperationProvider for ChoiceProvider {
        fn entries(&self) -> Vec<Arc<dyn Operation>> {
            vec![Arc::new(ChoiceEffect(
                OperationDescriptor {
                    id: OperationId::new("org.example.choice/apply"),
                    label_key: "menu.choice_fx".into(),
                    kind: OperationKind::Effect,
                    category_key: Some("blurs".into()),
                    shortcut_action: Some("plugin.test_choice".into()),
                    shortcuts: DefaultShortcuts {
                        paint_net: vec!["Ctrl+Alt+Shift+Q".into()],
                        adobe: vec![],
                    },
                    dialog: DialogKind::Schema,
                    supports_repeat: true,
                    order: 100,
                },
                UiSchema {
                    nodes: vec![UiNode::Control(ControlSpec {
                        key: "mode".into(),
                        label_key: "param.mode".into(),
                        enabled_if: None,
                        kind: ControlKind::Choice {
                            option_keys: vec!["option.fast".into(), "option.best".into()],
                            default: 0,
                        },
                    })],
                },
            ))]
        }
    }

    let mut driver = TestDriver::new(gray_document());
    let mut en = BTreeMap::new();
    en.insert("menu.choice_fx".to_owned(), "Choice Effect".to_owned());
    en.insert("param.mode".to_owned(), "Quality Mode".to_owned());
    en.insert("option.fast".to_owned(), "Fast Mode".to_owned());
    en.insert("option.best".to_owned(), "Best Mode".to_owned());
    let mut catalogs = BTreeMap::new();
    catalogs.insert("en-us".to_owned(), en);
    driver
        .app
        .plugin_texts
        .insert("org.example.choice".to_owned(), catalogs);

    assert!(
        driver
            .app
            .rebuild_operations(&[(&ChoiceProvider, Origin::External)])
            .is_empty()
    );
    driver.step();

    // Late plugin shortcut must be registered automatically on registry swap.
    assert_eq!(
        driver
            .app
            .shortcuts
            .operation_hint(&OperationId::new("org.example.choice/apply")),
        "Ctrl+Alt+Shift+Q"
    );

    // Open dialog: Choice option must display translated text, not raw option.* key.
    let ctx = driver.ctx.clone();
    driver
        .app
        .run_operation(&ctx, &OperationId::new("org.example.choice/apply"));
    wait_for_preview(&mut driver);
    let dialog_output = driver.step();
    assert!(
        !text_rects(&dialog_output, "Fast Mode").is_empty(),
        "Choice control must render package translation 'Fast Mode'"
    );
    assert!(
        text_rects(&dialog_output, "option.fast").is_empty(),
        "Choice control must not leak raw key 'option.fast'"
    );

    // Commit and inspect history rows: must render '1. Choice Effect', not '1. menu.choice_fx'.
    click_text(&mut driver, tr("ok"));
    driver.step();
    let rows =
        crate::panels::history::history_rows(&driver.app.tab().editor, &driver.app.plugin_texts);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].text, "1. Choice Effect");

    // Shortcuts dialog must render 'Choice Effect', not 'menu.choice_fx'.
    // Scroll the bindings table to the bottom where operation actions appear.
    driver.app.shortcut_dialog = Some(driver.app.shortcuts.dialog());
    driver.step();
    let first_shortcuts = driver.step();
    let table_pos = text_rects(&first_shortcuts, tr("pencil"))[0].center();
    driver.run(
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(table_pos)],
    );
    for _ in 0..5 {
        driver.run(
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(table_pos),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -2000.0),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    let shortcuts_output = driver.step();
    assert!(
        !text_rects(&shortcuts_output, "Choice Effect").is_empty(),
        "Shortcuts dialog must render translated plugin label 'Choice Effect'"
    );
    assert!(
        text_rects(&shortcuts_output, "menu.choice_fx").is_empty(),
        "Shortcuts dialog must not leak raw key 'menu.choice_fx'"
    );

    // Conflict validation must report translated plugin label ('Choice Effect'), not raw key.
    let mut conflicting = driver.app.shortcuts.dialog();
    conflicting.set_active_binding("plugin.test_choice", vec!["Ctrl+S".to_owned()]);
    let err = driver
        .app
        .shortcuts
        .save_dialog_with_texts(&conflicting, &driver.app.plugin_texts)
        .expect_err("conflicting shortcut must fail");
    assert!(
        err.contains("Choice Effect") && !err.contains("menu.choice_fx"),
        "conflict message must translate plugin label: {err}"
    );
    driver.app.shortcut_dialog = None;

    // An already-open Shortcuts dialog must merge late-registered plugin actions so
    // saving does not wipe them.
    let mut late_driver = TestDriver::new(gray_document());
    late_driver.step();
    late_driver.app.shortcut_dialog = Some(late_driver.app.shortcuts.dialog());
    assert!(
        late_driver
            .app
            .rebuild_operations(&[(&ChoiceProvider, Origin::External)])
            .is_empty()
    );
    late_driver.step();
    assert!(
        late_driver
            .app
            .shortcut_dialog
            .as_ref()
            .expect("dialog open")
            .has_operation("plugin.test_choice"),
        "open ShortcutDialog draft must receive late-registered plugin actions"
    );
}

#[test]
fn curves_native_session_previews_commits_cancels_and_repeats() {
    let mut driver = TestDriver::new(gray_document());
    let original = first_pixel(&driver);
    driver.send_key(egui::Key::M, ctrl_shift());
    let output = driver.step();
    assert!(!text_rects(&output, tr("curves-mode")).is_empty());
    wait_for_preview(&mut driver);
    let curve = openpaintr_engine::operations::CurvePoints::new(&[(0, 255), (255, 0)])
        .expect("invert curve");
    let Some(ActiveSession::Operation(session)) = &mut driver.app.tab_mut().session else {
        panic!("no Curves session");
    };
    session.params.set("luminosity", ParamValue::Curve(curve));
    let ctx = driver.ctx.clone();
    session.start_render(&ctx);
    wait_for_preview(&mut driver);
    click_text(&mut driver, tr("ok"));
    driver.step();
    assert!(driver.app.tab().session.is_none());
    assert_ne!(first_pixel(&driver), original);
    assert_eq!(
        driver.app.tab().editor.history().collect::<Vec<_>>(),
        ["curves"]
    );
    let committed = first_pixel(&driver);
    driver.send_key(egui::Key::F, ctrl());
    assert_ne!(first_pixel(&driver), committed);
    assert_eq!(first_pixel(&driver), original);
    assert_eq!(
        driver.app.tab().editor.history().collect::<Vec<_>>(),
        ["curves", "curves"]
    );
    assert_eq!(first_pixel(&driver), original);

    let mut cancel_driver = TestDriver::new(gray_document());
    let before_cancel = first_pixel(&cancel_driver);
    cancel_driver.send_key(egui::Key::M, ctrl_shift());
    wait_for_preview(&mut cancel_driver);
    click_text(&mut cancel_driver, tr("cancel"));
    cancel_driver.step();
    assert!(cancel_driver.app.tab().session.is_none());
    assert_eq!(first_pixel(&cancel_driver), before_cancel);
    assert_eq!(cancel_driver.app.tab().editor.history().count(), 0);
}
