//! Pins what the canvas shows for documents with and without a color profile
//! before the view becomes color managed (Color and metadata, step 3).
//!
//! A document without a profile or with sRGB is shown as its stored pixels,
//! exactly as before the view became color managed. A document in another
//! space is shown converted to sRGB.

use std::collections::HashMap;

use eframe::egui::{ColorImage, ImageData, TextureId};
use openpaintr_core::{BuiltinProfile, Metadata, ProfileTransform};

use super::*;

const SIZE: (u32, u32) = (64, 48);

/// Saturated and mid-tone colors, some of them translucent, so that a
/// conversion between spaces would move every one of them.
fn document(profile: Option<BuiltinProfile>) -> io::Result<Document> {
    let mut document = Document::new(SIZE.0, SIZE.1)?;
    document.add_layer("Top")?;
    for layer in 0..2 {
        let pixels: Vec<Pixel> = (0..SIZE.0 * SIZE.1)
            .map(|i| {
                let seed = (i + 331 * layer).wrapping_mul(2_654_435_761);
                let [red, green, blue, alpha] = seed.rotate_left(layer * 7 + 1).to_le_bytes();
                let alpha = if layer == 0 || i % 3 == 0 { 255 } else { alpha };
                Pixel([red, green, blue, alpha])
            })
            .collect();
        document.swap_layer_pixels(layer as usize, &mut pixels.into())?;
    }
    if let Some(profile) = profile {
        let metadata = Metadata {
            color_profile: profile.bytes().to_vec(),
            ..document.metadata().clone()
        };
        document.set_metadata(metadata)?;
    }
    Ok(document)
}

/// The texture the app uploads for the document, read back after one frame.
fn shown(document: Document) -> ColorImage {
    let mut driver = TestDriver::new(document);
    let mut textures: HashMap<TextureId, ColorImage> = HashMap::new();
    for _ in 0..3 {
        let output = driver.step();
        for (id, delta) in output.textures_delta.set {
            let ImageData::Color(image) = delta.image;
            match delta.pos {
                None => {
                    textures.insert(id, (*image).clone());
                }
                Some([left, top]) => {
                    let Some(target) = textures.get_mut(&id) else {
                        continue;
                    };
                    let width = target.size[0];
                    for (y, row) in image.pixels.chunks_exact(image.size[0]).enumerate() {
                        let start = (top + y) * width + left;
                        target.pixels[start..start + row.len()].copy_from_slice(row);
                    }
                }
            }
        }
    }
    let texture = driver.app.tab().image.as_ref().expect("texture").id();
    textures.remove(&texture).expect("uploaded")
}

fn expected(document: &Document) -> io::Result<ColorImage> {
    let pixels = document.composite()?;
    Ok(pixels_to_color_image(
        SIZE.0 as usize,
        SIZE.1 as usize,
        &pixels,
    ))
}

#[track_caller]
fn assert_same(shown: &ColorImage, expected: &ColorImage, what: &str) {
    assert_eq!(shown.size, expected.size, "{what}");
    let differs = shown
        .pixels
        .iter()
        .zip(&expected.pixels)
        .position(|(shown, expected)| shown != expected);
    assert_eq!(
        differs.map(|index| (index % SIZE.0 as usize, index / SIZE.0 as usize)),
        None,
        "{what}"
    );
}

#[test]
fn a_document_without_a_profile_is_shown_as_its_pixels() -> io::Result<()> {
    let document = document(None)?;
    let expected = expected(&document)?;
    assert_same(&shown(document), &expected, "no profile");
    Ok(())
}

#[test]
fn a_document_in_srgb_is_shown_as_its_pixels() -> io::Result<()> {
    let document = document(Some(BuiltinProfile::Srgb))?;
    let expected = expected(&document)?;
    assert_same(&shown(document), &expected, "sRGB profile");
    Ok(())
}

/// The difference step 3 introduced: the view converts a wide-gamut document to
/// sRGB, so the frame is the composite converted from the document's profile.
#[test]
fn a_document_in_display_p3_is_shown_converted_to_srgb() -> io::Result<()> {
    let document = document(Some(BuiltinProfile::DisplayP3))?;
    let stored = expected(&document)?;
    let mut converted = document.composite()?;
    ProfileTransform::new(BuiltinProfile::DisplayP3.bytes(), &[], false)?
        .apply(&mut converted, SIZE.0 as usize);
    let expected = pixels_to_color_image(SIZE.0 as usize, SIZE.1 as usize, &converted);
    let shown = shown(document);
    assert_same(&shown, &expected, "Display P3 converted to sRGB");
    // It really moved the colors.
    assert_ne!(shown.pixels, stored.pixels);
    Ok(())
}

