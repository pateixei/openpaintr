//! What each image format writes, as read back, and what it says is lost. That
//! other programs read these files is checked by
//! `scripts/check_written_images.py`.

use std::{
    io::{self, Cursor},
    path::Path,
    sync::Arc,
};

use openpaintr_codecs::{
    CancelToken, Codec, Decoded, Job, Loss, OptionKind, Options, Registry, Value,
};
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
        ("openpaintr.webp", "webp/animated.webp"),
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

#[test]
fn webp_writes_lossless_quality_effort_and_presets() -> io::Result<()> {
    let webp = codec("openpaintr.webp");
    let document = sample()?;
    // Lossless keeps every pixel and its transparency.
    let exact = write(&*webp, &document, &[("lossless", "true")])?;
    let decoded = read(&*webp, &exact)?;
    assert_eq!(decoded.losses, []);
    assert_eq!(decoded.document.layer_count(), 1);
    assert_eq!(worst(&decoded.document, |pixel| pixel)?, 0);
    // Lossy keeps transparency exactly and the colors closely.
    let lossy = write(&*webp, &document, &[])?;
    assert!(worst(&read(&*webp, &lossy)?.document, |pixel| pixel)? <= 12);
    let small = write(&*webp, &document, &[("quality", "0")])?;
    assert!(small.len() < lossy.len(), "{} {}", small.len(), lossy.len());
    // Each preset and effort writes a file that opens.
    for preset in ["default", "picture", "photo", "drawing", "icon", "text"] {
        for effort in ["0", "9"] {
            let bytes = write(&*webp, &document, &[("preset", preset), ("effort", effort)])?;
            assert!(
                worst(&read(&*webp, &bytes)?.document, |pixel| pixel)? <= 16,
                "{preset} {effort}"
            );
        }
    }
    // WebP holds no resolution.
    assert_eq!(
        losses(&*webp, &document, &[]),
        [Loss::LayersMerged, Loss::Lossy, Loss::Resolution]
    );
    assert_eq!(
        losses(&*webp, &document, &[("lossless", "true")]),
        [Loss::LayersMerged, Loss::Resolution]
    );
    Ok(())
}

#[test]
fn dds_writes_each_pixel_format_mipmaps_and_cube_maps() -> io::Result<()> {
    let dds = codec("openpaintr.dds");
    let document = sample()?;
    let OptionKind::Choice { choices, .. } = dds
        .options()
        .iter()
        .find(|spec| spec.key == "format")
        .expect("format")
        .kind
    else {
        panic!("a choice");
    };
    for choice in choices {
        let bytes = write(&*dds, &document, &[("format", choice.value)])?;
        let decoded = read(&*dds, &bytes)?;
        assert_eq!(decoded.document.dimensions(), SIDE, "{}", choice.value);
        // Uncompressed 8-bit formats with alpha keep every pixel.
        if ["bgra8", "rgba8", "bgra8-srgb", "rgba8-srgb"].contains(&choice.value) {
            assert_eq!(
                worst(&decoded.document, |pixel| pixel)?,
                0,
                "{}",
                choice.value
            );
            assert!(!losses(&*dds, &document, &[("format", choice.value)]).contains(&Loss::Lossy));
        }
    }
    // BC1 keeps one bit of transparency, BC3 all of it; both are lossy.
    assert_eq!(
        losses(&*dds, &document, &[]),
        [
            Loss::LayersMerged,
            Loss::Resolution,
            Loss::TransparencyReduced,
            Loss::Lossy
        ]
    );
    assert_eq!(
        losses(&*dds, &document, &[("format", "bc3")]),
        [Loss::LayersMerged, Loss::Resolution, Loss::Lossy]
    );
    assert!(losses(&*dds, &document, &[("format", "bgrx8")]).contains(&Loss::TransparencyRemoved));
    // Mipmaps add levels; opening reads the full-size one and says so.
    let plain = write(&*dds, &document, &[("format", "bgra8")])?;
    for filter in ["bicubic", "bilinear", "lanczos", "fant", "nearest"] {
        let mipmapped = write(
            &*dds,
            &document,
            &[("format", "bgra8"), ("mipmaps", "true"), ("filter", filter)],
        )?;
        assert!(mipmapped.len() > plain.len() * 5 / 4, "{filter}");
        let decoded = read(&*dds, &mipmapped)?;
        assert_eq!(decoded.losses, [Loss::Mipmaps]);
        assert_eq!(worst(&decoded.document, |pixel| pixel)?, 0);
    }
    // Speed and error metric change BC7 and BC1.
    let slow = write(&*dds, &document, &[("format", "bc7"), ("speed", "slow")])?;
    let fast = write(&*dds, &document, &[("format", "bc7"), ("speed", "fast")])?;
    assert!(
        worst(&read(&*dds, &slow)?.document, |p| p)?
            <= worst(&read(&*dds, &fast)?.document, |p| p)?
    );
    let uniform = write(&*dds, &document, &[("metric", "uniform")])?;
    assert_ne!(uniform, write(&*dds, &document, &[])?);
    // A cube map needs a 4 x 3 cross.
    let cancel = CancelToken::new();
    let mut options = Options::defaults(dds.options());
    options.set(dds.options(), "cube", Value::Toggle(true))?;
    let square = Document::from_pixels(8, 8, vec![Pixel([1, 2, 3, 255]); 64], None)?;
    assert!(
        dds.encode(&square, &options, &mut Vec::new(), &Job::new(&cancel))
            .is_err()
    );
    let cross = Document::from_pixels(16, 12, vec![Pixel([9, 99, 199, 255]); 16 * 12], None)?;
    let cube = write(&*dds, &cross, &[("format", "bgra8"), ("cube", "true")])?;
    let opened = read(&*dds, &cube)?.document;
    assert_eq!(opened.dimensions(), (16, 12));
    Ok(())
}

