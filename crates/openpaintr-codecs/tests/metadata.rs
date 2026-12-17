//! What a file holds besides its picture comes back from a save in its own
//! format, with the fields that describe the picture corrected, and goes to its
//! place in other formats. The files come from another implementation; see
//! `scripts/make_image_fixtures.py`.

use std::{
    fs,
    io::{self, Cursor},
    path::Path,
    sync::Arc,
};

use openpaintr_codecs::{CancelToken, Codec, Decoded, Job, Loss, Options, Registry, keeps};
use openpaintr_core::{Block, BlockPlace, Document, Metadata, Pixel};

const SIZE: (u32, u32) = (184, 136);
const MAKER: &[u8] = b"ACME maker note ";
const THREE: [(&str, &str); 3] = [
    ("openpaintr.jpeg", "full.jpg"),
    ("openpaintr.png", "full.png"),
    ("openpaintr.tiff", "full.tif"),
];

fn codec(id: &str) -> Arc<dyn Codec> {
    Registry::builtin().shared(id).expect("built in")
}

fn read(id: &str, bytes: &[u8]) -> io::Result<Decoded> {
    let cancel = CancelToken::new();
    codec(id).decode(&mut Cursor::new(bytes), &Job::new(&cancel))
}

fn open(id: &str, name: &str) -> io::Result<Decoded> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/images/metadata")
        .join(name);
    read(id, &fs::read(path)?)
}

fn options(id: &str) -> Options {
    Options::defaults(codec(id).options())
}

fn write(id: &str, document: &Document) -> io::Result<Vec<u8>> {
    let cancel = CancelToken::new();
    let mut bytes = Vec::new();
    codec(id).encode(document, &options(id), &mut bytes, &Job::new(&cancel))?;
    Ok(bytes)
}

fn losses(id: &str, document: &Document) -> Vec<Loss> {
    codec(id).losses(document, &options(id))
}

fn contains(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}

fn count(bytes: &[u8], part: &[u8]) -> usize {
    bytes.windows(part.len()).filter(|w| *w == part).count()
}

fn paint(document: &mut Document) -> io::Result<()> {
    for y in 0..40 {
        for x in 0..40 {
            document.set_pixel(0, x, y, Pixel([255, 0, 255, 255]))?;
        }
    }
    Ok(())
}

/// Takes the size of the first picture out of the table of pictures, which the
/// fixture writes in little-endian order.
fn first_size(metadata: &mut Metadata) -> usize {
    let table = metadata
        .blocks
        .iter_mut()
        .find(|block| block.data.starts_with(b"MPF\0II"))
        .expect("a table of pictures");
    let number =
        |data: &[u8], at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|i| data[at + i])) as usize;
    // The third entry of the directory gives the place of the pictures' table.
    let directory = 4 + number(&table.data, 8);
    let entries = 4 + number(&table.data, directory + 2 + 2 * 12 + 8);
    let size = number(&table.data, entries + 4);
    table.data[entries + 4..entries + 8].fill(0);
    size
}

/// The XMP packet with the orientation that saves make normal.
fn upright(xmp: &[u8]) -> Vec<u8> {
    String::from_utf8_lossy(xmp)
        .replace("Orientation=\"6\"", "Orientation=\"1\"")
        .into_bytes()
}

/// The metadata without the EXIF block, whose fields saves correct.
fn but_exif(metadata: &Metadata) -> Metadata {
    Metadata {
        exif: Vec::new(),
        ..metadata.clone()
    }
}

