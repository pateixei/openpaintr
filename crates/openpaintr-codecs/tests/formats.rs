//! What each image format writes, as read back, and what it says is lost. That
//! other programs read these files is checked by
//! `scripts/check_written_images.py`.

use std::{
    io::{self, Cursor},
    path::Path,
    sync::Arc,
};

use openpaintr_codecs::{CancelToken, Codec, Decoded, Job, Loss, Options, Registry};
use openpaintr_core::{Document, Pixel};

const SIDE: (u32, u32) = (32, 24);

/// A reference image.
fn fixture(name: &str) -> io::Result<Vec<u8>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/images");
    std::fs::read(root.join(name))
}

/// Two layers, 300 x 150 DPI, opaque on the left and half transparent in the
/// right half, with smooth colors that survive lossy compression.
fn sample() -> io::Result<Document> {
    let mut pixels = Vec::new();
    for y in 0..SIDE.1 {
        for x in 0..SIDE.0 {
            let alpha = if x < SIDE.0 / 2 { 255 } else { 128 };
            pixels.push(Pixel([(x * 7) as u8, (y * 9) as u8, 120, alpha]));
        }
    }
    let mut document = Document::from_pixels(SIDE.0, SIDE.1, pixels, Some((300.0, 150.0)))?;
    document.add_layer("Empty")?;
    Ok(document)
}

fn codec(id: &str) -> Arc<dyn Codec> {
    Registry::builtin().shared(id).expect("built in")
}

/// Writes `document` with the options set from text.
fn write(codec: &dyn Codec, document: &Document, set: &[(&str, &str)]) -> io::Result<Vec<u8>> {
    let mut options = Options::defaults(codec.options());
    for (key, text) in set {
        let spec = codec
            .options()
            .iter()
            .find(|spec| spec.key == *key)
            .expect("option");
        options.set(codec.options(), key, spec.parse(text)?)?;
    }
    let cancel = CancelToken::new();
    let mut bytes = Vec::new();
    codec.encode(document, &options, &mut bytes, &Job::new(&cancel))?;
    Ok(bytes)
}

fn read(codec: &dyn Codec, bytes: &[u8]) -> io::Result<Decoded> {
    let cancel = CancelToken::new();
    codec.decode(&mut Cursor::new(bytes), &Job::new(&cancel))
}

fn losses(codec: &dyn Codec, document: &Document, set: &[(&str, &str)]) -> Vec<Loss> {
    let mut options = Options::defaults(codec.options());
    for (key, text) in set {
        let spec = codec.options().iter().find(|spec| spec.key == *key);
        let value = spec.expect("option").parse(text).expect("value");
        options.set(codec.options(), key, value).expect("set");
    }
    codec.losses(document, &options)
}

/// The largest difference of a channel between the pixels and what is expected.
fn worst(document: &Document, expected: impl Fn(Pixel) -> Pixel) -> io::Result<u8> {
    let source = sample()?.composite()?;
    Ok(document
        .composite()?
        .iter()
        .zip(source)
        .flat_map(|(found, source)| {
            let wanted = expected(source);
            (0..4).map(move |channel| found.0[channel].abs_diff(wanted.0[channel]))
        })
        .max()
        .unwrap_or_default())
}

fn over(background: [u8; 3]) -> impl Fn(Pixel) -> Pixel {
    let [red, green, blue] = background;
    move |pixel| {
        if pixel.0[3] < 255 {
            pixel.over(Pixel([red, green, blue, 255]), 255)
        } else {
            pixel
        }
    }
}

fn close_resolution(document: &Document) {
    let (x, y) = document.resolution_dpi();
    assert!(
        (x - 300.0).abs() < 0.5 && (y - 150.0).abs() < 0.5,
        "{x} x {y}"
    );
}

#[test]
fn jpeg_writes_its_quality_color_detail_and_background() -> io::Result<()> {
    let jpeg = codec("openpaintr.jpeg");
    let document = sample()?;
    let best = write(&*jpeg, &document, &[("quality", "100"), ("chroma", "444")])?;
    let decoded = read(&*jpeg, &best)?;
    assert_eq!(decoded.losses, []);
    assert_eq!(decoded.document.layer_count(), 1);
    close_resolution(&decoded.document);
    // Behind transparency, white unless chosen.
    assert!(worst(&decoded.document, over([255, 255, 255]))? <= 4);
    let dark = write(
        &*jpeg,
        &document,
        &[
            ("quality", "100"),
            ("chroma", "444"),
            ("background", "#102030"),
        ],
    )?;
    assert!(worst(&read(&*jpeg, &dark)?.document, over([16, 32, 48]))? <= 4);
    let small = write(&*jpeg, &document, &[("quality", "10")])?;
    assert!(
        small.len() < best.len() / 2,
        "{} {}",
        small.len(),
        best.len()
    );
    let detail = |chroma| write(&*jpeg, &document, &[("chroma", chroma)]);
    assert!(detail("420")?.len() < detail("444")?.len());
    assert_eq!(
        losses(&*jpeg, &document, &[]),
        [Loss::LayersMerged, Loss::TransparencyRemoved, Loss::Lossy]
    );
    Ok(())
}