/// The tab's thumbnail picks single pixels of the frame, so a document in
/// Display P3 gives the thumbnail of the same picture already converted.
#[test]
fn the_tab_thumbnail_of_a_display_p3_document_is_converted_too() -> io::Result<()> {
    let wide = document(Some(BuiltinProfile::DisplayP3))?;
    // The same picture as one layer of already converted pixels.
    let mut pixels = wide.composite()?;
    ProfileTransform::new(BuiltinProfile::DisplayP3.bytes(), &[], false)?
        .apply(&mut pixels, SIZE.0 as usize);
    let mut converted = Document::new(SIZE.0, SIZE.1)?;
    converted.swap_layer_pixels(0, &mut pixels.into())?;
    let thumbnail = |document: Document| {
        let mut driver = TestDriver::new(document);
        for _ in 0..3 {
            driver.step();
        }
        driver.app.tab().thumbnails.tab_pixels().to_vec()
    };
    let (wide, converted) = (thumbnail(wide), thumbnail(converted));
    assert!(!wide.is_empty());
    assert!(wide == converted, "the thumbnails differ");
    Ok(())
}

/// The dialog opened by the **Color Profile…** command converts the document
/// through the history, and undo and redo follow.
#[test]
fn the_color_profile_dialog_converts_the_document_in_one_history_entry() -> io::Result<()> {
    use crate::color_profile_dialog::ProfileChoice;

    let mut driver = TestDriver::new(document(None)?);
    let original = driver.app.tab().editor.document.composite()?;
    driver
        .app
        .execute_command(&driver.ctx, Command::ColorProfile);
    let dialog = driver.app.color_profile_dialog.as_mut().expect("dialog");
    dialog.convert = true;
    dialog.choice = ProfileChoice::Builtin(BuiltinProfile::DisplayP3);
    let output = driver.step();
    let apply = text_rects(&output, tr("apply"));
    let apply = apply.first().expect("the Apply button").center();
    driver.click(apply, PointerButton::Primary, egui::Modifiers::NONE);
    for _ in 0..3 {
        driver.step();
    }
    assert!(driver.app.color_profile_dialog.is_none());
    let editor = &mut driver.app.tab_mut().editor;
    assert_eq!(
        editor.document.metadata().color_profile,
        BuiltinProfile::DisplayP3.bytes()
    );
    assert_ne!(editor.document.composite()?, original);
    assert!(editor.undo()?);
    assert_eq!(editor.document.composite()?, original);
    assert!(editor.document.metadata().color_profile.is_empty());
    Ok(())
}

fn document_with_an_unusable_profile() -> io::Result<Document> {
    let mut document = document(None)?;
    let metadata = Metadata {
        color_profile: vec![0x5a; 500],
        ..document.metadata().clone()
    };
    document.set_metadata(metadata)?;
    Ok(document)
}

/// A profile the program cannot use stays in the document, and the view shows
/// the pixels as sRGB.
#[test]
fn a_profile_that_cannot_be_used_is_kept_and_shown_as_srgb() -> io::Result<()> {
    let document = document_with_an_unusable_profile()?;
    let expected = expected(&document)?;
    assert_same(&shown(document), &expected, "unusable profile");
    Ok(())
}

#[test]
fn opening_a_document_with_an_unusable_profile_says_so() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(8, 8)?);
    driver
        .app
        .open_in_new_tab(document_with_an_unusable_profile()?, "odd.png".into(), None);
    let (message, is_error) = driver.app.notice.clone().expect("a notice");
    assert_eq!(message, tr("color-profile-unusable"));
    assert!(is_error);
    assert_eq!(
        driver.app.tab().editor.document.metadata().color_profile,
        vec![0x5a; 500]
    );
    // A usable one says nothing.
    driver.app.open_in_new_tab(
        document(Some(BuiltinProfile::DisplayP3))?,
        "p3.png".into(),
        None,
    );
    assert!(driver.app.notice.is_none());
    Ok(())
}