#[test]
fn jxl_writes_lossless_quality_and_effort() -> io::Result<()> {
    let jxl = codec("openpaintr.jxl");
    let document = sample()?;
    let exact = write(&*jxl, &document, &[("lossless", "true")])?;
    let decoded = read(&*jxl, &exact)?;
    assert_eq!(decoded.losses, []);
    assert_eq!(worst(&decoded.document, |pixel| pixel)?, 0);
    let lossy = write(&*jxl, &document, &[])?;
    // Quality 90 moves one saturated corner pixel of this small image by 33
    // levels; the mean difference is about 1.
    assert!(worst(&read(&*jxl, &lossy)?.document, |pixel| pixel)? <= 40);
    let small = write(&*jxl, &document, &[("quality", "0")])?;
    assert!(small.len() < lossy.len(), "{} {}", small.len(), lossy.len());
    // The full encoder honors the effort.
    let quick = write(&*jxl, &document, &[("effort", "1")])?;
    let thorough = write(&*jxl, &document, &[("effort", "9")])?;
    assert_ne!(quick, thorough);
    assert!(worst(&read(&*jxl, &thorough)?.document, |pixel| pixel)? <= 40);
    assert_eq!(
        losses(&*jxl, &document, &[]),
        [Loss::LayersMerged, Loss::Lossy, Loss::Resolution]
    );
    assert_eq!(
        losses(&*jxl, &document, &[("lossless", "true")]),
        [Loss::LayersMerged, Loss::Resolution]
    );
    Ok(())
}

#[test]
fn jxr_writes_quality_and_bit_depth() -> io::Result<()> {
    let jxr = codec("openpaintr.jxr");
    let document = sample()?;
    // Quality 100 is lossless, as in Windows' encoder.
    let exact = write(&*jxr, &document, &[("quality", "100")])?;
    assert_eq!(worst(&read(&*jxr, &exact)?.document, |pixel| pixel)?, 0);
    let lossy = write(&*jxr, &document, &[])?;
    assert!(worst(&read(&*jxr, &lossy)?.document, |pixel| pixel)? <= 12);
    let small = write(&*jxr, &document, &[("quality", "0")])?;
    assert!(small.len() < lossy.len(), "{} {}", small.len(), lossy.len());
    // 24 bits flattens transparency onto white; 32 and Auto keep it.
    let flat = read(
        &*jxr,
        &write(&*jxr, &document, &[("quality", "100"), ("depth", "24")])?,
    )?;
    assert!(worst(&flat.document, over([255, 255, 255]))? <= 1);
    for depth in ["32", "auto"] {
        let kept = write(&*jxr, &document, &[("quality", "100"), ("depth", depth)])?;
        assert_eq!(
            worst(&read(&*jxr, &kept)?.document, |pixel| pixel)?,
            0,
            "{depth}"
        );
    }
    assert_eq!(
        losses(&*jxr, &document, &[]),
        [Loss::LayersMerged, Loss::Lossy]
    );
    assert_eq!(
        losses(&*jxr, &document, &[("quality", "100"), ("depth", "24")]),
        [Loss::LayersMerged, Loss::TransparencyRemoved]
    );
    Ok(())
}

