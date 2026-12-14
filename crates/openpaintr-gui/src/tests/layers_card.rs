//! The layers card in place of the Layers menu: its keys, menus, and renaming.

use super::*;
use crate::panels::layers::LAYER_RENAME_ID;

/// Three layers, the middle one selected, drawn once.
fn three_layers() -> io::Result<TestDriver> {
    let mut doc = new_document(32, 24)?;
    doc.add_layer("Middle")?;
    doc.add_layer("Top")?;
    let mut drv = TestDriver::with_screen(doc, 1120.0, 760.0);
    drv.step();
    drv.app.tab_mut().editor.selected = 1;
    drv.step();
    Ok(drv)
}

fn press(drv: &mut TestDriver, key: egui::Key, modifiers: egui::Modifiers) {
    for pressed in [true, false] {
        drv.run(
            modifiers,
            vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            }],
        );
    }
}

fn type_text(drv: &mut TestDriver, text: &str) {
    drv.run(
        egui::Modifiers::NONE,
        vec![egui::Event::Text(text.to_owned())],
    );
}

/// Where the frame drew `text` inside the layers card.
fn in_card(drv: &mut TestDriver, text: &str) -> Rect {
    let output = drv.step();
    let card = drv
        .ctx
        .read_response(egui::Id::new(LAYERS_ID))
        .expect("layers card")
        .rect;
    driver::text_rects(&output, text)
        .into_iter()
        .find(|rect| card.contains_rect(*rect))
        .unwrap_or_else(|| panic!("{text} in the layers card"))
}

