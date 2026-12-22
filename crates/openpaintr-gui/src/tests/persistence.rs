//! Saving, exporting, and the save options dialog.

use super::*;

/// Runs frames until the dialog has an estimate.
fn wait_for_estimate(driver: &TestDriver, dialog: &mut SaveOptionsDialog) -> Option<usize> {
    for _ in 0..2000 {
        dialog.poll(&driver.ctx);
        if let Some(size) = dialog.encoded_len() {
            return Some(size);
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    None
}

#[test]
fn save_size_is_estimated_after_a_pause_and_off_the_ui_thread() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(320, 200)?);
    driver.step();
    let document = driver.app.tab().editor.document.snapshot()?;
    let size = |compression| -> io::Result<usize> {
        let mut bytes = Vec::new();
        document.write_png_with_options(
            &mut bytes,
            openpaintr_core::PngDepth::Rgba32,
            compression,
        )?;
        Ok(bytes.len())
    };
    let balanced = size(openpaintr_core::PngCompression::Balanced)?;
    let stored = size(openpaintr_core::PngCompression::None)?;
    assert_ne!(balanced, stored);

    let mut dialog = save_dialog(
        "unused.png".into(),
        png_format(),
        WritePolicy::CreateNew,
        &document,
        &driver.ctx,
    );
    assert_eq!(dialog.encoded_len(), None, "estimated on the UI thread");
    assert_eq!(wait_for_estimate(&driver, &mut dialog), Some(balanced));

    let now = driver.ctx.input(|input| input.time);
    dialog.format = png_with(
        openpaintr_core::PngDepth::Rgba32,
        openpaintr_core::PngCompression::None,
    );
    dialog.format_changed(now);
    assert_eq!(dialog.encoded_len(), None, "outdated estimate kept");
    // Nothing starts while the changes keep coming.
    for _ in 0..50 {
        dialog.poll(&driver.ctx);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(dialog.encoded_len(), None, "started without a pause");
    driver.time = now + 0.25;
    driver.step();
    assert_eq!(wait_for_estimate(&driver, &mut dialog), Some(stored));
    Ok(())
}

#[test]
fn an_outdated_save_estimate_is_discarded() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(320, 200)?);
    driver.step();
    let document = driver.app.tab().editor.document.snapshot()?;
    let mut dialog = save_dialog(
        "unused.png".into(),
        png_format(),
        WritePolicy::CreateNew,
        &document,
        &driver.ctx,
    );
    // The format changes while the first estimate runs.
    dialog.format = pdn_format();
    dialog.format_changed(driver.ctx.input(|input| input.time));
    for _ in 0..300 {
        dialog.poll(&driver.ctx);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(dialog.encoded_len(), None);
    driver.time += 1.0;
    driver.step();
    let mut pdn = Vec::new();
    document.write_pdn_with_effort(&mut pdn, 1)?;
    assert_eq!(wait_for_estimate(&driver, &mut dialog), Some(pdn.len()));
    Ok(())
}

#[test]
fn pdn_save_replaces_only_when_allowed_and_keeps_last_valid_file() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("teste.pdn");
    let mut document = Document::new(2, 2)?;
    write_project_atomically(&Registry::builtin(), &document, &path, false)?;
    let original = std::fs::read(&path)?;
    document.set_pixel(0, 1, 1, Pixel([0, 100, 0, 255]))?;
    assert!(write_project_atomically(&Registry::builtin(), &document, &path, false).is_err());
    assert_eq!(std::fs::read(&path)?, original);
    write_project_atomically(&Registry::builtin(), &document, &path, true)?;
    let saved = std::fs::read(&path)?;
    assert_eq!(
        Document::read_pdn(saved.as_slice())?.pixel(0, 1, 1),
        document.pixel(0, 1, 1)
    );
    assert!(document.add_layer("Nome\0inválido").is_err());
    assert!(write_project_atomically(&Registry::empty(), &document, &path, true).is_err());
    assert_eq!(std::fs::read(&path)?, saved);
    assert_eq!(std::fs::read_dir(directory.path())?.count(), 1);
    Ok(())
}

#[test]
fn save_options_dialog_allows_overwrite_and_encodes_png_depths() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("saida.png");
    std::fs::write(&path, b"old")?;
    let ctx = egui::Context::default();
    let mut doc = Document::new(2, 2)?;
    doc.set_pixel(0, 0, 0, Pixel([200, 100, 50, 128]))?;
    let mut dialog = save_dialog(
        path.clone(),
        png_format(),
        crate::dialogs::initial_write_policy(&path, true),
        &doc,
        &ctx,
    );
    dialog.format = png_with(
        openpaintr_core::PngDepth::Rgb24White,
        openpaintr_core::PngCompression::High,
    );
    let mut bytes = Vec::new();
    doc.write_png_with_options(
        &mut bytes,
        openpaintr_core::PngDepth::Rgb24White,
        openpaintr_core::PngCompression::High,
    )?;
    assert!(!bytes.is_empty());
    // Saved before the new format's estimate finished.
    dialog.format_changed(0.0);
    dialog.write_to_disk()?;
    assert_eq!(std::fs::read(&path)?, bytes);
    Ok(())
}