#[test]
fn dds_layouts_without_alpha_store_the_colors_opaque_as_previewed() -> io::Result<()> {
    let dds = codec("openpaintr.dds");
    let document = sample()?;
    for format in ["bgrx8", "bgr8", "bgrx8-srgb"] {
        let options = [("format", format)];
        let decoded = read(&*dds, &write(&*dds, &document, &options)?)?;
        let opaque = |pixel: Pixel| Pixel([pixel.0[0], pixel.0[1], pixel.0[2], 255]);
        assert_eq!(worst(&decoded.document, opaque)?, 0, "{format}");
        let mut previewed = document.composite()?;
        let mut chosen = Options::defaults(dds.options());
        let spec = dds.options().iter().find(|spec| spec.key == "format");
        chosen.set(
            dds.options(),
            "format",
            spec.expect("format").parse(format)?,
        )?;
        dds.preview(&chosen, &mut previewed);
        assert_eq!(previewed, decoded.document.composite()?, "{format}");
    }
    Ok(())
}

#[test]
fn jxr_previews_24_bits_flattened_as_written() -> io::Result<()> {
    let jxr = codec("openpaintr.jxr");
    let document = sample()?;
    let set = [("quality", "100"), ("depth", "24")];
    let written = read(&*jxr, &write(&*jxr, &document, &set)?)?.document;
    let mut options = Options::defaults(jxr.options());
    for (key, text) in set {
        let spec = jxr.options().iter().find(|spec| spec.key == key);
        options.set(jxr.options(), key, spec.expect("option").parse(text)?)?;
    }
    let mut previewed = document.composite()?;
    jxr.preview(&options, &mut previewed);
    let largest = previewed
        .iter()
        .zip(written.composite()?)
        .flat_map(|(a, b)| (0..4).map(move |c| a.0[c].abs_diff(b.0[c])))
        .max();
    assert!(largest <= Some(1), "{largest:?}");
    Ok(())
}

#[test]
fn jxr_decode_does_not_copy_image_into_exif() -> io::Result<()> {
    let jxr = codec("openpaintr.jxr");
    let document = sample()?;
    let encoded = write(&*jxr, &document, &[("quality", "100")])?;
    let decoded = read(&*jxr, &encoded)?;
    assert!(
        decoded.document.metadata().exif.is_empty(),
        "JXR decode must not attach raw container bytes as EXIF"
    );
    Ok(())
}

#[test]
fn dds_one_bit_alpha_only_warns_on_partial_alpha() -> io::Result<()> {
    let dds = codec("openpaintr.dds");
    let mut binary = Document::new(4, 4)?;
    binary.set_pixel(0, 0, 0, Pixel([200, 100, 50, 0]))?;
    binary.set_pixel(0, 1, 0, Pixel([200, 100, 50, 255]))?;
    for format in ["bc1", "bgr5a1"] {
        assert!(
            !losses(&*dds, &binary, &[("format", format)]).contains(&Loss::TransparencyReduced),
            "{format} must not warn when alpha is strictly 0 or 255"
        );
    }

    let mut partial = Document::new(4, 4)?;
    partial.set_pixel(0, 0, 0, Pixel([200, 100, 50, 128]))?;
    for format in ["bc1", "bgr5a1"] {
        assert!(
            losses(&*dds, &partial, &[("format", format)]).contains(&Loss::TransparencyReduced),
            "{format} must warn when partial alpha is quantized to 1 bit"
        );
    }
    assert!(
        !losses(&*dds, &partial, &[("format", "bc7")])
            .iter()
            .any(|loss| matches!(loss, Loss::TransparencyRemoved | Loss::TransparencyReduced)),
        "bc7 preserves full alpha"
    );
    Ok(())
}

#[test]
fn jxl_quality_100_is_not_lossy_and_max_side_matches_jflib() -> io::Result<()> {
    let jxl = codec("openpaintr.jxl");
    assert_eq!(jxl.format().capabilities.max_side, Some(65535));
    let document = sample()?;
    assert!(
        !losses(&*jxl, &document, &[("quality", "100")]).contains(&Loss::Lossy),
        "quality 100 encodes losslessly in JXL"
    );
    Ok(())
}

