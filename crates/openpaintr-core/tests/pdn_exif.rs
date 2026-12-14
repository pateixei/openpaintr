//! EXIF fields go between the items Paint.NET stores them in and the metadata of
//! a document, so that other formats receive what Paint.NET wrote, and
//! Paint.NET what other formats held.

use std::io;

use gfx::FMT_ARGB;
use img_core::Surface;
use img_pdn::{DocRef, LayerRef};
use openpaintr_core::{
    Document, Metadata,
    exif::{EXIF_DIRECTORY, Field, GPS_DIRECTORY, INTEROP_DIRECTORY, Tiff, Tree},
};

/// Items as the PDN library holds them: lengths, key, and value.
fn items(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut blob = Vec::new();
    for (key, value) in entries {
        for text in [key, value] {
            blob.extend_from_slice(&(text.len() as u32).to_le_bytes());
            blob.extend_from_slice(text.as_bytes());
        }
    }
    blob
}

fn file(entries: &[(&str, &str)]) -> Vec<u8> {
    let surface = Surface {
        w: 3,
        h: 2,
        stride: 12,
        fmt: FMT_ARGB,
        px: (0..24).collect(),
        ..Surface::default()
    };
    let nvc = items(entries);
    img_pdn::encode(
        &DocRef {
            w: 3,
            h: 2,
            unit: img_pdn::PDU_INCH,
            dpux: 96.0,
            dpuy: 96.0,
            nvc: &nvc,
            icc: &[],
            layers: vec![LayerRef {
                sf: &surface,
                name: b"Photo",
                visible: 1,
                opacity: 255,
                blend: 0,
                isbg: 1,
                meta: &[],
            }],
        },
        None,
    )
    .expect("encodes")
}

fn document_items(file: &[u8]) -> Vec<u8> {
    img_pdn::decode(file, None).expect("decodes").nvc
}

fn contains(bytes: &[u8], part: &str) -> bool {
    bytes.windows(part.len()).any(|w| w == part.as_bytes())
}

fn write(document: &Document) -> io::Result<Vec<u8>> {
    let mut file = Vec::new();
    document.write_pdn(&mut file)?;
    Ok(file)
}

fn field(tag: u16, kind: u16, count: u32, value: &[u8]) -> Field {
    Field {
        tag,
        kind,
        count,
        value: value.to_vec(),
    }
}

fn tree(block: &[u8]) -> Tree {
    let tiff = Tiff::new(block).expect("TIFF header");
    Tree::read(tiff, tiff.first().expect("directory"), &|_| false).expect("tree")
}

/// Fields as Paint.NET 5.2 stores them: maker, a GPS reference, a date, an
/// interoperability index, and the color space, which is stated anew.
const PAINT_NET: [(&str, &str); 5] = [
    (
        "$exif.tag0[0]",
        r#"<exif id="271" len="5" type="2" value="QUNNRQA=" />"#,
    ),
    (
        "$exif.tag1[34853]",
        r#"<exif id="1" len="2" type="2" value="UwA=" />"#,
    ),
    (
        "$exif.tag2[34665]",
        r#"<exif id="37500" len="3" type="7" value="TWFu" />"#,
    ),
    (
        "$exif.tag3[40965]",
        r#"<exif id="1" len="4" type="2" value="Ujk4AA==" />"#,
    ),
    (
        "$exif.tag4[34665]",
        r#"<exif id="40961" len="2" type="3" value="AQA=" />"#,
    ),
];

fn expected() -> Tree {
    Tree {
        fields: vec![field(271, 2, 5, b"ACME\0")],
        children: vec![
            (
                EXIF_DIRECTORY,
                Tree {
                    fields: vec![field(37500, 7, 3, b"Man")],
                    children: vec![(
                        INTEROP_DIRECTORY,
                        Tree {
                            fields: vec![field(1, 2, 4, b"R98\0")],
                            children: Vec::new(),
                        },
                    )],
                },
            ),
            (
                GPS_DIRECTORY,
                Tree {
                    fields: vec![field(1, 2, 2, b"S\0")],
                    children: Vec::new(),
                },
            ),
        ],
    }
}

#[test]
fn fields_stored_by_paint_net_become_the_exif_block() -> io::Result<()> {
    let source = file(&PAINT_NET);
    let document = Document::read_pdn(&source[..])?;
    assert_eq!(tree(&document.metadata().exif), expected());
    assert!(!document.has_unread_pdn_items());
    // Saved, the items are the ones read: nothing is stored twice.
    let saved = write(&document)?;
    assert_eq!(document_items(&saved), document_items(&source));
    Ok(())
}

