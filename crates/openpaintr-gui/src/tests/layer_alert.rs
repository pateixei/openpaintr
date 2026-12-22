//! Saving a layered document in a format that cannot keep its layers warns
//! first, and offers the Paint.NET file that keeps them.

use crate::file_actions::{SaveOutcome, needs_layer_alert};
use crate::workspace::CloseScope;

use super::*;

/// An opaque one-layer picture.
fn photo() -> io::Result<Document> {
    let mut document = Document::new(16, 10)?;
    document.fill_layer(0, Pixel([200, 120, 40, 255]))?;
    Ok(document)
}

/// A driver on a two-layer document.
fn layered_driver() -> io::Result<TestDriver> {
    let mut driver = TestDriver::new(Document::new(16, 10)?);
    driver.step();
    driver.app.tab_mut().editor.add_layer()?;
    driver.step();
    Ok(driver)
}

/// The pixels of the active document, to see whether one was left as it was.
fn pixels(driver: &TestDriver) -> io::Result<Vec<Pixel>> {
    driver.app.tab().editor.document.composite()
}

fn unsaved(driver: &TestDriver) -> bool {
    driver.app.tab().editor.has_unsaved_edits()
}

fn message(driver: &TestDriver) -> &str {
    driver.app.notice.as_ref().map_or("", |notice| &notice.0)
}

/// The save options of `path` in `id`, for the active document of `driver`.
fn options_for(
    driver: &TestDriver,
    path: &Path,
    id: &str,
    policy: WritePolicy,
) -> SaveOptionsDialog {
    let mut dialog = save_dialog(
        path.into(),
        built_in(id),
        policy,
        &driver.app.tab().editor.document,
        &driver.ctx,
    );
    dialog.for_document = true;
    dialog.tab = driver.app.active_tab;
    dialog
}

/// Presses the footer button holding `label`, the rightmost one when a dialog
/// behind it draws one too. Returns whether there was one.
fn press(driver: &mut TestDriver, label: &str) -> bool {
    // A dialog draws its contents from its second frame on.
    let mut rects = Vec::new();
    for _ in 0..4 {
        rects = text_rects(&driver.step(), tr(label));
        if !rects.is_empty() {
            break;
        }
    }
    let Some(rect) = rects.iter().max_by(|a, b| {
        a.right()
            .partial_cmp(&b.right())
            .unwrap_or(std::cmp::Ordering::Equal)
    }) else {
        return false;
    };
    driver.click(rect.center(), PointerButton::Primary, egui::Modifiers::NONE);
    true
}

#[test]
fn only_a_layered_document_saved_in_a_flat_format_asks() -> io::Result<()> {
    let registry = Registry::builtin();
    let png = registry.shared("openpaintr.png").expect("built in");
    let pdn = registry.shared("openpaintr.pdn").expect("built in");
    let layered = layered_driver()?.app.tab().editor.document.snapshot()?;
    let flat = photo()?;
    assert_eq!(flat.layer_count(), 1);
    assert_eq!(layered.layer_count(), 2);
    assert!(needs_layer_alert(true, &layered, &*png), "layers, saved");
    assert!(
        !needs_layer_alert(false, &layered, &*png),
        "an export never asks"
    );
    assert!(!needs_layer_alert(true, &layered, &*pdn), "PDN keeps them");
    assert!(
        !needs_layer_alert(true, &flat, &*png),
        "one layer saves as it is"
    );
    Ok(())
}

#[test]
fn a_one_layer_document_writes_its_png_without_an_alert() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("one.png");
    let mut driver = TestDriver::new(photo()?);
    driver.step();

    let dialog = options_for(&driver, &path, "openpaintr.png", WritePolicy::CreateNew);
    assert_eq!(
        driver.app.confirm_or_alert_save_sync(&driver.ctx, dialog),
        SaveOutcome::SavedKept
    );
    assert!(driver.app.layer_alert.is_none(), "nothing to warn about");
    assert_eq!(std::fs::read(&path)?, png_format().encode(&photo()?)?);
    assert!(!unsaved(&driver));
    assert_eq!(message(&driver), tr("file-saved"));
    Ok(())
}