#[test]
fn dds_dxt2_premultiplied_alpha_decodes_to_straight_rgba() -> io::Result<()> {
    let dds = codec("openpaintr.dds");
    // Minimal 4x4 DXT2 (premultiplied alpha) DDS: 128-byte header + 16-byte block.
    let mut bytes = vec![0_u8; 128 + 16];
    bytes[0..4].copy_from_slice(b"DDS ");
    bytes[4..8].copy_from_slice(&124_u32.to_le_bytes()); // dwSize
    bytes[8..12].copy_from_slice(&0x1007_u32.to_le_bytes()); // CAPS | HEIGHT | WIDTH | PIXELFORMAT
    bytes[12..16].copy_from_slice(&4_u32.to_le_bytes()); // dwHeight
    bytes[16..20].copy_from_slice(&4_u32.to_le_bytes()); // dwWidth
    bytes[76..80].copy_from_slice(&32_u32.to_le_bytes()); // ddspf.dwSize
    bytes[80..84].copy_from_slice(&4_u32.to_le_bytes()); // DDPF_FOURCC
    bytes[84..88].copy_from_slice(b"DXT2");
    bytes[108..112].copy_from_slice(&0x1000_u32.to_le_bytes()); // DDSCAPS_TEXTURE
    // Explicit 4-bit alpha block: 0x88 -> alpha ~136 (~53% opaque) for every pixel.
    bytes[128..136].fill(0x88);
    // Color block: c0 = c1 = RGB565(16, 0, 0) (~50% red premultiplied) => straight red ~255.
    let color0: u16 = 16 << 11;
    bytes[136..138].copy_from_slice(&color0.to_le_bytes());
    bytes[138..140].copy_from_slice(&color0.to_le_bytes());
    let decoded = read(&*dds, &bytes)?;
    let pixel = decoded.document.composite()?[0];
    assert_eq!(pixel.0[3], 0x88);
    assert!(
        pixel.0[0] >= 220,
        "premultiplied DXT2 red channel should be unpremultiplied, got {pixel:?}"
    );
    Ok(())
}

#[test]
fn dds_dx10_texture_array_reports_mipmaps_loss() -> io::Result<()> {
    let dds = codec("openpaintr.dds");
    // Minimal 1x1 DX10 B8G8R8A8_UNORM texture array with arraySize = 2 (no mipmaps).
    let mut bytes = vec![0_u8; 128 + 20 + 8];
    bytes[0..4].copy_from_slice(b"DDS ");
    bytes[4..8].copy_from_slice(&124_u32.to_le_bytes());
    bytes[8..12].copy_from_slice(&0x1007_u32.to_le_bytes());
    bytes[12..16].copy_from_slice(&1_u32.to_le_bytes());
    bytes[16..20].copy_from_slice(&1_u32.to_le_bytes());
    bytes[76..80].copy_from_slice(&32_u32.to_le_bytes());
    bytes[80..84].copy_from_slice(&4_u32.to_le_bytes());
    bytes[84..88].copy_from_slice(b"DX10");
    bytes[108..112].copy_from_slice(&0x1000_u32.to_le_bytes());
    // DX10 extended header: dxgiFormat = 87 (B8G8R8A8_UNORM), resourceDimension = 3 (2D), arraySize = 2.
    bytes[128..132].copy_from_slice(&87_u32.to_le_bytes());
    bytes[132..136].copy_from_slice(&3_u32.to_le_bytes());
    bytes[140..144].copy_from_slice(&2_u32.to_le_bytes());
    bytes[148..156].copy_from_slice(&[10, 20, 30, 255, 40, 50, 60, 255]);
    let decoded = read(&*dds, &bytes)?;
    assert!(
        decoded.losses.contains(&Loss::Mipmaps),
        "DDS texture array must report Loss::Mipmaps, got {:?}",
        decoded.losses
    );
    Ok(())
}