#[test]
fn fields_that_cannot_be_read_stay_and_are_reported() -> io::Result<()> {
    for value in [
        (
            "$exif.tag0[7]",
            r#"<exif id="271" len="5" type="2" value="QUNNRQA=" />"#,
        ),
        (
            "$exif.tag0[0]",
            r#"<exif id="271" len="9" type="2" value="QUNNRQA=" />"#,
        ),
    ] {
        let source = file(&[value]);
        let document = Document::read_pdn(&source[..])?;
        assert!(document.metadata().exif.is_empty());
        assert!(document.has_unread_pdn_items());
        assert_eq!(document_items(&write(&document)?), document_items(&source));
    }
    Ok(())
}

#[test]
fn an_exif_block_is_also_stored_as_paint_net_does() -> io::Result<()> {
    let mut source = expected();
    // Turned and sized by the file it came from, which the picture no longer is.
    source.fields.push(field(274, 3, 1, &[6, 0]));
    source.fields.push(field(256, 4, 1, &[3, 0, 0, 0]));
    source.children[0]
        .1
        .fields
        .push(field(40962, 4, 1, &[3, 0, 0, 0]));
    let mut document = Document::new(3, 2)?;
    document.set_metadata(Metadata {
        exif: source.to_block(),
        ..Metadata::default()
    })?;

    let saved = write(&document)?;
    let stored = document_items(&saved);
    for (_, value) in &PAINT_NET[..4] {
        assert!(contains(&stored, value), "{value}");
    }
    for directory in ["[0]", "[34665]", "[34853]", "[40965]"] {
        assert!(contains(&stored, directory), "{directory}");
    }
    for id in ["274", "256", "40962"] {
        assert!(!contains(&stored, &format!("id=\"{id}\"")), "{id}");
    }

    // The block comes back as it was, and is not stored again.
    let read = Document::read_pdn(&saved[..])?;
    assert_eq!(read.metadata().exif, document.metadata().exif);
    assert!(!read.has_unread_pdn_items());
    let again = write(&read)?;
    assert_eq!(again.len(), saved.len());
    assert_eq!(write(&Document::read_pdn(&again[..])?)?, again);
    Ok(())
}

#[test]
fn fields_the_exif_block_lacks_are_reported() -> io::Result<()> {
    let mut document = Document::new(3, 2)?;
    document.set_metadata(Metadata {
        exif: expected().to_block(),
        ..Metadata::default()
    })?;
    let mut stored = document_items(&write(&document)?);
    // As if another program added a field of its own.
    stored.extend_from_slice(&items(&[(
        "$exif.tag90[0]",
        r#"<exif id="315" len="3" type="2" value="TWUA" />"#,
    )]));
    let held: Vec<(String, String)> = {
        let mut at = 0;
        let mut text = || {
            let length = u32::from_le_bytes(stored.get(at..at + 4)?.try_into().ok()?) as usize;
            at += 4 + length;
            String::from_utf8(stored[at - length..at].to_vec()).ok()
        };
        std::iter::from_fn(|| Some((text()?, text()?))).collect()
    };
    let held: Vec<_> = held.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let read = Document::read_pdn(&file(&held)[..])?;
    assert!(read.has_unread_pdn_items());
    Ok(())
}

fn entries(stored: &[u8]) -> Vec<(String, String)> {
    let mut at = 0;
    let mut text = || {
        let length = u32::from_le_bytes(stored.get(at..at + 4)?.try_into().ok()?) as usize;
        at += 4 + length;
        String::from_utf8(stored[at - length..at].to_vec()).ok()
    };
    std::iter::from_fn(|| Some((text()?, text()?))).collect()
}

/// The file as Paint.NET 5.2 saves it again: its own EXIF items stay, and the
/// items of other programs are dropped.
fn through_paint_net(saved: &[u8]) -> Vec<u8> {
    let held = entries(&document_items(saved));
    let kept: Vec<_> = held
        .iter()
        .filter(|(name, _)| name.starts_with("$exif."))
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    file(&kept)
}

fn count(bytes: &[u8], part: &str) -> usize {
    bytes
        .windows(part.len())
        .filter(|w| *w == part.as_bytes())
        .count()
}