#[test]
fn editable_persistence_atomic_save_as_preserves_original_and_handles_failure_or_cancel()
-> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let orig_path = dir.path().join("orig.pdn");
    let copy_path = dir.path().join("copy.pdn");

    let mut initial = Document::new(8, 8)?;
    initial.set_layer_name(0, "Base")?;
    initial.fill_layer(0, Pixel([10, 20, 30, 255]))?;
    let top = initial.add_layer("Camada 2")?;
    initial.set_layer_blend_mode(top, BlendMode::ALL[1])?;
    initial.set_layer_properties(
        top,
        LayerProps {
            visible: true,
            opacity: 180,
        },
    )?;
    initial.set_pixel(top, 3, 4, Pixel([200, 100, 50, 220]))?;
    write_project_atomically(&Registry::builtin(), &initial, &orig_path, false)?;

    let ctx = egui::Context::default();
    let mut app = App::new(&ctx, Document::new(4, 4)?);
    app.open_path(&ctx, orig_path.clone());
    let _ = app.settle_file_io(&ctx);
    assert_eq!(app.tab().project_path.as_deref(), Some(orig_path.as_path()));
    assert!(!app.tab().editor.has_unsaved_edits());

    // Modify layer 1 and perform atomic Save
    app.tab_mut().editor.selected = 1;
    app.tab_mut()
        .editor
        .begin_stroke(Pixel([120, 220, 40, 255]), 1);
    app.tab_mut().editor.draw_to(Some((1, 1)));
    app.tab_mut().editor.finish_stroke();
    assert!(app.tab().editor.has_unsaved_edits());
    assert_eq!(app.save_project_sync(&ctx, false), SaveOutcome::SavedKept);
    assert!(!app.tab().editor.has_unsaved_edits());

    // Saved revision tracks across undo/redo
    assert!(app.tab_mut().editor.undo()?);
    assert!(app.tab().editor.has_unsaved_edits());
    assert!(app.tab_mut().editor.redo()?);
    assert!(!app.tab().editor.has_unsaved_edits());

    // Further edit, test Cancel vs Save As preserving original on disk
    let orig_bytes_before_copy = std::fs::read(&orig_path)?;
    app.tab_mut()
        .editor
        .begin_stroke(Pixel([250, 10, 10, 255]), 1);
    app.tab_mut().editor.draw_to(Some((6, 6)));
    app.tab_mut().editor.finish_stroke();
    let edited_pixel = app.tab().editor.document.pixel(1, 6, 6);
    assert!(app.tab().editor.has_unsaved_edits());

    // Simulate Save As dialog opened & canceled: state and disk must remain unchanged
    let _canceled_dialog = save_dialog(
        copy_path.clone(),
        pdn_format(),
        WritePolicy::CreateNew,
        &app.tab().editor.document,
        &ctx,
    );
    assert!(!copy_path.exists());
    assert_eq!(app.tab().project_path.as_deref(), Some(orig_path.as_path()));
    assert!(app.tab().editor.has_unsaved_edits());

    // Complete Save As to copy_path: original orig.pdn stays byte-identical
    let mut save_as_dialog = save_dialog(
        copy_path.clone(),
        pdn_format(),
        WritePolicy::CreateNew,
        &app.tab().editor.document,
        &ctx,
    );
    save_as_dialog.write_to_disk()?;
    app.tab_mut().name = display_name(&copy_path);
    app.tab_mut().project_path = Some(copy_path.clone());
    app.tab_mut().editor.mark_saved();
    assert_eq!(std::fs::read(&orig_path)?, orig_bytes_before_copy);
    let reopened_copy = Document::read_pdn(File::open(&copy_path)?)?;
    assert_eq!(reopened_copy.pixel(1, 6, 6), edited_pixel);
    assert_ne!(reopened_copy.pixel(1, 6, 6), initial.pixel(1, 6, 6));

    // Simulate write failure into missing directory: in-memory edits & last valid file survive
    let copy_bytes_before_fail = std::fs::read(&copy_path)?;
    let before_fail_px = app.tab().editor.document.pixel(1, 2, 2);
    app.tab_mut()
        .editor
        .begin_stroke(Pixel([15, 25, 240, 255]), 1);
    app.tab_mut().editor.draw_to(Some((2, 2)));
    app.tab_mut().editor.finish_stroke();
    let after_fail_px = app.tab().editor.document.pixel(1, 2, 2);
    assert_ne!(after_fail_px, before_fail_px);
    let failed_target = dir.path().join("missing_dir").join("fail.pdn");
    app.tab_mut().project_path = Some(failed_target);
    assert_eq!(app.save_project_sync(&ctx, false), SaveOutcome::Failed);
    assert!(app.notice.as_ref().is_some_and(|(_, is_err)| *is_err));
    assert!(app.tab().editor.has_unsaved_edits());
    assert_eq!(app.tab().editor.document.pixel(1, 2, 2), after_fail_px);
    assert_eq!(std::fs::read(&copy_path)?, copy_bytes_before_fail);
    Ok(())
}
