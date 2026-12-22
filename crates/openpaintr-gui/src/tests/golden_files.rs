//! Pins what opening, importing, saving, and exporting do in the interface
//! before architecture plan item 6.6 puts every format behind a registry.

use crate::file_actions::{chosen_save_path, open_filters};

use super::*;

fn scene() -> io::Result<Document> {
    let mut document = Document::new(24, 16)?;
    document.fill_layer(0, Pixel([10, 20, 30, 255]))?;
    let top = document.add_layer("Top")?;
    document.set_pixel(top, 3, 4, Pixel([200, 100, 50, 220]))?;
    Ok(document)
}

fn encoded(document: &Document, format: SaveFormat) -> io::Result<Vec<u8>> {
    format.encode(document)
}

/// The tabs, the active document, and the message shown.
fn state(app: &App, directory: &Path) -> String {
    let tab = app.tab();
    let layers: Vec<_> = (0..tab.editor.document.layer_count())
        .filter_map(|layer| tab.editor.document.layer_name(layer))
        .collect();
    let relative = |path: &Path| {
        path.strip_prefix(directory)
            .unwrap_or(path)
            .display()
            .to_string()
    };
    let notice = app.notice.as_ref().map(|(text, error)| {
        // Messages may name the temporary directory.
        let text = text.replace(&directory.display().to_string(), "");
        (text, *error)
    });
    format!(
        "tabs={} name={:?} project={:?} unsaved={} size={:?} layers={layers:?} recent={:?} notice={notice:?}",
        app.tabs.len(),
        tab.name,
        tab.project_path.as_deref().map(relative),
        tab.editor.has_unsaved_edits(),
        tab.editor.document.dimensions(),
        app.recent.entries.first().map(|path| relative(path)),
    )
}

#[test]
fn opening_and_importing_behave_as_before() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let at = |name: &str| directory.path().join(name);
    std::fs::write(at("work.pdn"), encoded(&scene()?, pdn_format())?)?;
    std::fs::write(at("photo.png"), encoded(&scene()?, png_format())?)?;
    std::fs::write(
        at("wide.png"),
        encoded(&Document::new(40, 8)?, png_format())?,
    )?;
    std::fs::write(at("broken.png"), b"not an image")?;
    let mut driver = TestDriver::new(Document::new(8, 8)?);
    driver.step();
    let mut results = String::new();
    for (step, name) in [
        ("open", "broken.png"),
        ("open", "work.pdn"),
        ("open", "photo.png"),
        ("open", "missing.pdn"),
        ("import", "photo.png"),
        ("import", "work.pdn"),
        ("import", "wide.png"),
        ("import", "broken.png"),
    ] {
        driver.app.notice = None;
        if step == "open" {
            driver.app.open_path(&driver.ctx, at(name));
            let _ = driver.app.settle_file_io(&driver.ctx);
        } else {
            driver.app.import_layer(&driver.ctx, &at(name));
            let _ = driver.app.settle_file_io(&driver.ctx);
        }
        driver.step();
        results.push_str(&format!(
            "{step} {name}: {}\n",
            state(&driver.app, directory.path())
        ));
    }
    // Windows words the same error in its own way.
    let results = results.replace(
        "The system cannot find the file specified. (os error 2)",
        "No such file or directory (os error 2)",
    );
    assert_eq!(results, OPENING, "behavior changed; actual:\n{results}");
    Ok(())
}

#[test]
fn saving_and_exporting_behave_as_before() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let at = |name: &str| directory.path().join(name);
    let mut driver = TestDriver::new(scene()?);
    driver.step();
    let mut results = String::new();
    // The dialog of each format: its file, its kind, and the bytes written.
    for (name, format) in [
        ("saved.pdn", pdn_format()),
        ("exported.png", png_format()),
        (
            "flat.png",
            png_with(
                openpaintr_core::PngDepth::Rgb24Black,
                openpaintr_core::PngCompression::None,
            ),
        ),
    ] {
        let document = driver.app.tab().editor.document.snapshot()?;
        let mut dialog = save_dialog(
            at(name),
            format.clone(),
            WritePolicy::CreateNew,
            &document,
            &driver.ctx,
        );
        dialog.write_to_disk()?;
        assert_eq!(
            std::fs::read(at(name))?,
            encoded(&document, format.clone())?
        );
        results.push_str(&format!("{name} project={}\n", dialog.is_project()));
    }

    // Save writes the project file at once; without one it asks for a name,
    // which the tests cannot answer.
    driver.app.tab_mut().project_path = Some(at("saved.pdn"));
    driver.app.tab_mut().editor.add_layer()?;
    results.push_str(&format!(
        "before save: {}\n",
        state(&driver.app, directory.path())
    ));
    let saved = driver.app.save_project_sync(&driver.ctx, false);
    results.push_str(&format!(
        "save {saved}: {}\n",
        state(&driver.app, directory.path())
    ));
    assert_eq!(
        std::fs::read(at("saved.pdn"))?,
        encoded(&driver.app.tab().editor.document, pdn_format())?
    );
    driver.app.tab_mut().project_path = Some(at("no/such/directory.pdn"));
    driver.app.tab_mut().editor.add_layer()?;
    let saved = driver.app.save_project_sync(&driver.ctx, false);
    let failed = state(&driver.app, directory.path());
    // The system's message names a temporary file.
    let failed = failed.split(" notice=").next().unwrap_or_default();
    results.push_str(&format!("save {saved}: {failed}\n"));
    assert!(driver.app.notice.as_ref().is_some_and(|notice| notice.1));
    assert_eq!(results, SAVING, "behavior changed; actual:\n{results}");
    Ok(())
}