fn packets() -> Metadata {
    Metadata {
        xmp: b"<x:xmpmeta/>".to_vec(),
        iptc: b"\x1c\x02\x78\x00\x02hi".to_vec(),
        photoshop: b"8BIM\x04\x04\x00\x00\x00\x00\x00\x00".to_vec(),
        ..Metadata::default()
    }
}

#[test]
fn xmp_iptc_and_photoshop_resources_survive_paint_net() -> io::Result<()> {
    let mut document = Document::new(3, 2)?;
    document.set_metadata(packets())?;
    let saved = write(&document)?;
    assert!(!contains(&document_items(&saved), "openpaintr."));
    for id in ["700", "33723", "34377"] {
        assert_eq!(count(&saved, &format!("id=\"{id}\"")), 1, "{id}");
    }
    for file in [saved.clone(), through_paint_net(&saved)] {
        let read = Document::read_pdn(&file[..])?;
        assert_eq!(*read.metadata(), packets());
        assert!(!read.has_unread_pdn_items());
        // The items hold them, and none is added.
        assert_eq!(document_items(&write(&read)?), document_items(&file));
    }
    Ok(())
}

#[test]
fn xmp_stored_under_an_earlier_name_moves_to_its_field() -> io::Result<()> {
    // "<x:xmpmeta/>" in base64.
    let source = file(&[("openpaintr.metadata.xmp", "PHg6eG1wbWV0YS8+")]);
    let document = Document::read_pdn(&source[..])?;
    assert_eq!(document.metadata().xmp, packets().xmp);
    let saved = write(&document)?;
    assert!(!contains(&document_items(&saved), "openpaintr."));
    assert_eq!(count(&saved, "id=\"700\""), 1);
    assert_eq!(
        Document::read_pdn(&saved[..])?.metadata(),
        document.metadata()
    );
    Ok(())
}

#[test]
fn a_packet_inside_an_exif_block_is_not_stored_twice() -> io::Result<()> {
    let mut source = expected();
    source.fields.push(field(700, 1, 5, b"older"));
    let metadata = Metadata {
        exif: source.to_block(),
        ..packets()
    };
    let mut document = Document::new(3, 2)?;
    document.set_metadata(metadata.clone())?;
    let saved = write(&document)?;
    assert_eq!(count(&saved, "id=\"700\""), 1);
    assert_eq!(*Document::read_pdn(&saved[..])?.metadata(), metadata);

    // Through Paint.NET, the packet is XMP, and the block lacks it.
    let read = Document::read_pdn(&through_paint_net(&saved)[..])?;
    assert_eq!(read.metadata().xmp, packets().xmp);
    assert_eq!(tree(&read.metadata().exif), expected());
    Ok(())
}