#[test]
fn bmp_and_tga_write_32_or_24_bits() -> io::Result<()> {
    let document = sample()?;
    for (id, keeps_resolution) in [("openpaintr.bmp", true), ("openpaintr.tga", false)] {
        let format = codec(id);
        let full = write(&*format, &document, &[])?;
        let decoded = read(&*format, &full)?;
        assert_eq!(decoded.losses, [], "{id}");
        assert_eq!(decoded.document.composite()?, document.composite()?, "{id}");
        if keeps_resolution {
            close_resolution(&decoded.document);
        }
        let set = [("depth", "24"), ("background", "#102030")];
        let opaque = write(&*format, &document, &set)?;
        assert!(opaque.len() < full.len(), "{id}");
        assert_eq!(
            worst(&read(&*format, &opaque)?.document, over([16, 32, 48]))?,
            0,
            "{id}"
        );
        let resolution = (!keeps_resolution).then_some(Loss::Resolution);
        let common: Vec<_> = [Loss::LayersMerged].into_iter().chain(resolution).collect();
        assert_eq!(losses(&*format, &document, &[]), common, "{id}");
        let mut with_depth = common;
        with_depth.push(Loss::TransparencyRemoved);
        assert_eq!(losses(&*format, &document, &set), with_depth, "{id}");
    }
    // Runs of one color shrink with run-length encoding.
    let tga = codec("openpaintr.tga");
    let mut flat = Document::new(40, 30)?;
    flat.fill_layer(0, Pixel([9, 8, 7, 255]))?;
    let packed = write(&*tga, &flat, &[])?;
    let plain = write(&*tga, &flat, &[("rle", "false")])?;
    assert!(
        packed.len() * 4 < plain.len(),
        "{} {}",
        packed.len(),
        plain.len()
    );
    assert_eq!(
        read(&*tga, &plain)?.document.composite()?,
        flat.composite()?
    );
    Ok(())
}

#[test]
fn tiff_writes_each_compression() -> io::Result<()> {
    let tiff = codec("openpaintr.tiff");
    let mut document = sample()?;

    // Runs of equal bytes, which every compression shrinks, PackBits included.
    document.fill_layer(1, Pixel([255, 255, 255, 255]))?;
    let plain = write(&*tiff, &document, &[("compression", "none")])?;
    let mut sizes = Vec::new();
    for compression in ["lzw", "deflate", "packbits"] {
        let packed = write(&*tiff, &document, &[("compression", compression)])?;
        assert!(packed.len() < plain.len(), "{compression}");
        let decoded = read(&*tiff, &packed)?;
        assert_eq!(decoded.document.composite()?, document.composite()?);
        close_resolution(&decoded.document);
        sizes.push(packed);
    }
    assert_ne!(sizes[0], sizes[1]);
    assert_ne!(sizes[0], sizes[2]);
    assert_eq!(
        write(&*tiff, &document, &[])?,
        write(&*tiff, &document, &[("compression", "lzw")])?
    );
    assert_eq!(
        read(&*tiff, &plain)?.document.composite()?,
        document.composite()?
    );
    assert_eq!(losses(&*tiff, &document, &[]), [Loss::LayersMerged]);
    Ok(())
}

#[test]
fn tiff_says_what_it_did_not_open() -> io::Result<()> {
    let tiff = codec("openpaintr.tiff");
    let opened = |name: &str| read(&*tiff, &fixture(&format!("tif/{name}"))?);
    assert_eq!(opened("pages.tif")?.losses, [Loss::Pages]);
    assert_eq!(opened("gray16.tif")?.losses, [Loss::Depth]);
    assert_eq!(opened("rgb-lzw.tif")?.losses, []);
    let error = read(&*tiff, &fixture("refused/float.tif")?)
        .map(|_| ())
        .expect_err("floating point");
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    Ok(())
}