#[test]
fn webp_and_jxl_losses_report_stale_preview_and_maker_note() -> io::Result<()> {
    // 1. MakerNote: build an EXIF block through TIFF so it matches the rebuilt layout.
    let mut exif_maker = Vec::new();
    exif_maker.extend_from_slice(b"II");
    exif_maker.extend_from_slice(&42_u16.to_le_bytes());
    exif_maker.extend_from_slice(&8_u32.to_le_bytes());
    exif_maker.extend_from_slice(&1_u16.to_le_bytes());
    exif_maker.extend_from_slice(&0x8769_u16.to_le_bytes()); // ExifIFD
    exif_maker.extend_from_slice(&4_u16.to_le_bytes());
    exif_maker.extend_from_slice(&1_u32.to_le_bytes());
    exif_maker.extend_from_slice(&26_u32.to_le_bytes());
    exif_maker.extend_from_slice(&0_u32.to_le_bytes());
    exif_maker.extend_from_slice(&1_u16.to_le_bytes());
    exif_maker.extend_from_slice(&0x927C_u16.to_le_bytes()); // MakerNote
    exif_maker.extend_from_slice(&7_u16.to_le_bytes());
    exif_maker.extend_from_slice(&8_u32.to_le_bytes());
    exif_maker.extend_from_slice(&44_u32.to_le_bytes());
    exif_maker.extend_from_slice(&0_u32.to_le_bytes());
    exif_maker.extend_from_slice(b"MAKER001");

    let mut maker_doc = Document::new(4, 4)?;
    maker_doc.set_metadata(openpaintr_core::Metadata {
        exif: exif_maker,
        ..Default::default()
    })?;
    let tiff = codec("openpaintr.tiff");
    let from_tiff = read(&*tiff, &write(&*tiff, &maker_doc, &[])?)?.document;

    // 2. StalePreview: IFD1 with non-JPEG thumbnail (Compression=1 + StripOffsets=0x0111)
    //    on a document whose picture changed since opening.
    let mut exif_thumb = Vec::new();
    exif_thumb.extend_from_slice(b"II");
    exif_thumb.extend_from_slice(&42_u16.to_le_bytes());
    exif_thumb.extend_from_slice(&8_u32.to_le_bytes());
    // IFD0 at 8: 1 entry (ImageWidth), next IFD1 at 26.
    exif_thumb.extend_from_slice(&1_u16.to_le_bytes());
    exif_thumb.extend_from_slice(&0x0100_u16.to_le_bytes());
    exif_thumb.extend_from_slice(&4_u16.to_le_bytes());
    exif_thumb.extend_from_slice(&1_u32.to_le_bytes());
    exif_thumb.extend_from_slice(&4_u32.to_le_bytes());
    exif_thumb.extend_from_slice(&26_u32.to_le_bytes());
    // IFD1 at 26: Compression=1 (uncompressed) + StripOffsets=56.
    exif_thumb.extend_from_slice(&2_u16.to_le_bytes());
    exif_thumb.extend_from_slice(&0x0103_u16.to_le_bytes());
    exif_thumb.extend_from_slice(&3_u16.to_le_bytes());
    exif_thumb.extend_from_slice(&1_u32.to_le_bytes());
    exif_thumb.extend_from_slice(&1_u32.to_le_bytes());
    exif_thumb.extend_from_slice(&0x0111_u16.to_le_bytes());
    exif_thumb.extend_from_slice(&4_u16.to_le_bytes());
    exif_thumb.extend_from_slice(&1_u32.to_le_bytes());
    exif_thumb.extend_from_slice(&56_u32.to_le_bytes());
    exif_thumb.extend_from_slice(&0_u32.to_le_bytes());
    exif_thumb.extend_from_slice(&[0_u8; 4]);

    let mut stale_doc = Document::new(4, 4)?;
    stale_doc.set_metadata(openpaintr_core::Metadata {
        exif: exif_thumb,
        ..Default::default()
    })?;
    stale_doc.mark_source_picture();
    stale_doc.set_pixel(0, 0, 0, Pixel([200, 100, 50, 255]))?;

    for id in ["openpaintr.webp", "openpaintr.jxl"] {
        let maker_losses = losses(&*codec(id), &from_tiff, &[]);
        assert!(
            maker_losses.contains(&Loss::MakerNote),
            "{id} must report Loss::MakerNote, got {maker_losses:?}"
        );
        let stale_losses = losses(&*codec(id), &stale_doc, &[]);
        assert!(
            stale_losses.contains(&Loss::StalePreview),
            "{id} must report Loss::StalePreview, got {stale_losses:?}"
        );
    }
    Ok(())
}
