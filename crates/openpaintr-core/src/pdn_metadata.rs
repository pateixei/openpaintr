//! How a PDN file holds the metadata it has no place of its own for: items under
//! names of this program's, whose values are text. The resolution and the color
//! profile are stored as PDN files do, and so are the EXIF fields, the XMP
//! packet, the IPTC records, and the Photoshop resources ([`crate::pdn_exif`]),
//! which earlier versions kept under names of this program's.

use std::{io, ops::Range};

use crate::{
    Block, BlockFormat, BlockPlace, CutEdge, MAX_BLOCKS, Metadata, pdn_exif, try_vec_with_capacity,
};

const PREFIX: &str = "openpaintr.metadata.";
const EXIF: &str = "openpaintr.metadata.exif";
const XMP: &str = "openpaintr.metadata.xmp";
const IPTC: &str = "openpaintr.metadata.iptc";
const PHOTOSHOP: &str = "openpaintr.metadata.photoshop";
const BLOCKS: &str = "openpaintr.metadata.blocks";
/// An item of a layer: the blend mode that PDN files cannot name.
const BLEND: &str = "openpaintr.blend";
const MERGE: &[u8] = b"merge";
/// An item of a layer that keeps the edges of cuts from the layer above it.
const CUT_EDGE: &str = "openpaintr.cut-edge";
/// Present while the picture is the one the metadata came with.
const PICTURE: &str = "openpaintr.metadata.picture";
const SOURCE: &[u8] = b"source";
const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut text = try_vec_with_capacity(bytes.len().div_ceil(3) * 4)?;
    for chunk in bytes.chunks(3) {
        let mut group = [0; 3];
        group[..chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes([0, group[0], group[1], group[2]]);
        for index in 0..4 {
            text.push(if index <= chunk.len() {
                DIGITS[(bits >> (18 - 6 * index) & 63) as usize]
            } else {
                b'='
            });
        }
    }
    Ok(text)
}

pub(crate) fn from_base64(text: &[u8]) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let padding = text.iter().rev().take_while(|&&byte| byte == b'=').count();
    if padding > 2 {
        return None;
    }
    let mut bytes = try_vec_with_capacity(text.len() / 4 * 3).ok()?;
    let mut bits = 0u32;
    let mut count = 0;
    for &byte in &text[..text.len() - padding] {
        let digit = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(digit);
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    Some(bytes)
}

/// One item: the place of the whole of it, its name, and its value.
pub(crate) struct Item<'a> {
    pub whole: Range<usize>,
    pub name: &'a [u8],
    pub value: &'a [u8],
}

/// The items of the PDN library's form, up to the first that is cut short.
pub(crate) fn items(bytes: &[u8]) -> impl Iterator<Item = Item<'_>> {
    let text = |at: usize| -> Option<(&[u8], usize)> {
        let length = u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
        let end = at.checked_add(4)?.checked_add(length)?;
        Some((bytes.get(at + 4..end)?, end))
    };
    let mut at = 0;
    std::iter::from_fn(move || {
        let (name, middle) = text(at)?;
        let (value, end) = text(middle)?;
        let whole = at..end;
        at = end;
        Some(Item { whole, name, value })
    })
}

pub(crate) fn push(items: &mut Vec<u8>, name: &str, value: &[u8]) {
    for text in [name.as_bytes(), value] {
        items.extend_from_slice(&(text.len() as u32).to_le_bytes());
        items.extend_from_slice(text);
    }
}

fn pack(blocks: &[Block]) -> Vec<u8> {
    let mut packed = Vec::new();
    for block in blocks {
        packed.push(match block.format {
            BlockFormat::Jpeg => 0,
            BlockFormat::Png => 1,
        });
        packed.push(match block.place {
            BlockPlace::Before => 0,
            BlockPlace::After => 1,
            BlockPlace::Trailer => 2,
        });
        packed.extend_from_slice(&block.kind.to_le_bytes());
        packed.extend_from_slice(&(block.data.len() as u32).to_le_bytes());
        packed.extend_from_slice(&block.data);
    }
    packed
}

fn unpack(mut packed: &[u8]) -> Option<Vec<Block>> {
    let mut blocks = Vec::new();
    while !packed.is_empty() {
        // No more than a document may have, so that no more are held.
        if blocks.len() == MAX_BLOCKS {
            return None;
        }
        let (&header, rest) = packed.split_first_chunk::<10>()?;
        let format = match header[0] {
            0 => BlockFormat::Jpeg,
            1 => BlockFormat::Png,
            _ => return None,
        };
        let place = match header[1] {
            0 => BlockPlace::Before,
            1 => BlockPlace::After,
            2 => BlockPlace::Trailer,
            _ => return None,
        };
        let number = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|i| header[at + i]));
        let data = rest.get(..number(6) as usize)?;
        blocks.push(Block {
            format,
            kind: number(2),
            place,
            data: data.to_vec(),
        });
        packed = &rest[data.len()..];
    }
    Some(blocks)
}