#[test]
fn jpeg_keeps_every_block_and_corrects_what_describes_the_picture() -> io::Result<()> {
    let first = open("openpaintr.jpeg", "full.jpg")?;
    assert_eq!(first.losses, []);
    // Stored sideways, it opens upright.
    assert_eq!(first.document.dimensions(), (SIZE.1, SIZE.0));
    assert!(first.document.has_source_picture());
    let before = first.document.metadata();
    assert!(!before.color_profile.is_empty() && !before.photoshop.is_empty());
    let trailer = |metadata: &Metadata| -> Vec<Block> {
        metadata
            .blocks
            .iter()
            .filter(|block| block.place == BlockPlace::Trailer)
            .cloned()
            .collect()
    };
    assert_eq!(trailer(before).len(), 1);
    // What JPEG never keeps, of which this document has none.
    let usual = [Loss::TransparencyRemoved, Loss::Lossy];
    assert_eq!(losses("openpaintr.jpeg", &first.document), usual);
    assert!(keeps(
        &*codec("openpaintr.jpeg"),
        &first.document,
        &options("openpaintr.jpeg")
    )?);

    let saved = write("openpaintr.jpeg", &first.document)?;
    let second = read("openpaintr.jpeg", &saved)?;
    assert_eq!(second.losses, []);
    assert_eq!(second.document.dimensions(), first.document.dimensions());
    let after = second.document.metadata();
    let mut wanted = but_exif(before);
    wanted.xmp = upright(&before.xmp);
    // The table of pictures states the size of the first, which is new.
    let mut found = but_exif(after);
    let new_size = first_size(&mut found);
    let old_size = first_size(&mut wanted);
    assert_eq!(found, wanted);
    assert_ne!(new_size, old_size);
    assert_eq!(&saved[new_size - 2..new_size], [0xff, 0xd9]);
    // The old thumbnail is gone, and the maker note and the block's size stay.
    assert_eq!(after.exif.len(), before.exif.len());
    assert_ne!(after.exif, before.exif);
    assert!(contains(&after.exif, MAKER));
    // The offsets of the further picture lead to it again: it and the data after
    // it follow the new picture unchanged.
    assert!(saved.ends_with(&trailer(before)[0].data));
    assert_eq!(count(&saved, MAKER), 1);
    // A save of what was saved changes no metadata.
    let third = read(
        "openpaintr.jpeg",
        &write("openpaintr.jpeg", &second.document)?,
    )?;
    let mut third = third.document.metadata().clone();
    let mut second = after.clone();
    first_size(&mut third);
    first_size(&mut second);
    assert_eq!(third, second);
    Ok(())
}

#[test]
fn changed_pictures_are_reported_where_previews_stay() -> io::Result<()> {
    let mut jpeg = open("openpaintr.jpeg", "full.jpg")?.document;
    let before = jpeg.metadata().exif.clone();
    paint(&mut jpeg)?;
    assert_eq!(
        losses("openpaintr.jpeg", &jpeg),
        [Loss::TransparencyRemoved, Loss::Lossy, Loss::StalePreview]
    );
    // A warning leaves the document saved.
    assert!(keeps(
        &*codec("openpaintr.jpeg"),
        &jpeg,
        &options("openpaintr.jpeg")
    )?);
    let saved = read("openpaintr.jpeg", &write("openpaintr.jpeg", &jpeg)?)?.document;
    assert_ne!(saved.metadata().exif, before);

    // Chunks that may not be copied after changes are left out, and said to be.
    let mut png = open("openpaintr.png", "full.png")?.document;
    assert_eq!(losses("openpaintr.png", &png), []);
    assert!(contains(&write("openpaintr.png", &png)?, b"prVTunsafe"));
    paint(&mut png)?;
    assert_eq!(losses("openpaintr.png", &png), [Loss::Metadata]);
    let saved = write("openpaintr.png", &png)?;
    assert!(!contains(&saved, b"prVT") && contains(&saved, b"prVtsafe"));
    Ok(())
}

#[test]
fn png_keeps_every_chunk_where_it_was() -> io::Result<()> {
    let first = open("openpaintr.png", "full.png")?;
    assert_eq!(first.losses, []);
    let saved = write("openpaintr.png", &first.document)?;
    let second = read("openpaintr.png", &saved)?;
    assert_eq!(second.losses, []);
    let (before, after) = (first.document.metadata(), second.document.metadata());
    let mut wanted = but_exif(before);
    wanted.xmp = upright(&before.xmp);
    assert_eq!(but_exif(after), wanted);
    assert!(contains(&after.exif, MAKER));
    for part in [
        &b"cICP"[..],
        b"tEXtAuthor\0someone",
        b"zTXtComment",
        b"tIME",
        b"tEXtLate\0after the pixels",
    ] {
        assert_eq!(count(&saved, part), 1, "{part:?}");
    }
    let pixels = saved.windows(4).position(|w| w == b"IDAT").expect("pixels");
    let late = saved.windows(4).rposition(|w| w == b"tEXt").expect("text");
    assert!(late > pixels);
    Ok(())
}