/// Writers may store few colors as a palette: transparency must survive it.
#[test]
fn few_colors_keep_their_transparency() -> io::Result<()> {
    let colors = [
        Pixel([255, 255, 255, 255]),
        Pixel([200, 30, 40, 255]),
        Pixel([200, 30, 40, 128]),
        Pixel([10, 90, 250, 1]),
        Pixel([0, 0, 0, 0]),
    ];
    // One color, two opaque ones, one with full transparency, and all of them.
    for used in [
        &colors[..1],
        &colors[..2],
        &[colors[0], colors[4]],
        &colors[2..3],
        &colors,
    ] {
        let pixels: Vec<_> = (0..24 * 8).map(|index| used[index % used.len()]).collect();
        let document = Document::from_pixels(24, 8, pixels, None)?;
        let expected = document.composite()?;
        for id in [
            "openpaintr.png",
            "openpaintr.bmp",
            "openpaintr.tga",
            "openpaintr.tiff",
        ] {
            let format = codec(id);
            let found = read(&*format, &write(&*format, &document, &[])?)?
                .document
                .composite()?;
            for (found, wanted) in found.iter().zip(&expected) {
                // The color of a transparent pixel is not seen.
                let same = found == wanted || (found.0[3] == 0 && wanted.0[3] == 0);
                assert!(same, "{id} {used:?}: {found:?} != {wanted:?}");
            }
        }
    }
    Ok(())
}

#[test]
fn gif_keeps_256_colors_and_one_bit_of_transparency() -> io::Result<()> {
    let gif = codec("openpaintr.gif");
    let document = sample()?;
    // The right half is half transparent: opaque at the default threshold, and
    // gone above it.
    for (threshold, alpha) in [("128", 255), ("129", 0), ("0", 255)] {
        let bytes = write(&*gif, &document, &[("threshold", threshold)])?;
        let found = read(&*gif, &bytes)?.document.composite()?;
        assert_eq!(found[0].0[3], 255, "{threshold}");
        assert_eq!(found[SIDE.0 as usize - 1].0[3], alpha, "{threshold}");
    }
    let dithered = |level| write(&*gif, &document, &[("dithering", level)]);
    assert_ne!(dithered("0")?, dithered("8")?);
    assert_eq!(
        losses(&*gif, &document, &[]),
        [
            Loss::LayersMerged,
            Loss::TransparencyReduced,
            Loss::Resolution,
            Loss::Colors
        ]
    );
    // Few colors are exact.
    let mut flat = Document::new(9, 9)?;
    flat.fill_layer(0, Pixel([12, 200, 99, 255]))?;
    let found = read(&*gif, &write(&*gif, &flat, &[])?)?;
    assert_eq!(found.document.composite()?, flat.composite()?);
    assert_eq!(found.losses, []);
    Ok(())
}

#[test]
fn png_writes_a_palette() -> io::Result<()> {
    let png = codec("openpaintr.png");
    let document = sample()?;
    let set = [("depth", "palette")];
    let indexed = write(&*png, &document, &set)?;
    // The header's color type: indexed.
    assert_eq!(indexed[25], 3);
    let found = read(&*png, &indexed)?.document.composite()?;
    assert!(found.iter().all(|pixel| matches!(pixel.0[3], 0 | 255)));
    assert_eq!(
        losses(&*png, &document, &set),
        [Loss::LayersMerged, Loss::TransparencyReduced, Loss::Colors]
    );
    // Few opaque colors and transparency are exact.
    let colors = [
        Pixel([255, 0, 0, 255]),
        Pixel([0, 0, 0, 0]),
        Pixel([1, 2, 3, 255]),
    ];
    let pixels: Vec<_> = (0..60).map(|index| colors[index % 3]).collect();
    let few = Document::from_pixels(10, 6, pixels, None)?;
    let found = read(&*png, &write(&*png, &few, &set)?)?
        .document
        .composite()?;
    for (found, wanted) in found.iter().zip(few.composite()?) {
        assert!(*found == wanted || (found.0[3] == 0 && wanted.0[3] == 0));
    }
    Ok(())
}

#[test]
fn animations_open_their_first_image_and_say_so() -> io::Result<()> {
    for (id, name) in [
        ("openpaintr.gif", "gif/animated.gif"),
        ("openpaintr.png", "png/animated.png"),
    ] {
        let format = codec(id);
        assert_eq!(
            read(&*format, &fixture(name)?)?.losses,
            [Loss::Animation],
            "{id}"
        );
    }
    let gif = codec("openpaintr.gif");
    assert_eq!(read(&*gif, &fixture("gif/static.gif")?)?.losses, []);
    Ok(())
}

#[test]
fn gif_reports_transparency_removed_when_threshold_is_zero() -> io::Result<()> {
    let gif = codec("openpaintr.gif");
    let document = sample()?;
    assert_eq!(
        losses(&*gif, &document, &[("threshold", "0")]),
        [
            Loss::LayersMerged,
            Loss::TransparencyRemoved,
            Loss::Resolution,
            Loss::Colors,
        ]
    );
    Ok(())
}