#[test]
fn fields_beyond_a_directory_stay_and_are_reported() -> io::Result<()> {
    // One more than a directory of an EXIF block is read with, and many
    // repeating a tag.
    let held: Vec<(String, String)> = (0..4097u32)
        .map(|index| (index, 1000 + index))
        .chain((4097..60_000).map(|index| (index, 1000)))
        .map(|(index, tag)| {
            (
                format!("$exif.tag{index}[0]"),
                format!(r#"<exif id="{tag}" len="1" type="1" value="AQ==" />"#),
            )
        })
        .collect();
    let held: Vec<_> = held.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let source = file(&held);
    let document = Document::read_pdn(&source[..])?;
    assert_eq!(tree(&document.metadata().exif).fields.len(), 4096);
    assert!(document.has_unread_pdn_items());
    assert_eq!(document_items(&write(&document)?), document_items(&source));
    Ok(())
}

#[test]
fn a_packet_only_inside_an_exif_block_survives_paint_net() -> io::Result<()> {
    let mut source = expected();
    let xmp = packets().xmp;
    source.fields.push(field(700, 1, xmp.len() as u32, &xmp));
    let metadata = Metadata {
        exif: source.to_block(),
        ..Metadata::default()
    };
    let mut document = Document::new(3, 2)?;
    document.set_metadata(metadata.clone())?;
    let saved = write(&document)?;
    assert_eq!(count(&saved, "id=\"700\""), 1);
    // Read here, the packet stays where it was.
    let read = Document::read_pdn(&saved[..])?;
    assert_eq!(*read.metadata(), metadata);
    assert_eq!(write(&read)?.len(), saved.len());
    let through = Document::read_pdn(&through_paint_net(&saved)[..])?;
    assert_eq!(through.metadata().xmp, packets().xmp);
    Ok(())
}

#[test]
fn iptc_records_keep_their_bytes_whatever_their_type() {
    // A big-endian block whose records are declared as one long number.
    let block = b"MM\0*\0\0\0\x08\0\x01\x83\xbb\0\x04\0\0\0\x01\x1c\x02\x78\x07\0\0\0\0";
    assert_eq!(tree(block).fields[0].value, b"\x1c\x02\x78\x07");
}

#[test]
fn a_merge_layer_is_normal_for_other_programs() -> io::Result<()> {
    let mut document = Document::new(3, 2)?;
    document.add_layer("Over")?;
    document.set_layer_blend_mode(1, openpaintr_core::BlendMode::Merge)?;
    let saved = write(&document)?;
    let other = img_pdn::decode(&saved, None).expect("decodes");
    assert_eq!(other.layers[1].blend, 0);
    let read = Document::read_pdn(&saved[..])?;
    assert_eq!(
        read.layer_blend_mode(1),
        Some(openpaintr_core::BlendMode::Merge)
    );
    // Saved again, the item is not added twice.
    assert_eq!(write(&read)?.len(), saved.len());
    Ok(())
}

#[test]
fn a_layer_of_edges_is_marked_while_untouched_and_known_afterwards() -> io::Result<()> {
    let mut document = Document::new(3, 2)?;
    document.insert_blank_layer(0, "Edge")?;
    document.set_pixel(0, 0, 0, openpaintr_core::Pixel([1, 2, 3, 255]))?;
    let hidden = openpaintr_core::LayerProps {
        visible: false,
        opacity: 255,
    };
    document.set_layer_properties(0, hidden)?;
    document.mark_cut_edge(0)?;
    for intact in [true, false] {
        if !intact {
            document.set_pixel(0, 1, 0, openpaintr_core::Pixel([1, 2, 3, 255]))?;
        }
        let read = Document::read_pdn(&write(&document)?[..])?;
        for document in [&document, &read] {
            assert_eq!(document.is_cut_edge(0), intact);
            // Either way, it hides part of a picture.
            assert!(document.hides_cut_edges());
        }
        assert_eq!(write(&read)?.len(), write(&document)?.len());
    }
    document.set_layer_properties(
        0,
        openpaintr_core::LayerProps {
            visible: true,
            opacity: 255,
        },
    )?;
    assert!(!document.hides_cut_edges());
    Ok(())
}

#[test]
fn set_metadata_clears_or_replaces_paint_net_exif_and_packets() -> io::Result<()> {
    let mut source = file(&PAINT_NET);
    let mut document = Document::read_pdn(&source[..])?;
    assert!(!document.metadata().exif.is_empty());

    // Add XMP/IPTC/Photoshop via Paint.NET items as well.
    let mut with_packets = Document::new(3, 2)?;
    with_packets.set_metadata(Metadata {
        exif: expected().to_block(),
        ..packets()
    })?;
    source = through_paint_net(&write(&with_packets)?);
    document = Document::read_pdn(&source[..])?;
    assert!(!document.metadata().exif.is_empty());
    assert_eq!(document.metadata().xmp, packets().xmp);
    assert_eq!(document.metadata().iptc, packets().iptc);
    assert_eq!(document.metadata().photoshop, packets().photoshop);

    // Clearing metadata must not resurrect stale Paint.NET items on save.
    document.set_metadata(Metadata::default())?;
    let cleared = Document::read_pdn(&write(&document)?[..])?;
    assert!(cleared.metadata().exif.is_empty());
    assert!(cleared.metadata().xmp.is_empty());
    assert!(cleared.metadata().iptc.is_empty());
    assert!(cleared.metadata().photoshop.is_empty());

    // Replacing EXIF on a Paint.NET-sourced document writes the new EXIF, not the old one.
    let mut replacement = Tree::default();
    replacement.fields.push(field(271, 2, 4, b"NEW\0"));
    let mut replaced_doc = Document::read_pdn(&source[..])?;
    replaced_doc.set_metadata(Metadata {
        exif: replacement.to_block(),
        ..Metadata::default()
    })?;
    let saved = write(&replaced_doc)?;
    let reopened = Document::read_pdn(&saved[..])?;
    assert_eq!(tree(&reopened.metadata().exif), replacement);
    assert!(reopened.metadata().xmp.is_empty());
    Ok(())
}