#[test]
fn tiff_keeps_its_descriptive_tags() -> io::Result<()> {
    let first = open("openpaintr.tiff", "full.tif")?;
    assert_eq!(first.losses, []);
    let saved = write("openpaintr.tiff", &first.document)?;
    let second = read("openpaintr.tiff", &saved)?;
    assert_eq!(second.losses, []);
    let before = first.document.metadata();
    let mut wanted = before.clone();
    wanted.xmp = upright(&before.xmp);
    assert_eq!(second.document.metadata(), &wanted);
    assert_eq!(second.document.composite()?, first.document.composite()?);
    for text in [
        &b"a description"[..],
        b"an artist",
        b"a copyright",
        b"private to a program",
    ] {
        assert!(contains(&saved, text), "{text:?}");
    }
    Ok(())
}

#[test]
fn metadata_goes_to_its_place_in_other_formats() -> io::Result<()> {
    let photo = open("openpaintr.jpeg", "full.jpg")?.document;
    let source = photo.metadata();
    for target in ["openpaintr.png", "openpaintr.tiff"] {
        // The other blocks have no place there; neither has a TIFF a thumbnail.
        let found = losses(target, &photo);
        assert!(found.contains(&Loss::Metadata), "{target}: {found:?}");
        assert!(!found.contains(&Loss::ColorProfile), "{target}");
        assert_eq!(
            found.contains(&Loss::MakerNote),
            target == "openpaintr.tiff"
        );
        assert!(!keeps(&*codec(target), &photo, &options(target))?);

        let saved = read(target, &write(target, &photo)?)?.document;
        let carried = saved.metadata();
        assert_eq!(carried.color_profile, source.color_profile, "{target}");
        assert!(contains(&carried.xmp, b"x:xmpmeta"), "{target}");
        assert!(contains(&carried.exif, MAKER), "{target}");
        assert!(contains(&carried.exif, b"Artist"), "{target}");
        // And back into a photograph.
        let back = read("openpaintr.jpeg", &write("openpaintr.jpeg", &saved)?)?.document;
        assert!(contains(&back.metadata().exif, MAKER), "{target}");
        assert_eq!(back.metadata().color_profile, source.color_profile);
    }
    for target in ["openpaintr.bmp", "openpaintr.tga", "openpaintr.gif"] {
        for (id, name) in THREE {
            let found = losses(target, &open(id, name)?.document);
            assert!(
                found.contains(&Loss::ColorProfile) && found.contains(&Loss::Metadata),
                "{name} to {target}: {found:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn fields_stored_by_paint_net_reach_other_formats() -> io::Result<()> {
    // The items Paint.NET stores, made by saving an EXIF block as PDN and taking
    // out the block itself, which only this program writes.
    let mut with_exif = open("openpaintr.jpeg", "full.jpg")?.document;
    let source = with_exif.metadata().exif.clone();
    assert!(contains(&source, MAKER));
    with_exif.set_metadata(Metadata {
        exif: source,
        ..Metadata::default()
    })?;
    let mut file = write("openpaintr.pdn", &with_exif)?;
    let name = b"openpaintr.metadata.exif";
    let at = file
        .windows(name.len())
        .position(|window| window == name)
        .expect("the block's item");
    // Renamed, it is some other program's item.
    file[at..at + 10].copy_from_slice(b"otherthing");

    let read = read("openpaintr.pdn", &file)?.document;
    assert!(!read.metadata().exif.is_empty());
    assert!(!read.has_unread_pdn_items());
    for (id, _) in THREE {
        assert!(!losses(id, &read).contains(&Loss::Metadata), "{id}");
        let saved = write(id, &read)?;
        if id != "openpaintr.tiff" {
            assert!(contains(&saved, MAKER), "{id}");
        }
        let again = self::read(id, &saved)?.document;
        assert!(
            !again.metadata().exif.is_empty() || id == "openpaintr.tiff",
            "{id}"
        );
    }
    Ok(())
}

#[test]
fn packets_that_passed_through_paint_net_reach_other_formats() -> io::Result<()> {
    let first = open("openpaintr.jpeg", "full.jpg")?.document;
    let before = first.metadata().clone();
    assert!(!before.xmp.is_empty() && !before.photoshop.is_empty());
    let mut file = write("openpaintr.pdn", &first)?;
    // Paint.NET drops the items under other names: renamed, they are unknown.
    while let Some(at) = file
        .windows(20)
        .position(|window| window == b"openpaintr.metadata.")
    {
        file[at..at + 10].copy_from_slice(b"otherthing");
    }
    let read = read("openpaintr.pdn", &file)?.document;
    assert_eq!(read.metadata().xmp, before.xmp);
    assert_eq!(read.metadata().iptc, before.iptc);
    assert_eq!(read.metadata().photoshop, before.photoshop);
    let saved = write("openpaintr.jpeg", &read)?;
    let again = self::read("openpaintr.jpeg", &saved)?.document;
    assert_eq!(again.metadata().xmp, upright(&before.xmp));
    assert_eq!(again.metadata().photoshop, before.photoshop);
    Ok(())
}

#[test]
fn webp_and_jxl_keep_the_profile_exif_and_xmp() -> io::Result<()> {
    for id in ["openpaintr.webp", "openpaintr.jxl"] {
        keeps_profile_exif_and_xmp(id)?;
    }
    Ok(())
}

fn keeps_profile_exif_and_xmp(id: &str) -> io::Result<()> {
    let first = open("openpaintr.png", "full.png")?.document;
    let source = first.metadata().clone();
    assert!(!source.color_profile.is_empty() && !source.exif.is_empty() && !source.xmp.is_empty());
    let saved = write(id, &first)?;
    let second = read(id, &saved)?;
    let kept = second.document.metadata();
    if id == "openpaintr.jxl" {
        // Lossy JPEG XL codes an sRGB profile as its built-in sRGB encoding,
        // as libjxl does: the colors mean the same, the bytes are not kept.
        assert!(kept.color_profile.is_empty());
    } else {
        assert_eq!(kept.color_profile, source.color_profile);
    }
    assert_eq!(kept.xmp, upright(&source.xmp));
    assert!(contains(&kept.exif, MAKER));
    // What the format has no place for is reported before saving.
    assert!(losses(id, &first).contains(&Loss::Metadata));
    // A document without metadata writes none.
    let plain = Document::from_pixels(2, 2, vec![Pixel([1, 2, 3, 255]); 4], None)?;
    let bare = read(id, &write(id, &plain)?)?.document;
    assert_eq!(bare.metadata(), &Metadata::default());
    Ok(())
}

#[test]
fn jxr_keeps_the_profile_xmp_and_resolution() -> io::Result<()> {
    let id = "openpaintr.jxr";
    let first = open("openpaintr.png", "full.png")?.document;
    let source = first.metadata().clone();
    let second = read(id, &write(id, &first)?)?.document;
    let kept = second.metadata();
    assert_eq!(kept.color_profile, source.color_profile);
    assert_eq!(kept.xmp, upright(&source.xmp));
    // Stored as 32-bit floats.
    let ((x, y), (x0, y0)) = (second.resolution_dpi(), first.resolution_dpi());
    assert!((x - x0).abs() < 1e-3 && (y - y0).abs() < 1e-3);
    // JPEG XR has no place for the EXIF block here.
    assert!(kept.exif.is_empty());
    assert!(losses(id, &first).contains(&Loss::Metadata));
    Ok(())
}

#[test]
fn tiff_write_strips_dangling_subifds_from_foreign_exif() -> io::Result<()> {
    use openpaintr_core::exif::{Field, Tiff, Tree};

    let mut exif = Tree::default();
    exif.fields.push(Field {
        tag: 271,
        kind: 2,
        count: 5,
        value: b"ACME\0".to_vec(),
    });
    // Tag 330 (SubIFDs) holding a raw offset from another file.
    exif.fields.push(Field {
        tag: 330,
        kind: 4,
        count: 1,
        value: 9999u32.to_le_bytes().to_vec(),
    });
    let mut doc = Document::new(4, 4)?;
    doc.set_metadata(Metadata {
        exif: exif.to_block(),
        ..Metadata::default()
    })?;
    let tiff_bytes = write("openpaintr.tiff", &doc)?;
    let tiff = Tiff::new(&tiff_bytes).expect("valid TIFF");
    let (entries, _) = tiff
        .directory(tiff.first().expect("first IFD"))
        .expect("IFD0");
    assert!(
        entries.iter().all(|entry| entry.tag != 330),
        "SubIFDs tag 330 must not be copied verbatim into written TIFF"
    );
    assert!(
        entries.iter().any(|entry| entry.tag == 271),
        "regular EXIF Make tag 271 should be preserved"
    );
    Ok(())
}

/// A PNG that states its color space with a cICP chunk and holds no profile.
fn cicp(name: &str) -> io::Result<Decoded> {
    open("openpaintr.png", &format!("cicp-{name}.png"))
}

#[test]
fn a_png_in_srgb_by_cicp_is_kept_as_it_is() -> io::Result<()> {
    let opened = cicp("srgb")?;
    assert_eq!(opened.losses, []);
    // sRGB is what a document without a profile is.
    assert!(opened.document.metadata().color_profile.is_empty());
    let saved = write("openpaintr.png", &opened.document)?;
    assert_eq!(count(&saved, b"cICP"), 1);
    assert!(contains(&saved, b"cICP\x01\x0d\x00\x01"));
    assert_eq!(count(&saved, b"iCCP"), 0);
    Ok(())
}

#[test]
fn a_png_in_display_p3_by_cicp_is_opened_with_that_profile() -> io::Result<()> {
    let opened = cicp("p3")?;
    assert_eq!(opened.losses, []);
    let p3 = openpaintr_core::BuiltinProfile::DisplayP3.bytes();
    assert_eq!(opened.document.metadata().color_profile, p3);
    // It is saved with the profile and the chunk that states the same space.
    let saved = write("openpaintr.png", &opened.document)?;
    assert_eq!(count(&saved, b"iCCP"), 1);
    assert!(contains(&saved, b"cICP\x0c\x0d\x00\x01"));
    let again = read("openpaintr.png", &saved)?;
    assert_eq!(again.losses, []);
    assert_eq!(again.document.metadata().color_profile, p3);
    Ok(())
}

#[test]
fn a_png_for_high_dynamic_range_is_reported_and_keeps_its_chunk() -> io::Result<()> {
    for (name, chunk) in [
        ("pq", &b"cICP\x09\x10\x00\x01"[..]),
        ("hlg", b"cICP\x09\x12\x00\x01"),
    ] {
        let opened = cicp(name)?;
        assert_eq!(opened.losses, [Loss::HdrNotToneMapped], "{name}");
        // Its colors are shown as they are, as sRGB, and written back.
        assert!(opened.document.metadata().color_profile.is_empty());
        let saved = write("openpaintr.png", &opened.document)?;
        assert!(contains(&saved, chunk), "{name}");
    }
    Ok(())
}

#[test]
fn a_new_profile_keeps_the_cicp_chunk_true() -> io::Result<()> {
    let adobe = openpaintr_core::BuiltinProfile::AdobeRgb.bytes();
    let p3 = openpaintr_core::BuiltinProfile::DisplayP3.bytes();
    // sRGB by chunk, assigned Display P3: the chunk now says Display P3.
    let mut document = cicp("srgb")?.document;
    document.assign_profile(p3)?;
    let saved = write("openpaintr.png", &document)?;
    assert!(contains(&saved, b"cICP\x0c\x0d\x00\x01"));
    assert_eq!(count(&saved, b"cICP"), 1);
    // A space with no code is said by the profile alone.
    document.assign_profile(adobe)?;
    let saved = write("openpaintr.png", &document)?;
    assert_eq!(count(&saved, b"cICP"), 0);
    assert_eq!(count(&saved, b"iCCP"), 1);
    // Back to sRGB: the chunk of a document that held one does not return.
    document.assign_profile(&[])?;
    assert_eq!(count(&write("openpaintr.png", &document)?, b"cICP"), 0);
    Ok(())
}