#[test]
fn exporting_a_layered_document_writes_its_png_and_keeps_the_document() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("copy.png");
    let mut driver = layered_driver()?;
    driver.step();
    let before = driver.app.tab().editor.document.snapshot()?;

    let mut dialog = options_for(&driver, &path, "openpaintr.png", WritePolicy::CreateNew);
    dialog.for_document = false;
    assert_eq!(
        driver.app.confirm_or_alert_save_sync(&driver.ctx, dialog),
        SaveOutcome::SavedKept
    );
    assert!(driver.app.layer_alert.is_none(), "an export is not a save");
    assert_eq!(std::fs::read(&path)?, png_format().encode(&before)?);
    assert_eq!(pixels(&driver)?, before.composite()?);
    assert_eq!(driver.app.tab().project_path, None);
    assert!(unsaved(&driver), "a copy does not save the document");
    assert_eq!(message(&driver), tr("file-exported"));
    Ok(())
}

#[test]
fn saving_a_layered_document_as_png_opens_the_alert_before_writing() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("two.png");
    let mut driver = layered_driver()?;
    driver.step();

    let dialog = options_for(&driver, &path, "openpaintr.png", WritePolicy::CreateNew);
    assert_eq!(
        driver.app.confirm_or_alert_save_sync(&driver.ctx, dialog),
        SaveOutcome::Pending
    );
    for _ in 0..3 {
        assert!(driver.app.layer_alert.is_some(), "the alert waits");
        driver.step();
    }
    assert!(!path.exists(), "nothing written yet");
    assert!(driver.app.save_dialog.is_none());
    assert!(driver.app.has_modal_open());
    assert_eq!(driver.app.tab().editor.document.layer_count(), 2);
    Ok(())
}

#[test]
fn continuing_the_alert_writes_the_flat_file_and_leaves_the_document_unsaved() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("two.png");
    let mut driver = layered_driver()?;
    driver.step();
    let prepared = driver.app.tab().editor.document.snapshot()?;
    let history = driver.app.tab().editor.undo_len();

    let dialog = options_for(&driver, &path, "openpaintr.png", WritePolicy::CreateNew);
    driver.app.confirm_or_alert_save_sync(&driver.ctx, dialog);
    assert!(press(&mut driver, tr("continue")), "the button is drawn");

    assert_eq!(std::fs::read(&path)?, png_format().encode(&prepared)?);
    assert!(driver.app.layer_alert.is_none(), "answered");
    assert_eq!(message(&driver), tr("file-saved-flat"));
    assert_eq!(
        driver.app.tab().project_path.as_deref(),
        Some(path.as_path())
    );
    assert!(unsaved(&driver), "the layers were left out");
    assert_eq!(
        driver.app.tab().editor.undo_len(),
        history,
        "the history of the document is kept"
    );
    assert!(driver.app.tab_mut().editor.undo()?, "undo still works");
    assert!(driver.app.tab_mut().editor.redo()?, "and redo");
    Ok(())
}

#[test]
fn canceling_the_alert_writes_nothing_and_keeps_the_document() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("two.png");
    let mut driver = layered_driver()?;
    driver.step();
    let dialog = options_for(&driver, &path, "openpaintr.png", WritePolicy::CreateNew);
    driver.app.confirm_or_alert_save_sync(&driver.ctx, dialog);

    assert!(press(&mut driver, tr("cancel")), "the button is drawn");
    assert!(!path.exists(), "nothing written");
    assert!(driver.app.layer_alert.is_none());
    assert!(driver.app.pending_close.is_none());
    assert_eq!(driver.app.tabs.len(), 1);
    assert!(unsaved(&driver));
    Ok(())
}

#[test]
fn canceling_the_alert_stops_the_close_that_was_waiting_for_it() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("two.png");
    let scopes = [
        (CloseScope::Single, "one tab"),
        (CloseScope::All, "every tab"),
        (CloseScope::Exit, "quitting"),
    ];
    for (scope, name) in scopes {
        let mut driver = layered_driver()?;
        driver.step();
        driver.app.begin_close_flow(&driver.ctx, scope);
        assert!(driver.app.pending_close.is_some(), "{name} asked");
        // The close's own Save button, which offers the flat format here.
        driver.app.save_dialog = Some(options_for(
            &driver,
            &path,
            "openpaintr.png",
            WritePolicy::CreateNew,
        ));
        assert!(press(&mut driver, tr("save")), "{name} the options");
        assert!(driver.app.layer_alert.is_some(), "{name} warned");
        assert!(
            driver
                .app
                .pending_close
                .as_ref()
                .is_some_and(|pending| pending.waiting_save_dialog),
            "{name} waits for the alert"
        );

        assert!(press(&mut driver, tr("cancel")), "{name} the button");
        assert!(!path.exists(), "{name} wrote nothing");
        assert!(driver.app.layer_alert.is_none(), "{name} closed the alert");
        assert!(
            driver.app.pending_close.is_none(),
            "{name} stopped the close"
        );
        assert_eq!(driver.app.tabs.len(), 1, "{name} kept the document");
        assert!(!driver.app.has_modal_open(), "{name} nothing is open");
    }
    Ok(())
}