fn focus_card(drv: &mut TestDriver) {
    let card = drv
        .ctx
        .read_response(egui::Id::new(LAYERS_ID))
        .expect("layers card")
        .rect;
    drv.click(
        card.left_top() + vec2(12.0, 12.0),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert!(drv.app.layers_clicked);
}

fn names(drv: &TestDriver) -> Vec<String> {
    let document = &drv.app.tab().editor.document;
    (0..document.layer_count())
        .map(|layer| document.layer_name(layer).unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn the_menu_bar_has_no_layers_menu_and_image_has_layer_geometry() -> io::Result<()> {
    let mut drv = three_layers()?;
    let output = drv.step();
    let image = driver::text_rects(&output, tr("image"))[0];
    assert!(
        driver::text_rects(&output, tr("layers"))
            .iter()
            .all(|rect| rect.top() > image.bottom() + 20.0),
        "a Layers menu is still in the menu bar"
    );
    drv.click(
        image.center(),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    let output = drv.step();
    let layer = driver::text_rects(&output, tr("layer"))
        .into_iter()
        .next()
        .expect("Image → Layer");
    drv.run(
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(layer.center())],
    );
    for _ in 0..3 {
        drv.step();
    }
    let output = drv.step();
    let flip = driver::text_rects(&output, Command::FlipLayerX.label())
        .into_iter()
        .next()
        .expect("Image → Layer → Flip");
    drv.click(flip.center(), PointerButton::Primary, egui::Modifiers::NONE);
    assert_eq!(
        drv.app.tab().editor.history().last(),
        Some("flip-horizontal")
    );
    Ok(())
}

#[test]
fn global_shortcuts_work_while_the_card_has_focus() -> io::Result<()> {
    let mut drv = three_layers()?;
    focus_card(&mut drv);
    press(&mut drv, egui::Key::Insert, egui::Modifiers::NONE);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 4);
    press(&mut drv, egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 3);
    assert!(drv.app.layers_clicked);
    Ok(())
}

#[test]
fn the_card_keys_select_move_and_toggle_layers() -> io::Result<()> {
    let mut drv = three_layers()?;
    press(&mut drv, egui::Key::F7, egui::Modifiers::NONE);
    assert!(drv.app.layers_clicked);
    let none = egui::Modifiers::NONE;
    press(&mut drv, egui::Key::ArrowUp, none);
    assert_eq!(drv.app.tab().editor.selected, 2);
    press(&mut drv, egui::Key::End, none);
    assert_eq!(drv.app.tab().editor.selected, 0);
    press(&mut drv, egui::Key::ArrowDown, none);
    assert_eq!(drv.app.tab().editor.selected, 0);
    press(&mut drv, egui::Key::Home, none);
    assert_eq!(drv.app.tab().editor.selected, 2);
    press(&mut drv, egui::Key::ArrowDown, egui::Modifiers::CTRL);
    assert_eq!(names(&drv), ["Background", "Top", "Middle"]);
    press(
        &mut drv,
        egui::Key::ArrowDown,
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
    );
    assert_eq!(names(&drv), ["Top", "Background", "Middle"]);
    press(
        &mut drv,
        egui::Key::ArrowUp,
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
    );
    assert_eq!(names(&drv), ["Background", "Middle", "Top"]);
    press(&mut drv, egui::Key::Space, none);
    assert_eq!(
        drv.app
            .tab()
            .editor
            .document
            .layer_properties(2)
            .map(|p| p.visible),
        Some(false)
    );
    press(&mut drv, egui::Key::Enter, none);
    assert_eq!(
        drv.app.layer_dialog.as_ref().map(|dialog| dialog.layer),
        Some(2)
    );
    drv.app.layer_dialog = None;
    drv.step();

    // Escape gives the keyboard back to the canvas, where Delete erases.
    press(&mut drv, egui::Key::Escape, none);
    assert!(!drv.app.layers_clicked);
    press(&mut drv, egui::Key::ArrowUp, none);
    assert_eq!(drv.app.tab().editor.selected, 2);
    press(&mut drv, egui::Key::Delete, none);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 3);
    Ok(())
}

#[test]
fn ctrl_click_on_a_name_renames_the_layer_in_place() -> io::Result<()> {
    let mut drv = three_layers()?;
    let top = in_card(&mut drv, "Top");
    drv.click(top.center(), PointerButton::Primary, egui::Modifiers::CTRL);
    drv.step();
    assert_eq!(drv.app.tab().editor.selected, 2);
    assert_eq!(
        drv.ctx.memory(|memory| memory.focused()),
        Some(egui::Id::new(LAYER_RENAME_ID))
    );
    // The whole name is selected, so typing replaces it.
    type_text(&mut drv, "Sky");
    press(&mut drv, egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(names(&drv), ["Background", "Middle", "Sky"]);
    assert_eq!(
        drv.app.tab().editor.history().collect::<Vec<_>>(),
        ["rename-layer"]
    );
    assert!(drv.app.layers_clicked);
    assert!(drv.app.tab_mut().editor.undo()?);
    assert_eq!(names(&drv), ["Background", "Middle", "Top"]);

    // F2 renames from the keyboard; Escape keeps the name.
    drv.step();
    press(&mut drv, egui::Key::F2, egui::Modifiers::NONE);
    drv.step();
    type_text(&mut drv, "Ignored");
    press(&mut drv, egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(names(&drv), ["Background", "Middle", "Top"]);
    assert!(drv.app.layer_card.rename.is_none());

    // An empty name is not kept.
    press(&mut drv, egui::Key::F2, egui::Modifiers::NONE);
    drv.step();
    press(&mut drv, egui::Key::Backspace, egui::Modifiers::NONE);
    press(&mut drv, egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(names(&drv), ["Background", "Middle", "Top"]);
    assert_eq!(drv.app.tab().editor.history().count(), 0);
    Ok(())
}

#[test]
fn a_right_click_opens_every_layer_command() -> io::Result<()> {
    let mut drv = three_layers()?;
    let background = in_card(&mut drv, "Background");
    drv.click(
        background.center(),
        PointerButton::Secondary,
        egui::Modifiers::NONE,
    );
    assert_eq!(drv.app.tab().editor.selected, 0);
    let output = drv.step();
    for command in [
        Command::AddLayer,
        Command::DeleteLayer,
        Command::DuplicateLayer,
        Command::MergeLayerDown,
        Command::ImportLayer,
        Command::RenameLayer,
        Command::ToggleLayer,
        Command::LayerProperties,
        Command::MoveLayerTop,
        Command::MoveLayerUp,
        Command::MoveLayerDown,
        Command::MoveLayerBottom,
        Command::GoTopLayer,
        Command::GoUpLayer,
        Command::GoDownLayer,
        Command::GoBottomLayer,
    ] {
        assert!(
            !driver::text_rects(&output, command.label()).is_empty(),
            "{command:?} is missing from the layer menu"
        );
    }
    assert!(!driver::text_rects(&output, tr("layer-geometry")).is_empty());
    let duplicate = driver::text_rects(&output, Command::DuplicateLayer.label())[0];
    drv.click(
        duplicate.center(),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(
        names(&drv),
        ["Background", "Background (copy)", "Middle", "Top"]
    );
    drv.step();
    assert!(!egui::Popup::is_any_open(&drv.ctx));

    // Shift+F10 opens the same menu from the keyboard.
    focus_card(&mut drv);
    press(&mut drv, egui::Key::F10, egui::Modifiers::SHIFT);
    let output = drv.step();
    assert!(!driver::text_rects(&output, Command::RenameLayer.label()).is_empty());
    Ok(())
}

#[test]
fn the_card_keeps_its_buttons_inside_the_panel() -> io::Result<()> {
    let mut drv = three_layers()?;
    focus_card(&mut drv);
    let output = drv.step();
    let card = drv
        .ctx
        .read_response(egui::Id::new(LAYERS_ID))
        .expect("layers card")
        .rect;
    let keyboard = driver::text_rects(&output, tr("layers-keyboard"));
    assert_eq!(keyboard.len(), 1);
    assert!(card.contains_rect(keyboard[0]));
    let title = driver::text_rects(&output, tr("layers"))
        .into_iter()
        .find(|rect| card.contains_rect(*rect))
        .expect("card title");
    assert!(title.right() < keyboard[0].left());
    Ok(())
}

/// The card's rectangle on screen.
fn card_rect(drv: &TestDriver) -> Rect {
    drv.ctx
        .read_response(egui::Id::new(LAYERS_ID))
        .expect("layers card")
        .rect
}

#[test]
fn the_header_and_bar_buttons_open_the_layer_menus() -> io::Result<()> {
    let mut drv = three_layers()?;
    let card = card_rect(&drv);
    // The ⋯ button is the header's third from the right, after the close
    // and pin buttons.
    drv.click(
        card.right_top() + vec2(-56.0, 15.0),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    let output = drv.step();
    let import = driver::text_rects(&output, Command::ImportLayer.label());
    assert_eq!(import.len(), 1, "the ⋯ menu did not open");
    // A click outside, on the status bar, closes it.
    drv.click(
        pos2(card.left() - 300.0, drv.screen.bottom() - 4.0),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    drv.step();
    assert!(!egui::Popup::is_any_open(&drv.ctx));

    // The geometry button sits left of the properties button in the bar.
    drv.click(
        card.right_bottom() + vec2(-48.0, -21.0),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    let output = drv.step();
    let flip = driver::text_rects(&output, Command::FlipLayerY.label());
    assert_eq!(flip.len(), 1, "the geometry menu did not open");
    drv.click(
        flip[0].center(),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    assert_eq!(drv.app.tab().editor.history().last(), Some("flip-vertical"));
    Ok(())
}

#[test]
fn the_keyboard_menu_runs_commands_with_arrows_and_enter() -> io::Result<()> {
    let mut drv = three_layers()?;
    let none = egui::Modifiers::NONE;
    press(&mut drv, egui::Key::F7, none);
    press(&mut drv, egui::Key::F10, egui::Modifiers::SHIFT);
    drv.step();
    press(&mut drv, egui::Key::Enter, none);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 4);
    drv.step();

    press(&mut drv, egui::Key::F7, none);
    press(&mut drv, egui::Key::F10, egui::Modifiers::SHIFT);
    drv.step();
    press(&mut drv, egui::Key::ArrowDown, none);
    drv.step();
    press(&mut drv, egui::Key::Enter, none);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 3);
    Ok(())
}

#[test]
fn a_session_started_from_the_card_takes_the_keyboard_back() -> io::Result<()> {
    let mut drv = three_layers()?;
    focus_card(&mut drv);
    press(
        &mut drv,
        egui::Key::Z,
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
    );
    assert!(drv.app.has_active_session());
    drv.step();
    assert!(!drv.app.layers_clicked);
    press(&mut drv, egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!drv.app.has_active_session());
    Ok(())
}

#[test]
fn layer_row_gestures_keep_the_plain_click_and_do_not_overlap() {
    use crate::shortcuts::Base;
    use std::collections::BTreeMap;
    let mut values = BTreeMap::new();
    mouse_shortcuts::add_missing(&mut values, Base::PaintNet);
    assert!(mouse_shortcuts::MouseBindings::compile(&values).is_ok());
    let mut plain = values.clone();
    plain.insert(MouseAction::LayerMenu.id().into(), vec!["Left".into()]);
    assert!(mouse_shortcuts::MouseBindings::compile(&plain).is_err());
    let mut overlap = values;
    overlap.insert(MouseAction::LayerMenu.id().into(), vec!["Ctrl+Left".into()]);
    assert!(mouse_shortcuts::MouseBindings::compile(&overlap).is_err());
}

#[test]
fn enter_confirms_modal_opened_from_focused_layers_card() -> io::Result<()> {
    let mut drv = three_layers()?;
    let none = egui::Modifiers::NONE;
    press(&mut drv, egui::Key::F7, none);
    assert!(drv.app.layers_clicked);
    press(&mut drv, egui::Key::Enter, none);
    assert!(
        drv.app.layer_dialog.is_some(),
        "Enter on focused layers card must open Layer Properties"
    );
    // One frame arms the modal footer while LAYERS_ID still holds focus.
    drv.step();
    assert!(drv.app.layer_dialog.is_some());
    press(&mut drv, egui::Key::Enter, none);
    assert!(
        drv.app.layer_dialog.is_none(),
        "Enter must confirm Layer Properties even while LAYERS_ID retains focus"
    );
    Ok(())
}