#[test]
fn file_choices_are_as_before() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    std::fs::write(directory.path().join("old.png"), b"old")?;
    let mut results = format!("filters {:?}\n", open_filters(&Registry::builtin()));
    for (name, ext) in [
        ("new", "png"),
        ("old", "png"),
        ("old.png", "png"),
        ("NEW.PNG", "png"),
        ("new.pdn", "png"),
        ("new.jpg", "pdn"),
        ("new", "pdn"),
        ("with.dot", "pdn"),
    ] {
        let chosen =
            chosen_save_path(directory.path().join(name), &[ext]).map(|(path, confirm)| {
                let name = path
                    .file_name()
                    .expect("name")
                    .to_string_lossy()
                    .into_owned();
                (name, confirm)
            });
        results.push_str(&format!("{name} as {ext}: {chosen:?}\n"));
    }
    assert_eq!(results, CHOICES, "behavior changed; actual:\n{results}");
    Ok(())
}

/// The text of each save dialog, top to bottom and left to right.
#[test]
fn save_dialogs_show_the_same_controls() -> io::Result<()> {
    fn texts(shape: &egui::Shape, found: &mut Vec<(i64, i64, String)>) {
        match shape {
            egui::Shape::Text(text) => found.push((
                text.pos.y.round() as i64,
                text.pos.x.round() as i64,
                text.galley.text().to_owned(),
            )),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, found)),
            _ => {}
        }
    }
    let mut results = String::new();
    for (name, format) in [("a.pdn", pdn_format()), ("a.png", png_format())] {
        for confirm in [false, true] {
            let mut driver = TestDriver::new(scene()?);
            driver.step();
            let policy = if confirm {
                WritePolicy::ReplacementPending
            } else {
                WritePolicy::CreateNew
            };
            // Every writable format is offered, so the dialog shows its selector.
            driver.app.save_dialog = Some(SaveOptionsDialog::new(
                name.into(),
                format.clone(),
                all_writable(),
                policy,
                &driver.app.tab().editor.document,
                &driver.ctx,
            ));
            // Until the size estimate arrives and the layout settles.
            let mut output = driver.step();
            for _ in 0..2000 {
                let estimated = driver
                    .app
                    .save_dialog
                    .as_ref()
                    .is_some_and(|dialog| dialog.encoded_len().is_some());
                output = driver.step();
                if estimated {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let _ = output;
            for _ in 0..3 {
                output = driver.step();
            }
            let mut found = Vec::new();
            for clipped in &output.shapes {
                texts(&clipped.shape, &mut found);
            }
            found.sort();
            // The dialog is drawn over the editor: keep what follows its title.
            let title = found
                .iter()
                .position(|(_, _, text)| text.contains(name))
                .expect("dialog");
            // The title sits higher above the path since dialogs have a header.
            let (top, left) = (found[title].0 - 60, found[title].1 - 4);
            let dialog: Vec<_> = found
                .iter()
                .filter(|(y, x, _)| *y >= top && *y < top + 380 && *x >= left && *x < left + 480)
                .map(|(_, _, text)| text.as_str())
                .collect();
            results.push_str(&format!(
                "{name} confirm={confirm}: {}\n",
                dialog.join(" | ")
            ));
        }
    }
    assert_eq!(results, DIALOGS, "behavior changed; actual:\n{results}");
    Ok(())
}

const OPENING: &str = "\
open broken.png: tabs=1 name=\"\" project=None unsaved=false size=(8, 8) layers=[\"Background\"] recent=None notice=Some((\"Unsupported file format.\", true))\n\
open work.pdn: tabs=1 name=\"work.pdn\" project=Some(\"work.pdn\") unsaved=false size=(24, 16) layers=[\"Background\", \"Top\"] recent=Some(\"work.pdn\") notice=Some((\"File opened\", false))\n\
open photo.png: tabs=2 name=\"photo.png\" project=Some(\"photo.png\") unsaved=false size=(24, 16) layers=[\"Background\"] recent=Some(\"photo.png\") notice=Some((\"File opened\", false))\n\
open missing.pdn: tabs=2 name=\"photo.png\" project=Some(\"photo.png\") unsaved=false size=(24, 16) layers=[\"Background\"] recent=Some(\"photo.png\") notice=Some((\"No such file or directory (os error 2)\", true))\n\
import photo.png: tabs=2 name=\"photo.png\" project=Some(\"photo.png\") unsaved=true size=(24, 16) layers=[\"Background\", \"Background\"] recent=Some(\"photo.png\") notice=None\n\
import work.pdn: tabs=2 name=\"photo.png\" project=Some(\"photo.png\") unsaved=true size=(24, 16) layers=[\"Background\", \"Background\", \"Background\", \"Top\"] recent=Some(\"photo.png\") notice=None\n\
import wide.png: tabs=2 name=\"photo.png\" project=Some(\"photo.png\") unsaved=true size=(40, 16) layers=[\"Background\", \"Background\", \"Background\", \"Top\", \"Background\"] recent=Some(\"photo.png\") notice=None\n\
import broken.png: tabs=2 name=\"photo.png\" project=Some(\"photo.png\") unsaved=true size=(40, 16) layers=[\"Background\", \"Background\", \"Background\", \"Top\", \"Background\"] recent=Some(\"photo.png\") notice=Some((\"Unsupported file format.\", true))\n\
";

const SAVING: &str = "\
saved.pdn project=true\n\
exported.png project=false\n\
flat.png project=false\n\
before save: tabs=1 name=\"\" project=Some(\"saved.pdn\") unsaved=true size=(24, 16) layers=[\"Background\", \"Top\", \"Layer 3\"] recent=None notice=None\n\
save true: tabs=1 name=\"saved.pdn\" project=Some(\"saved.pdn\") unsaved=false size=(24, 16) layers=[\"Background\", \"Top\", \"Layer 3\"] recent=Some(\"saved.pdn\") notice=Some((\"Project saved\", false))\n\
save false: tabs=1 name=\"saved.pdn\" project=Some(\"no/such/directory.pdn\") unsaved=true size=(24, 16) layers=[\"Background\", \"Top\", \"Layer 3\", \"Layer 4\"] recent=Some(\"saved.pdn\")\n\
";

const CHOICES: &str = "\
filters [(\"Supported files\", [\"pdn\", \"png\", \"jpg\", \"jpeg\", \"jpe\", \"jfif\", \"bmp\", \"dib\", \"rle\", \"tga\", \"tif\", \"tiff\", \"gif\", \"webp\", \"dds\", \"jxl\", \"jxr\", \"wdp\", \"wmp\"]), (\"JPEG XR image\", [\"jxr\", \"wdp\", \"wmp\"]), (\"JPEG XL image\", [\"jxl\"]), (\"DirectDraw Surface (DDS)\", [\"dds\"]), (\"WebP image\", [\"webp\"]), (\"GIF image\", [\"gif\"]), (\"TIFF image\", [\"tif\", \"tiff\"]), (\"TGA image\", [\"tga\"]), (\"BMP image\", [\"bmp\", \"dib\", \"rle\"]), (\"JPEG image\", [\"jpg\", \"jpeg\", \"jpe\", \"jfif\"]), (\"PNG image\", [\"png\"]), (\"Paint.NET document\", [\"pdn\"])]\n\
new as png: Some((\"new.png\", false))\n\
old as png: Some((\"old.png\", true))\n\
old.png as png: Some((\"old.png\", false))\n\
NEW.PNG as png: Some((\"NEW.PNG\", false))\n\
new.pdn as png: None\n\
new.jpg as pdn: None\n\
new as pdn: Some((\"new.pdn\", false))\n\
with.dot as pdn: None\n\
";

// Since the shared dialog footer, Cancel comes before the main button, Save.
// Since the format is chosen in the dialog, the selector follows the size.
const DIALOGS: &str = "\
a.pdn confirm=false: Save options (.pdn) | a.pdn | Dimensions: 24 × 16 px | Layers: 2 | Estimated size: 3.3 KiB | Paint.NET document | Format | Layer compression (DEFLATE) | 1 | Level | Cancel | Save\n\
a.pdn confirm=true: Save options (.pdn) | a.pdn | Dimensions: 24 × 16 px | Layers: 2 | Estimated size: 3.3 KiB | Paint.NET document | Format | Layer compression (DEFLATE) | 1 | Level | The destination file already exists. Confirm replacement. | Cancel | Save\n\
a.png confirm=false: Export options (.png) | a.png | Dimensions: 24 × 16 px | Estimated size: 128 B | PNG image | Format | 32-bit RGBA (with transparency) | Color depth | Balanced | PNG compression | The visible layers will be merged into one. | Cancel | Save\n\
a.png confirm=true: Export options (.png) | a.png | Dimensions: 24 × 16 px | Estimated size: 128 B | PNG image | Format | 32-bit RGBA (with transparency) | Color depth | Balanced | PNG compression | The visible layers will be merged into one. | The destination file already exists. Confirm replacement. | Cancel | Save\n\
";