/// Asks to close the two-layer document of `driver`, then saves it as `id`.
fn closing_to(driver: &mut TestDriver, path: &Path, id: &str) -> SaveOutcome {
    driver.app.begin_close_flow(&driver.ctx, CloseScope::Single);
    let dialog = options_for(driver, path, id, WritePolicy::CreateNew);
    driver.app.confirm_or_alert_save_sync(&driver.ctx, dialog)
}

/// Confirms the replacement of the file the save options offer, then saves.
fn confirm_and_save(driver: &mut TestDriver) {
    assert!(
        press(driver, tr("confirm-overwrite")),
        "the checkbox is drawn"
    );
    let policy = driver
        .app
        .save_dialog
        .as_ref()
        .map_or(WritePolicy::CreateNew, |dialog| dialog.write_policy);
    assert_eq!(policy, WritePolicy::ReplacementAuthorized);
    assert!(press(driver, tr("save")), "the button");
}

#[test]
fn the_alert_offers_a_pdn_file_that_answers_for_its_own_replacement() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let stem = directory.path().join("two.png");
    let pdn_path = directory.path().join("two.pdn");
    let mut driver = layered_driver()?;
    driver.step();
    let layered = driver.app.tab().editor.document.snapshot()?;
    // A file is already there under the Paint.NET name.
    let existing = pdn_format().encode(&photo()?)?;
    std::fs::write(&pdn_path, &existing)?;

    let dialog = options_for(&driver, &stem, "openpaintr.png", WritePolicy::CreateNew);
    assert_eq!(
        driver.app.confirm_or_alert_save_sync(&driver.ctx, dialog),
        SaveOutcome::Pending
    );
    assert!(press(&mut driver, tr("save-as-pdn-file")), "the button");
    assert!(driver.app.layer_alert.is_none(), "answered");
    assert_eq!(
        driver
            .app
            .save_dialog
            .as_ref()
            .map_or("", |d| d
                .path
                .file_name()
                .map_or("", |name| name.to_str().unwrap_or("")))
            .to_string()
            .as_str(),
        "two.pdn",
        "the same name, as a project file"
    );
    // The Paint.NET file asks about its own replacement.
    assert_eq!(
        driver.app.save_dialog.as_ref().map(|d| &d.write_policy),
        Some(&WritePolicy::ReplacementPending)
    );
    assert_eq!(std::fs::read(&pdn_path)?, existing, "untouched for now");

    confirm_and_save(&mut driver);
    assert!(!stem.exists(), "the flat file was never written");
    assert_eq!(std::fs::read(&pdn_path)?, pdn_format().encode(&layered)?);
    assert_eq!(
        driver.app.tab().project_path.as_deref(),
        Some(pdn_path.as_path())
    );
    assert!(!unsaved(&driver), "the document is saved");
    assert_eq!(message(&driver), tr("project-saved"));
    Ok(())
}

#[test]
fn a_saving_of_the_alert_going_on_closes_what_it_was_asked_about() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let stem = directory.path().join("two.png");
    let pdn_path = directory.path().join("two.pdn");
    let mut driver = layered_driver()?;
    driver.step();
    // A second tab, so that closing the first leaves the window something to show.
    driver
        .app
        .open_in_new_tab(Document::new(4, 4)?, "Clean".to_owned(), None);
    driver.app.switch_tab(0);
    let layered = driver.app.tab().editor.document.snapshot()?;
    std::fs::write(&pdn_path, pdn_format().encode(&photo()?)?)?;

    assert_eq!(
        closing_to(&mut driver, &stem, "openpaintr.png"),
        SaveOutcome::Pending
    );
    assert!(press(&mut driver, tr("save-as-pdn-file")), "the button");
    assert_eq!(
        driver.app.save_dialog.as_ref().map(|d| &d.write_policy),
        Some(&WritePolicy::ReplacementPending),
        "the flat file's confirmation does not carry over"
    );
    confirm_and_save(&mut driver);

    assert!(!stem.exists());
    assert_eq!(std::fs::read(&pdn_path)?, pdn_format().encode(&layered)?);
    assert!(driver.app.pending_close.is_none(), "the close went on");
    assert_eq!(driver.app.tabs.len(), 1);
    assert_eq!(driver.app.tab().name, "Clean");
    assert!(!unsaved(&driver));
    Ok(())
}
