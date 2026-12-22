//! Pasting and importing between documents in different color spaces: the
//! layer arrives in the document's space, with a message, and the colors look
//! the same (Color and metadata, step 4).

use openpaintr_core::{BuiltinProfile, convert_pixels};

use super::*;
use crate::session::ActiveSession;

const SIZE: (u32, u32) = (16, 16);

/// A picture of saturated and mid-tone colors, in the space of `profile`.
fn picture(profile: &[u8]) -> io::Result<Document> {
    let mut document = Document::new(SIZE.0, SIZE.1)?;
    let pixels: Vec<Pixel> = (0..SIZE.0 * SIZE.1)
        .map(|i| {
            let [r, g, b, _] = (i + 9).wrapping_mul(2_654_435_761).to_le_bytes();
            Pixel([40 + r / 2, 40 + g / 2, 40 + b / 2, 255])
        })
        .collect();
    document.swap_layer_pixels(0, &mut pixels.into())?;
    document.assign_profile(profile)?;
    Ok(document)
}

/// What `pixels` in the space of `from` look like in the space of `to`.
fn looked_like(pixels: &[Pixel], from: &[u8], to: &[u8]) -> io::Result<Vec<Pixel>> {
    let mut converted = pixels.to_vec();
    convert_pixels(&mut converted, SIZE.0 as usize, from, to)?;
    Ok(converted)
}

/// Copies the picture of a document in `from`, and pastes it into a new tab in
/// `into`. Returns the app and the pixels floating over the second document.
fn pasted(from: &[u8], into: &[u8]) -> io::Result<(TestDriver, Vec<Pixel>)> {
    let mut driver = TestDriver::new(picture(from)?);
    driver.app.copy_to_clipboard(false, false);
    driver
        .app
        .open_in_new_tab(picture(into)?, "target.png".into(), None);
    driver.app.paste_from_clipboard(false, 8192);
    let Some(ActiveSession::Transform(transform)) = &driver.app.tab().session else {
        panic!("the paste is a session");
    };
    let floating = transform.floating.as_ref().expect("floating pixels");
    let pixels = floating.pixels.clone();
    Ok((driver, pixels))
}

#[test]
fn a_paste_into_another_space_is_converted_with_a_message() -> io::Result<()> {
    let p3 = BuiltinProfile::DisplayP3.bytes();
    let original = picture(p3)?.layer_pixels(0).unwrap().to_vec();
    let (driver, pixels) = pasted(p3, &[])?;
    let expected = looked_like(&original, p3, &[])?;
    assert_eq!(pixels, expected);
    assert_ne!(pixels, original);
    let (message, _) = driver.app.notice.clone().expect("a notice");
    assert_eq!(message, tr("color-profile-converted-paste"));
    Ok(())
}

#[test]
fn a_paste_into_the_same_space_changes_nothing_and_says_nothing() -> io::Result<()> {
    for profile in [&[][..], BuiltinProfile::AdobeRgb.bytes()] {
        let original = picture(profile)?.layer_pixels(0).unwrap().to_vec();
        let (driver, pixels) = pasted(profile, profile)?;
        assert_eq!(pixels, original);
        assert!(driver.app.notice.is_none());
    }
    Ok(())
}

#[test]
fn pixels_from_other_programs_are_srgb() -> io::Result<()> {
    // A document in Display P3 receives what has no profile: it counts as sRGB.
    let p3 = BuiltinProfile::DisplayP3.bytes();
    let source = picture(&[])?.layer_pixels(0).unwrap().to_vec();
    let mut driver = TestDriver::new(picture(p3)?);
    driver.app.clipboard.put(clipboard::Image {
        size: SIZE,
        origin: (0, 0),
        pixels: source.clone(),
    });
    driver.app.paste_from_clipboard(false, 8192);
    let Some(ActiveSession::Transform(transform)) = &driver.app.tab().session else {
        panic!("the paste is a session");
    };
    let pixels = &transform.floating.as_ref().unwrap().pixels;
    assert_eq!(pixels, &looked_like(&source, &[], p3)?);
    Ok(())
}

#[test]
fn a_paste_as_a_new_image_keeps_the_colors_it_was_copied_with() -> io::Result<()> {
    let p3 = BuiltinProfile::DisplayP3.bytes();
    let original = picture(p3)?.layer_pixels(0).unwrap().to_vec();
    let mut driver = TestDriver::new(picture(p3)?);
    driver.app.copy_to_clipboard(false, false);
    driver.app.paste_new_document(&driver.ctx);
    let document = &driver.app.tab().editor.document;
    assert_eq!(document.metadata().color_profile, p3);
    assert_eq!(document.layer_pixels(0), Some(&original[..]));
    Ok(())
}

#[test]
fn an_imported_layer_is_converted_to_the_document_with_a_message() -> io::Result<()> {
    let p3 = BuiltinProfile::DisplayP3.bytes();
    let original = picture(p3)?.layer_pixels(0).unwrap().to_vec();
    let directory = std::env::temp_dir().join(format!("openpaintr-import-{}", std::process::id()));
    std::fs::create_dir_all(&directory)?;
    let path = directory.join("p3.pdn");
    let mut bytes = Vec::new();
    picture(p3)?.write_pdn(&mut bytes)?;
    std::fs::write(&path, &bytes)?;

    let mut driver = TestDriver::new(picture(&[])?);
    driver.app.import_layer(&driver.ctx.clone(), &path);
    let _ = driver.app.settle_file_io(&driver.ctx);
    std::fs::remove_dir_all(&directory)?;

    let document = &driver.app.tab().editor.document;
    assert_eq!(document.layer_count(), 2);
    assert_eq!(
        document.layer_pixels(1),
        Some(&looked_like(&original, p3, &[])?[..])
    );
    assert!(document.metadata().color_profile.is_empty());
    let (message, _) = driver.app.notice.clone().expect("a notice");
    assert_eq!(message, tr("color-profile-converted-import"));
    Ok(())
}
