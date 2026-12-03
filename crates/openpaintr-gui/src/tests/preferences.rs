//! The Preferences dialog, opened from the title bar's gear in place of the
//! Settings menu, applies its sections together with OK.

use super::driver::{TestDriver, text_rects};
use super::*;
use crate::app_settings::AaMode;
use crate::renderer::RendererChoice;
use crate::shortcuts::Command;

fn click_text(driver: &mut TestDriver, text: &str) {
    let output = driver.step();
    let rect = *text_rects(&output, text)
        .first()
        .unwrap_or_else(|| panic!("{text} is not shown"));
    driver.click(rect.center(), PointerButton::Primary, egui::Modifiers::NONE);
    driver.step();
}

fn open(driver: &mut TestDriver) {
    driver
        .app
        .execute_command(&driver.ctx, Command::Preferences);
    driver.step();
}

#[test]
fn the_menu_bar_has_no_settings_menu() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(8, 6)?);
    let output = driver.step();
    assert!(!text_rects(&output, tr("file")).is_empty());
    assert!(text_rects(&output, tr("settings")).is_empty());
    Ok(())
}

#[test]
fn ok_applies_what_the_sections_changed() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(8, 6)?);
    driver.step();
    let before = driver.app.settings.antialiasing;
    let other = AaMode::ALL
        .into_iter()
        .find(|mode| *mode != before)
        .expect("two modes");
    open(&mut driver);
    for section in [
        "preferences-general",
        "preferences-appearance",
        "preferences-performance",
        "preferences-shortcuts",
        "preferences-canvas",
    ] {
        click_text(&mut driver, tr(section));
    }
    click_text(&mut driver, tr(other.label_key()));
    // Nothing changes before OK.
    assert_eq!(driver.app.settings.antialiasing, before);
    click_text(&mut driver, tr("ok"));
    assert_eq!(driver.app.settings.antialiasing, other);
    assert!(driver.app.preferences.is_none());
    Ok(())
}

#[test]
fn the_performance_section_chooses_the_renderer_for_the_next_start() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(8, 6)?);
    driver.step();
    assert_eq!(driver.app.settings.renderer, RendererChoice::Automatic);
    let started_with = driver.app.renderer.clone();
    open(&mut driver);
    click_text(&mut driver, tr("preferences-performance"));
    let output = driver.step();
    for choice in RendererChoice::ALL {
        assert!(!text_rects(&output, tr(choice.label_key())).is_empty());
    }
    // The section fits above the dialog's buttons.
    let hint = text_rects(&output, tr("renderer-restart"))[0];
    let ok = *text_rects(&output, tr("ok")).last().expect("an OK button");
    assert!(hint.bottom() < ok.top() - 8.0, "{hint:?} reaches {ok:?}");
    click_text(&mut driver, tr(RendererChoice::OpenGl.label_key()));
    click_text(&mut driver, tr("ok"));
    assert_eq!(driver.app.settings.renderer, RendererChoice::OpenGl);
    // The window keeps the renderer it started with.
    assert_eq!(driver.app.renderer, started_with);
    Ok(())
}

#[test]
fn cancel_and_escape_keep_the_settings() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(8, 6)?);
    driver.step();
    let before = driver.app.settings;
    for leave in [Some("cancel"), None] {
        open(&mut driver);
        click_text(&mut driver, tr("preferences-appearance"));
        let theme = if before.theme == Theme::Dark {
            "light"
        } else {
            "dark"
        };
        click_text(&mut driver, tr(theme));
        match leave {
            Some(key) => click_text(&mut driver, tr(key)),
            None => {
                driver.press_key(egui::Key::Escape);
                driver.step();
            }
        }
        assert!(driver.app.preferences.is_none());
        assert_eq!(driver.app.settings, before);
    }
    Ok(())
}

#[test]
fn the_shortcuts_section_opens_the_shortcut_editor() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(8, 6)?);
    driver.step();
    open(&mut driver);
    click_text(&mut driver, tr("preferences-shortcuts"));
    click_text(&mut driver, tr("configure-shortcuts"));
    assert!(driver.app.preferences.is_none());
    assert!(driver.app.shortcut_dialog.is_some());
    Ok(())
}

#[test]
fn every_dialog_moves_with_its_header_and_its_cross_closes_it() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(8, 6)?);
    driver.step();
    for (open_dialog, title) in [
        (Command::Preferences, "preferences"),
        (Command::New, "new-image"),
    ] {
        driver.app.execute_command(&driver.ctx, open_dialog);
        // Until the dialog has taken its width.
        for _ in 0..3 {
            driver.step();
        }
        let output = driver.step();
        let header = text_rects(&output, tr(title))[0];
        let button = |output: &egui::FullOutput| {
            *text_rects(output, tr("cancel"))
                .last()
                .expect("a Cancel button")
        };
        let before = button(&output);
        let from = header.right_center() + vec2(24.0, 0.0);
        // The header keeps the ordinary pointer, as a window's title bar does.
        let hovered = driver.run(egui::Modifiers::NONE, vec![egui::Event::PointerMoved(from)]);
        assert_eq!(
            hovered.platform_output.cursor_icon,
            egui::CursorIcon::Default,
            "{title}: the pointer over the header"
        );
        super::driver::drag_slowly(&mut driver, from, from + vec2(150.0, -60.0));
        let output = driver.step();
        let moved = button(&output);
        assert!(
            (moved.center() - before.center() - vec2(150.0, -60.0)).length() < 3.0,
            "{title}: {before:?} -> {moved:?}"
        );
        // The cross at the header's right end closes it, as Cancel does.
        let header = text_rects(&output, tr(title))[0];
        let right = text_rects(&output, tr("ok"))
            .last()
            .or(text_rects(&output, tr("create")).last())
            .copied()
            .expect("the main button");
        // The main button is 84 px wide at the right end, and the cross is
        // 28 px wide at the right end of the header.
        driver.click(
            egui::pos2(right.center().x + 42.0 - 14.0, header.center().y),
            PointerButton::Primary,
            egui::Modifiers::NONE,
        );
        driver.step();
        assert!(!driver.app.has_modal_open(), "{title} closed");
    }
    Ok(())
}

#[test]
fn the_canvas_section_chooses_what_pasting_a_larger_image_does() -> io::Result<()> {
    use crate::app_settings::PasteResizeBehavior;
    let mut driver = TestDriver::new(Document::new(8, 6)?);
    driver.step();
    assert_eq!(driver.app.settings.paste_resize, PasteResizeBehavior::Ask);
    open(&mut driver);
    click_text(&mut driver, tr("preferences-canvas"));
    let output = driver.step();
    assert!(!text_rects(&output, tr("paste-larger-image")).is_empty());
    // The section fits above the dialog's buttons.
    let last = *text_rects(&output, tr(PasteResizeBehavior::Keep.label_key()))
        .last()
        .expect("the last choice");
    let ok = *text_rects(&output, tr("ok")).last().expect("an OK button");
    assert!(last.bottom() < ok.top() - 8.0, "{last:?} reaches {ok:?}");
    click_text(&mut driver, tr(PasteResizeBehavior::Expand.label_key()));
    assert_eq!(driver.app.settings.paste_resize, PasteResizeBehavior::Ask);
    click_text(&mut driver, tr("ok"));
    assert_eq!(
        driver.app.settings.paste_resize,
        PasteResizeBehavior::Expand
    );
    Ok(())
}
