//! Save and Save As in any format, and the protection of what a file does not
//! keep.

use crate::file_actions::{SaveAim, SaveOutcome, offered_formats, written};
use crate::workspace::CloseScope;

use super::*;

/// An opaque one-layer picture.
fn photo() -> io::Result<Document> {
    let mut document = Document::new(16, 10)?;
    document.fill_layer(0, Pixel([200, 120, 40, 255]))?;
    Ok(document)
}

/// Chooses `path` in Save As and confirms its options, as a click would.
fn save_as(driver: &mut TestDriver, path: &Path, id: &str) -> bool {
    let mut dialog = save_dialog(
        path.into(),
        built_in(id),
        crate::dialogs::initial_write_policy(path, false),
        &driver.app.tab().editor.document,
        &driver.ctx,
    );
    dialog.for_document = true;
    written(driver.app.confirm_save_sync(&driver.ctx, dialog))
}

fn paint(driver: &mut TestDriver, at: (u32, u32)) {
    let editor = &mut driver.app.tab_mut().editor;
    editor.begin_stroke(Pixel([10, 200, 90, 255]), 1);
    editor.draw_to(Some(at));
    editor.finish_stroke();
}

fn unsaved(driver: &TestDriver) -> bool {
    driver.app.tab().editor.has_unsaved_edits()
}

fn message(driver: &TestDriver) -> &str {
    driver.app.notice.as_ref().map_or("", |notice| &notice.0)
}

#[test]
fn save_as_offers_every_writable_format_with_documents_first() {
    let registry = Registry::builtin();
    let ids = |aim| -> Vec<&str> {
        offered_formats(&registry, aim)
            .iter()
            .map(|codec| codec.format().id.trim_start_matches("openpaintr."))
            .collect()
    };
    let flat = [
        "png", "jpeg", "bmp", "tga", "tiff", "gif", "webp", "dds", "jxl", "jxr",
    ];
    assert_eq!(ids(SaveAim::SaveAs)[0], "pdn");
    assert_eq!(ids(SaveAim::SaveAs)[1..], flat);
    assert_eq!(ids(SaveAim::Export), flat);
    assert_eq!(ids(SaveAim::Document), ["pdn"]);
}

#[test]
fn a_file_that_keeps_the_picture_counts_as_saved_and_save_writes_it_again() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("photo.jpg");
    let mut driver = TestDriver::new(photo()?);
    driver.step();
    paint(&mut driver, (2, 2));
    assert!(save_as(&mut driver, &path, "openpaintr.jpeg"));
    // The detail that JPEG discards does not count.
    assert!(!unsaved(&driver));
    assert_eq!(message(&driver), tr("file-saved"));
    assert_eq!(
        driver.app.tab().project_path.as_deref(),
        Some(path.as_path())
    );
    assert_eq!(driver.app.tab().name, "photo.jpg");
    let first = std::fs::read(&path)?;

    paint(&mut driver, (9, 7));
    assert_eq!(
        driver.app.save_project_sync(&driver.ctx, false),
        SaveOutcome::SavedKept,
        "saved at once"
    );
    assert!(driver.app.save_dialog.is_none());
    assert!(!unsaved(&driver));
    assert_ne!(std::fs::read(&path)?, first);
    driver.app.begin_close_flow(&driver.ctx, CloseScope::Single);
    assert!(driver.app.pending_close.is_none(), "closed without asking");
    Ok(())
}

