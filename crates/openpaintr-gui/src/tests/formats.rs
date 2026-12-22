//! Every built-in format through the interface: its save dialog, the file it
//! writes, and opening that file again.

use super::*;

#[test]
fn every_format_shows_its_dialog_saves_and_reopens() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let registry = Registry::builtin();
    for codec in registry.writable() {
        let format = codec.format();
        let mut document = Document::new(20, 12)?;
        let top = document.add_layer("Top")?;
        document.set_pixel(top, 3, 4, Pixel([200, 100, 50, 255]))?;
        let mut driver = TestDriver::new(document);
        driver.step();
        let path = directory
            .path()
            .join(format!("image.{}", format.extensions[0]));
        let dialog = save_dialog(
            path.clone(),
            built_in(format.id),
            WritePolicy::CreateNew,
            &driver.app.tab().editor.document,
            &driver.ctx,
        );
        driver.app.save_dialog = Some(dialog);
        let mut shown = Vec::new();
        for _ in 0..6 {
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
        // Every label of the options and losses is translated and drawn.
        let options = codec.options();
        let values = openpaintr_codecs::Options::defaults(options);
        let losses = codec.losses(&driver.app.tab().editor.document, &values);
        let keys = options
            .iter()
            .map(|spec| spec.label_key)
            .chain(losses.iter().map(|loss| loss.message().key))
            .chain([format.name_key]);
        for key in keys {
            assert_ne!(tr(key), key, "{} has no translation of {key}", format.id);
            if key != format.name_key {
                let text = tr(key);
                assert!(
                    shown.iter().any(|line| line.contains(text)),
                    "{}: {key} missing from {shown:?}",
                    format.id
                );
            }
        }
        let mut dialog = driver.app.save_dialog.take().expect("dialog");
        dialog.write_to_disk()?;
        driver.app.open_path(&driver.ctx, path);
        let _ = driver.app.settle_file_io(&driver.ctx);
        assert!(
            driver.app.notice.as_ref().is_some_and(|notice| !notice.1),
            "{}: {:?}",
            format.id,
            driver.app.notice
        );
        assert_eq!(driver.app.tab().editor.document.dimensions(), (20, 12));
        // Save writes back to the file opened.
        assert!(driver.app.tab().project_path.is_some(), "{}", format.id);
    }
    Ok(())
}
