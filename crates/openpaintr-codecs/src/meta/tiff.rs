//! The tags of a TIFF file that hold information besides the picture. Its EXIF
//! data are tags of its own directory, which are gathered into an EXIF block.

use std::io;

use openpaintr_core::{Document, Metadata};

use crate::Loss;

use super::{
    Budget,
    exif::{self, BYTE, Field, Tiff, Tree, UNDEFINED},
};

const XMP: u16 = 700;
const IPTC: u16 = 33723;
const PHOTOSHOP: u16 = 34377;
const ICC: u16 = 34675;
const PHOTOMETRIC: u16 = 262;
const SUB_DIRECTORIES: u16 = 330;

/// Whether a tag describes how the picture is stored, or what a save states
/// itself: layout, compression, color, orientation, and resolution.
fn describes_encoding(tag: u16) -> bool {
    matches!(
        tag,
        254..=259
            | 262..=266
            | 273..=274
            | 277..=284
            | 288..=293
            | 296..=297
            | 317
            | 320..=325
            | 332..=342
            | 347
            | 512..=521
            | 529..=532
    )
}

/// Whether a tag has a field of its own in the metadata.
fn has_own_field(tag: u16) -> bool {
    matches!(tag, XMP | IPTC | PHOTOSHOP | ICC)
}

/// What a TIFF file holds besides its first picture. The resolution is not read
/// here.
pub(crate) fn read(bytes: &[u8], losses: &mut Vec<Loss>) -> Metadata {
    let mut metadata = Metadata::default();
    let Some((tiff, (entries, _))) = Tiff::new(bytes).and_then(|tiff| {
        let directory = tiff.directory(tiff.first()?)?;
        Some((tiff, directory))
    }) else {
        // A BigTIFF file, whose tags are not read.
        losses.push(Loss::MetadataDiscarded);
        return metadata;
    };
    let value = |tag| {
        entries
            .iter()
            .find(|entry| entry.tag == tag)
            .map(|entry| tiff.value(entry))
    };
    if entries.iter().any(|entry| entry.tag == SUB_DIRECTORIES) {
        losses.push(Loss::MetadataDiscarded);
    }
    let mut budget = Budget::new();
    let mut left_out = false;
    // The EXIF fields come first, so that packets do not take their room.
    let skip = |tag| describes_encoding(tag) || has_own_field(tag) || tag == SUB_DIRECTORIES;
    match tiff
        .first()
        .and_then(|first| Tree::read(tiff, first, &skip))
    {
        Some(tree) if !tree.is_empty() => {
            let block = tree.to_block();
            if budget.take(block.len()) {
                metadata.exif = block;
            } else {
                left_out = true;
            }
        }
        Some(_) => {}
        None => left_out = true,
    }
    if let Some(profile) = value(ICC) {
        // RGB, palette, or YCbCr; a profile of other pixels says nothing about
        // the colors of the opened image.
        let color = entries
            .iter()
            .find(|entry| entry.tag == PHOTOMETRIC)
            .and_then(|entry| tiff.number(entry));
        if matches!(color, Some(2 | 3 | 6)) && budget.take(profile.len()) {
            metadata.color_profile = profile.to_vec();
        } else {
            losses.push(Loss::ProfileDiscarded);
        }
    }
    for (tag, field) in [
        (XMP, &mut metadata.xmp),
        (IPTC, &mut metadata.iptc),
        (PHOTOSHOP, &mut metadata.photoshop),
    ] {
        if let Some(found) = value(tag) {
            if budget.take(found.len()) {
                *field = found.to_vec();
            } else {
                left_out = true;
            }
        }
    }
    if left_out && !losses.contains(&Loss::MetadataDiscarded) {
        losses.push(Loss::MetadataDiscarded);
    }
    metadata
}

/// The packet of the metadata that a tag with a field of its own holds.
fn own_value(metadata: &Metadata, tag: u16) -> &[u8] {
    match tag {
        XMP => &metadata.xmp,
        IPTC => &metadata.iptc,
        PHOTOSHOP => &metadata.photoshop,
        _ => &metadata.color_profile,
    }
}

/// Whether the EXIF block holds a packet that has no place in a TIFF file: its
/// tag is taken by another packet of the document, or it is a color profile,
/// which would change how the picture is read.
pub(crate) fn drops_packet(metadata: &Metadata) -> bool {
    super::jpeg::exif_tree(&metadata.exif).is_some_and(|tree| {
        tree.fields.iter().any(|field| {
            has_own_field(field.tag) && {
                let own = own_value(metadata, field.tag);
                own != field.value && (!own.is_empty() || field.tag == ICC)
            }
        })
    })
}

/// Whether a TIFF file cannot hold all of the EXIF block: its thumbnail has no
/// place there.
pub(crate) fn drops_thumbnail(metadata: &Metadata) -> bool {
    exif::thumbnail(&metadata.exif) != exif::Thumbnail::None
}

/// Puts the metadata of `document` into `encoded`, a TIFF file without any: a
/// new directory at the end holds the old entries and the new ones.
pub(crate) fn write(mut encoded: Vec<u8>, document: &Document) -> io::Result<Vec<u8>> {
    let metadata = document.metadata();
    if metadata.exif.is_empty()
        && metadata.xmp.is_empty()
        && metadata.color_profile.is_empty()
        && metadata.iptc.is_empty()
        && metadata.photoshop.is_empty()
    {
        return Ok(encoded);
    }
    let invalid = crate::messages::invalid_image;
    let tiff = Tiff::new(&encoded)
        .filter(|tiff| !tiff.big_endian)
        .ok_or_else(invalid)?;
    let first = tiff.first().ok_or_else(invalid)?;
    let mut tree = Tree::read(tiff, first, &|_| false).ok_or_else(invalid)?;

    let block = if metadata.exif.is_empty() {
        Vec::new()
    } else {
        let (width, height) = document.dimensions();
        exif::correct(&metadata.exif, &exif::Picture { width, height })
    };
    if let Some(found) = super::jpeg::exif_tree(&block) {
        for field in found.fields {
            let taken = tree.fields.iter().any(|own| own.tag == field.tag);
            // A packet inside the block goes to its tag, unless the document
            // has one of its own for it.
            let packet = has_own_field(field.tag)
                && (field.tag == ICC || !own_value(metadata, field.tag).is_empty());
            if !taken && !describes_encoding(field.tag) && field.tag != SUB_DIRECTORIES && !packet {
                tree.fields.push(field);
            }
        }
        tree.children = found.children;
    }
    let xmp = super::saved_xmp(&metadata.xmp);
    for (tag, kind, value) in [
        (XMP, BYTE, xmp),
        (IPTC, UNDEFINED, metadata.iptc.clone()),
        (PHOTOSHOP, BYTE, metadata.photoshop.clone()),
        (ICC, UNDEFINED, metadata.color_profile.clone()),
    ] {
        if !value.is_empty() {
            tree.fields.push(Field {
                tag,
                kind,
                count: u32::try_from(value.len()).map_err(|_| crate::invalid_option())?,
                value,
            });
        }
    }
    exif::align(&mut encoded);
    let at = tree.append(&mut encoded);
    encoded[4..8].copy_from_slice(&at.to_le_bytes());
    Ok(encoded)
}