fn filter_items(stored: &[u8], mut keep: impl FnMut(&Item) -> bool) -> Vec<u8> {
    let mut others = Vec::new();
    let mut end = 0;
    for item in items(stored) {
        end = item.whole.end;
        if keep(&item) {
            others.extend_from_slice(&stored[item.whole]);
        }
    }
    others.extend_from_slice(&stored[end..]);
    others
}

/// The items of a layer without the one naming its blend mode, and whether it
/// named Merge.
pub(crate) fn take_blend(stored: Vec<u8>) -> (Vec<u8>, bool) {
    let named = |item: &Item| item.name == BLEND.as_bytes() && item.value == MERGE;
    if !items(&stored).any(|item| named(&item)) {
        return (stored, false);
    }
    let others = filter_items(&stored, |item| !named(item));
    (others, true)
}

/// The items of a layer in Merge mode.
pub(crate) fn with_blend(stored: &[u8]) -> Vec<u8> {
    let mut all = stored.to_vec();
    push(&mut all, BLEND, MERGE);
    all
}

/// The items of a layer without the one marking it as made to keep edges, and
/// what that one said.
pub(crate) fn take_cut_edge(stored: Vec<u8>) -> (Vec<u8>, CutEdge) {
    let said = |item: &Item| match (item.name == CUT_EDGE.as_bytes(), item.value) {
        (true, b"1") => Some(CutEdge::Intact),
        (true, b"changed") => Some(CutEdge::Changed),
        _ => None,
    };
    let Some(found) = items(&stored).find_map(|item| said(&item)) else {
        return (stored, CutEdge::No);
    };
    let others = filter_items(&stored, |item| said(item).is_none());
    (others, found)
}

/// Adds to the items of a layer the one saying what `cut_edge` is.
pub(crate) fn push_cut_edge(items: &mut Vec<u8>, cut_edge: CutEdge) {
    match cut_edge {
        CutEdge::No => {}
        CutEdge::Intact => push(items, CUT_EDGE, b"1"),
        CutEdge::Changed => push(items, CUT_EDGE, b"changed"),
    }
}

/// Moves this program's items from `stored` into `metadata`, if they are whole
/// and within the limits; otherwise they stay where they are. Without an EXIF
/// block of this program's, the fields Paint.NET stores make one, and their items
/// stay. The second value tells whether the picture is the one the metadata came
/// with.
pub(crate) fn take(stored: Vec<u8>, metadata: Metadata) -> (Vec<u8>, Metadata, bool) {
    let (stored, mut metadata, source) = take_own(stored, metadata);
    adopt(&mut metadata, pdn_exif::block(&stored), |m| &mut m.exif);
    // A packet that the EXIF block holds already is stored only for Paint.NET.
    for (tag, field) in PACKETS {
        let packet = pdn_exif::packet(&stored, tag);
        if packet != pdn_exif::embedded(&metadata.exif, tag) {
            adopt(&mut metadata, packet, field);
        }
    }
    (stored, metadata, source)
}

type Field = fn(&mut Metadata) -> &mut Vec<u8>;

const PACKETS: [((u16, u16), Field); 3] = [
    (pdn_exif::XMP, |m| &mut m.xmp),
    (pdn_exif::IPTC, |m| &mut m.iptc),
    (pdn_exif::PHOTOSHOP, |m| &mut m.photoshop),
];

/// Puts `value` into an empty field of `metadata`, if it stays within the
/// limits: each on its own, so that one past them leaves the others.
fn adopt(metadata: &mut Metadata, value: Vec<u8>, field: Field) {
    if value.is_empty() || !field(metadata).is_empty() {
        return;
    }
    *field(metadata) = value;
    if metadata.check().is_err() {
        *field(metadata) = Vec::new();
    }
}

fn take_own(stored: Vec<u8>, metadata: Metadata) -> (Vec<u8>, Metadata, bool) {
    let mut found = metadata.clone();
    let mut others = Vec::new();
    let mut source = false;
    let mut end = 0;
    let block_b64_limit = crate::MAX_METADATA_BLOCK.div_ceil(3) * 4;
    let blocks_b64_limit = (crate::MAX_METADATA_BYTES + MAX_BLOCKS * 16).div_ceil(3) * 4;
    for item in items(&stored) {
        end = item.whole.end;
        let decoded =
            |limit: usize| (item.value.len() <= limit).then(|| from_base64(item.value))?;
        let read = match std::str::from_utf8(item.name) {
            Ok(EXIF) => decoded(block_b64_limit).map(|value| found.exif = value),
            Ok(XMP) => decoded(block_b64_limit).map(|value| found.xmp = value),
            Ok(IPTC) => decoded(block_b64_limit).map(|value| found.iptc = value),
            Ok(PHOTOSHOP) => decoded(block_b64_limit).map(|value| found.photoshop = value),
            Ok(BLOCKS) => decoded(blocks_b64_limit)
                .and_then(|value| unpack(&value))
                .map(|blocks| found.blocks = blocks),
            Ok(PICTURE) if item.value == SOURCE => {
                source = true;
                Some(())
            }
            _ => None,
        };
        if read.is_none() {
            others.extend_from_slice(&stored[item.whole]);
        }
    }
    others.extend_from_slice(&stored[end..]);
    if found == metadata && !source || found.check().is_err() {
        return (stored, metadata, false);
    }
    (others, found, source)
}