#[test]
fn a_file_that_drops_layers_leaves_the_document_unsaved() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("two.png");
    let mut driver = TestDriver::new(photo()?);
    driver.step();
    driver.app.tab_mut().editor.add_layer()?;
    assert!(save_as(&mut driver, &path, "openpaintr.png"));
    assert!(unsaved(&driver));
    assert_eq!(message(&driver), tr("file-saved-flat"));

    // Save shows the options, with what is lost, before writing again.
    let written = std::fs::read(&path)?;
    paint(&mut driver, (3, 3));
    assert_eq!(
        driver.app.save_project_sync(&driver.ctx, false),
        SaveOutcome::Pending
    );
    let dialog = driver.app.save_dialog.take().expect("options");
    assert_eq!(dialog.write_policy, WritePolicy::ReplacementPending);
    assert!(dialog.for_document);
    assert_eq!(std::fs::read(&path)?, written);

    // Closing offers a file that keeps the layers.
    driver.app.begin_close_flow(&driver.ctx, CloseScope::Single);
    let pending = driver.app.pending_close.as_ref().expect("asked");
    assert!(pending.needs_document);
    let mut shown = Vec::new();
    for _ in 0..4 {
        shown = driver
            .step()
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect();
    }
    for key in ["close-not-kept", "save-as-document"] {
        assert!(shown.iter().any(|line| line == tr(key)), "{shown:?}");
    }
    // Saved as a document, it is clean and closes.
    driver.app.pending_close = None;
    let project = directory.path().join("two.pdn");
    assert!(save_as(&mut driver, &project, "openpaintr.pdn"));
    assert!(!unsaved(&driver));
    assert_eq!(message(&driver), tr("project-saved"));
    assert_eq!(
        driver.app.save_project_sync(&driver.ctx, false),
        SaveOutcome::SavedKept
    );
    Ok(())
}

#[test]
fn what_the_format_cannot_keep_decides_whether_the_document_is_saved() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let mut see_through = photo()?;
    see_through.set_pixel(0, 1, 1, Pixel([5, 5, 5, 90]))?;
    for (document, name, id, saved) in [
        // Transparency, which JPEG removes and GIF reduces.
        (see_through.snapshot()?, "a.jpg", "openpaintr.jpeg", false),
        (see_through.snapshot()?, "a.gif", "openpaintr.gif", false),
        (see_through.snapshot()?, "a.tif", "openpaintr.tiff", true),
        (see_through.snapshot()?, "a.bmp", "openpaintr.bmp", true),
        // Nothing to lose.
        (photo()?, "b.gif", "openpaintr.gif", true),
        (photo()?, "b.tga", "openpaintr.tga", true),
        (photo()?, "b.png", "openpaintr.png", true),
        // A resolution that the format drops.
        (
            Document::from_pixels(1, 1, vec![Pixel([1, 2, 3, 255])], Some((300.0, 300.0)))?,
            "c.tga",
            "openpaintr.tga",
            false,
        ),
    ] {
        let mut driver = TestDriver::new(document);
        driver.step();
        assert!(save_as(&mut driver, &directory.path().join(name), id));
        assert_eq!(!unsaved(&driver), saved, "{name}");
    }
    Ok(())
}

#[test]
fn an_opened_image_is_replaced_only_after_its_options_are_confirmed() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("photo.jpg");
    std::fs::write(&path, built_in("openpaintr.jpeg").encode(&photo()?)?)?;
    let original = std::fs::read(&path)?;
    let mut driver = TestDriver::new(Document::new(4, 4)?);
    driver.step();
    driver.app.open_path(&driver.ctx, path.clone());
    let _ = driver.app.settle_file_io(&driver.ctx);
    assert!(!unsaved(&driver));
    paint(&mut driver, (2, 2));

    assert_eq!(
        driver.app.save_project_sync(&driver.ctx, false),
        SaveOutcome::Pending
    );
    let mut dialog = driver.app.save_dialog.take().expect("options");
    assert_eq!(dialog.format.codec.format().id, "openpaintr.jpeg");
    assert_eq!(dialog.write_policy, WritePolicy::ReplacementPending);
    assert_eq!(std::fs::read(&path)?, original);
    dialog.format.set_text("quality", "35")?;
    // Confirming the replacement in the dialog authorizes it.
    dialog.write_policy = WritePolicy::ReplacementAuthorized;
    assert_eq!(
        driver.app.confirm_save_sync(&driver.ctx, dialog),
        SaveOutcome::SavedKept
    );
    assert!(!unsaved(&driver));
    assert_ne!(std::fs::read(&path)?, original);

    // From then on, Save keeps the options chosen.
    paint(&mut driver, (8, 8));
    assert_eq!(
        driver.app.save_project_sync(&driver.ctx, false),
        SaveOutcome::SavedKept
    );
    let mut expected = built_in("openpaintr.jpeg");
    expected.set_text("quality", "35")?;
    assert_eq!(
        std::fs::read(&path)?,
        expected.encode(&driver.app.tab().editor.document)?
    );
    Ok(())
}