/// `stored` with the items that hold what `metadata` has.
pub(crate) fn with(
    stored: &[u8],
    metadata: &Metadata,
    source_picture: bool,
) -> io::Result<Vec<u8>> {
    let mut all = stored.to_vec();
    // Fields that Paint.NET's items give are held by them alone.
    let exif = if metadata.exif == pdn_exif::block(stored) {
        &[]
    } else {
        pdn_exif::add(&mut all, &metadata.exif)?;
        &metadata.exif[..]
    };
    for (tag, value) in [
        (pdn_exif::XMP, &metadata.xmp),
        (pdn_exif::IPTC, &metadata.iptc),
        (pdn_exif::PHOTOSHOP, &metadata.photoshop),
    ] {
        // One only inside the EXIF block is stored too, where Paint.NET keeps it.
        let value = if value.is_empty() {
            pdn_exif::embedded(&metadata.exif, tag)
        } else {
            value
        };
        pdn_exif::set_packet(&mut all, tag, value)?;
    }
    let blocks = pack(&metadata.blocks);
    let mut any = false;
    for (name, value) in [(EXIF, exif), (BLOCKS, &blocks)] {
        // An item of the same name that could not be read stays instead.
        let taken = items(stored).any(|item| item.name == name.as_bytes());
        if !value.is_empty() && !taken {
            push(&mut all, name, &base64(value)?);
            any = true;
        }
    }
    if any && source_picture {
        push(&mut all, PICTURE, SOURCE);
    }
    Ok(all)
}

/// Drops stored Paint.NET EXIF and packet items that were replaced or cleared
/// when moving from `previous` to `next`, so saving does not resurrect them.
/// Returns `None` when nothing changed.
pub(crate) fn sync_removed(stored: &[u8], previous: &Metadata, next: &Metadata) -> Option<Vec<u8>> {
    let drop_exif = previous.exif != next.exif;
    let mut drop_packets = [0u16; 3];
    let mut drop_count = 0usize;
    for (tag, prev_val, next_val) in [
        (pdn_exif::XMP, &previous.xmp, &next.xmp),
        (pdn_exif::IPTC, &previous.iptc, &next.iptc),
        (pdn_exif::PHOTOSHOP, &previous.photoshop, &next.photoshop),
    ] {
        let prev_emb = pdn_exif::embedded(&previous.exif, tag);
        let next_emb = pdn_exif::embedded(&next.exif, tag);
        if prev_val != next_val || prev_emb != next_emb {
            drop_packets[drop_count] = tag.0;
            drop_count += 1;
        }
    }
    let drop_packets = &drop_packets[..drop_count];
    if !drop_exif && drop_packets.is_empty() {
        return None;
    }
    let filtered = filter_items(stored, |item| {
        !pdn_exif::matches_removed(item.name, item.value, drop_exif, drop_packets)
    });
    (filtered.len() != stored.len()).then_some(filtered)
}

/// Whether the items hold information that other formats would not receive:
/// EXIF fields stored by Paint.NET that `exif` lacks, or items of this
/// program's that were not read.
pub(crate) fn holds_unread(stored: &[u8], exif: &[u8]) -> bool {
    items(stored).any(|item| item.name.starts_with(PREFIX.as_bytes()))
        || pdn_exif::holds_more(stored, exif)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_reads_what_it_writes() -> io::Result<()> {
        assert_eq!(base64(b"Man is")?, b"TWFuIGlz");
        assert_eq!(base64(b"Ma")?, b"TWE=");
        for length in 0..40u8 {
            let bytes: Vec<u8> = (0..length).map(|value| value.wrapping_mul(37)).collect();
            assert_eq!(from_base64(&base64(&bytes)?), Some(bytes));
        }
        for text in [&b"abc"[..], b"ab=c", b"a===", b"ab\ncd"] {
            assert_eq!(from_base64(text), None);
        }
        Ok(())
    }

    #[test]
    fn adopt_stays_transactional_and_sync_removed_returns_none_when_unchanged() {
        let mut metadata = Metadata {
            exif: b"keep".to_vec(),
            ..Metadata::default()
        };
        let oversized = vec![1u8; crate::MAX_METADATA_BLOCK + 1];
        adopt(&mut metadata, oversized, |m| &mut m.xmp);
        assert!(metadata.xmp.is_empty());
        assert_eq!(metadata.exif, b"keep");

        let valid = b"xmp".to_vec();
        adopt(&mut metadata, valid.clone(), |m| &mut m.xmp);
        assert_eq!(metadata.xmp, valid);

        // Unchanged metadata returns None.
        let stored = b"other=value\n";
        assert_eq!(sync_removed(stored, &metadata, &metadata), None);
    }
}