#[test]
fn a_file_opened_in_part_or_misnamed_is_not_written_back() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let animation = directory.path().join("moving.gif");
    std::fs::copy(fixture_path("images/gif/animated.gif"), &animation)?;
    let misnamed = directory.path().join("png-inside.jpg");
    std::fs::write(&misnamed, built_in("openpaintr.png").encode(&photo()?)?)?;
    for path in [animation, misnamed] {
        let mut driver = TestDriver::new(Document::new(4, 4)?);
        driver.step();
        driver.app.open_path(&driver.ctx, path.clone());
        let _ = driver.app.settle_file_io(&driver.ctx);
        assert_eq!(driver.app.tab().project_path, None, "{path:?}");
    }
    Ok(())
}

#[test]
fn export_writes_a_copy_and_changes_nothing_else() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let mut driver = TestDriver::new(photo()?);
    driver.step();
    paint(&mut driver, (2, 2));
    let path = directory.path().join("copy.png");
    let dialog = save_dialog(
        path.clone(),
        built_in("openpaintr.png"),
        WritePolicy::CreateNew,
        &driver.app.tab().editor.document,
        &driver.ctx,
    );
    assert!(!dialog.for_document);
    assert_eq!(
        driver.app.confirm_save_sync(&driver.ctx, dialog),
        SaveOutcome::SavedKept
    );
    assert!(path.exists());
    assert!(unsaved(&driver));
    assert_eq!(driver.app.tab().project_path, None);
    assert_eq!(message(&driver), tr("file-exported"));
    Ok(())
}

#[test]
fn a_photograph_keeps_its_metadata_through_opening_and_saving() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("photo.jpg");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/images/metadata/full.jpg"),
        &path,
    )?;
    let mut driver = TestDriver::new(Document::new(4, 4)?);
    driver.step();
    driver.app.open_path(&driver.ctx, path.clone());
    let _ = driver.app.settle_file_io(&driver.ctx);
    // Opening changes nothing that previews in the metadata show.
    assert!(driver.app.tab().editor.document.has_source_picture());
    let opened = driver.app.tab().editor.document.metadata().clone();
    paint(&mut driver, (2, 2));

    assert_eq!(
        driver.app.save_project_sync(&driver.ctx, false),
        SaveOutcome::Pending,
        "options first"
    );
    let mut dialog = driver.app.save_dialog.take().expect("options");
    dialog.write_policy = WritePolicy::ReplacementAuthorized;
    assert_eq!(
        driver.app.confirm_save_sync(&driver.ctx, dialog),
        SaveOutcome::SavedKept
    );
    assert!(!unsaved(&driver));
    let found = openpaintr_engine::files::read_document(&Registry::builtin(), &path)?;
    let saved = found.document.metadata();
    assert_eq!(saved.color_profile, opened.color_profile);
    assert_eq!(saved.photoshop, opened.photoshop);
    assert_eq!(saved.blocks.len(), opened.blocks.len());
    assert_eq!(saved.exif.len(), opened.exif.len());

    // As a document, it keeps all of it too.
    let project = directory.path().join("photo.pdn");
    assert!(save_as(&mut driver, &project, "openpaintr.pdn"));
    let kept = openpaintr_engine::files::read_document(&Registry::builtin(), &project)?;
    assert_eq!(
        kept.document.metadata(),
        driver.app.tab().editor.document.metadata()
    );
    Ok(())
}
