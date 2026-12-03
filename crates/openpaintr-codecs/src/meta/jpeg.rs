//! The segments of a JPEG file that hold information besides the picture, and
//! the data that may follow it.

use std::borrow::Cow;

use openpaintr_core::{
    Block, BlockFormat, BlockPlace, Document, MAX_BLOCKS, MAX_METADATA_BLOCK, Metadata,
};

use crate::Loss;

use super::{
    Budget,
    exif::{Tiff, Tree},
};

const SOI: [u8; 2] = [0xff, 0xd8];
const EOI: u8 = 0xd9;
const SOS: u8 = 0xda;
const APP0: u8 = 0xe0;
const APP1: u8 = 0xe1;
const APP2: u8 = 0xe2;
const APP13: u8 = 0xed;
const APP14: u8 = 0xee;
const COMMENT: u8 = 0xfe;

pub(crate) const EXIF: &[u8] = b"Exif\0\0";
const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const ICC: &[u8] = b"ICC_PROFILE\0";
const PHOTOSHOP: &[u8] = b"Photoshop 3.0\0";
const MPF: &[u8] = b"MPF\0";
const ADOBE: &[u8] = b"Adobe";
/// The tag of the table of pictures in an MPF segment.
const MPF_ENTRIES: u16 = 45058;
/// The number of the Photoshop resource that holds IPTC records.
const IPTC_RESOURCE: u16 = 0x0404;
/// The most bytes of a segment after its length.
const MAX_PAYLOAD: usize = 65533;

/// The most segments gathered: all the blocks a document may have, and as many
/// that go into fields of their own or describe the encoding.
const MAX_SEGMENTS: usize = 2 * MAX_BLOCKS;

/// Segments of one image: markers with their payloads, up to the first scan.
struct Layout<'a> {
    /// The application segments and comments, up to [`MAX_SEGMENTS`].
    segments: Vec<(u8, &'a [u8])>,
    /// Whether there are more.
    more: bool,
    /// The payload of the frame header.
    frame: Option<&'a [u8]>,
    /// Where the first scan starts.
    scan: usize,
}

fn layout(bytes: &[u8]) -> Option<Layout<'_>> {
    if !bytes.starts_with(&SOI) {
        return None;
    }
    let mut segments = Vec::new();
    let (mut more, mut frame) = (false, None);
    let mut at = 2;
    loop {
        if *bytes.get(at)? != 0xff {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        match marker {
            // Fill bytes and markers without a payload.
            0xff => at += 1,
            0x01 | 0xd0..=0xd8 => at += 2,
            EOI => return None,
            SOS => {
                return Some(Layout {
                    segments,
                    more,
                    frame,
                    scan: at,
                });
            }
            _ => {
                let length = usize::from(u16::from_be_bytes([
                    *bytes.get(at + 2)?,
                    *bytes.get(at + 3)?,
                ]));
                if length < 2 {
                    return None;
                }
                let payload = bytes.get(at + 4..at + 2 + length)?;
                if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
                    frame = frame.or(Some(payload));
                } else if (APP0..=0xef).contains(&marker) || marker == COMMENT {
                    if segments.len() < MAX_SEGMENTS {
                        segments.push((marker, payload));
                    } else {
                        more = true;
                    }
                }
                at += 2 + length;
            }
        }
    }
}

/// Where the image that scans start at `scan` ends, past its end marker.
fn end_of_image(bytes: &[u8], scan: usize) -> Option<usize> {
    let mut at = scan;
    loop {
        at += bytes.get(at..)?.iter().position(|&byte| byte == 0xff)?;
        match *bytes.get(at + 1)? {
            EOI => return Some(at + 2),
            // A stuffed byte, a restart marker, or a fill byte.
            0x00 | 0x01 | 0xd0..=0xd7 => at += 2,
            0xff => at += 1,
            _ => {
                let length = u16::from_be_bytes([*bytes.get(at + 2)?, *bytes.get(at + 3)?]);
                at += 2 + usize::from(length.max(2));
            }
        }
    }
}

/// The width and height a JPEG image states.
pub(crate) fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let frame = layout(bytes)?.frame?;
    let number = |at| {
        Some(u32::from(u16::from_be_bytes([
            *frame.get(at)?,
            *frame.get(at + 1)?,
        ])))
    };
    Some((number(3)?, number(1)?))
}

/// The places of the offsets and sizes in the table of an MPF segment.
struct Pictures {
    big_endian: bool,
    /// Where the entries start in the payload.
    table: usize,
    count: usize,
}

impl Pictures {
    fn find(payload: &[u8]) -> Option<Self> {
        let tiff = Tiff::new(payload.get(MPF.len()..)?)?;
        let (entries, _) = tiff.directory(tiff.first()?)?;
        let entry = entries.iter().find(|entry| entry.tag == MPF_ENTRIES)?;
        Some(Self {
            big_endian: tiff.big_endian,
            table: MPF.len() + entry.value,
            count: entry.length / 16,
        })
    }

    fn get(&self, payload: &[u8], at: usize) -> u32 {
        let bytes = [
            payload[at],
            payload[at + 1],
            payload[at + 2],
            payload[at + 3],
        ];
        if self.big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        }
    }

    fn set(&self, payload: &mut [u8], at: usize, value: u32) {
        let bytes = if self.big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        };
        payload[at..at + 4].copy_from_slice(&bytes);
    }

    /// Changes the offset of each further picture with `change`; `None` if it
    /// refuses one.
    fn offsets(&self, payload: &mut [u8], change: impl Fn(u32) -> Option<u32>) -> Option<()> {
        for index in 1..self.count {
            let at = self.table + 16 * index + 8;
            let offset = change(self.get(payload, at))?;
            self.set(payload, at, offset);
        }
        Some(())
    }
}

/// What a JPEG file holds besides its picture. The resolution is not read here.
///
/// The offsets in an MPF segment are kept relative to the data past the image,
/// where its pictures lie, and are made absolute again when saving.
pub(crate) fn read(bytes: &[u8], losses: &mut Vec<Loss>) -> Metadata {
    let mut metadata = Metadata::default();
    let Some(layout) = layout(bytes) else {
        return metadata;
    };
    let end = end_of_image(bytes, layout.scan);
    let trailer = end.map_or(&[][..], |end| &bytes[end..]);
    let mut left_out = layout.more;
    let mut budget = Budget::new();
    let (code, profile) = img_core::icc::icc_jpeg_collect(bytes);
    if code == 1 {
        // A profile of gray or CMYK pixels says nothing about the colors of the
        // opened image.
        if layout.frame.and_then(|frame| frame.get(5)) != Some(&3) {
            losses.push(Loss::ProfileDiscarded);
        } else if budget.take(profile.len()) {
            metadata.color_profile = profile;
        } else {
            losses.push(Loss::ProfileDiscarded);
        }
    } else if code != 0 {
        losses.push(Loss::ProfileDiscarded);
    }
    // The blocks with fields of their own come first, and then the data past
    // the end, so that others do not take their room.
    let mut field = |prefix: &[u8], value: &mut Vec<u8>| {
        let (_, payload) = *layout
            .segments
            .iter()
            .find(|(marker, payload)| *marker == APP1 && payload.starts_with(prefix))?;
        if budget.take(payload.len() - prefix.len()) {
            *value = payload[prefix.len()..].to_vec();
        } else {
            left_out = true;
        }
        Some(payload.as_ptr())
    };
    let fields = [
        field(EXIF, &mut metadata.exif),
        field(XMP, &mut metadata.xmp),
    ];
    let keeps_trailer = !trailer.is_empty() && budget.take(trailer.len());
    left_out |= !trailer.is_empty() && !keeps_trailer;
    // Resources cut short would mislead, so they are kept whole or not at all.
    let mut resources_fit = true;
    for &(marker, payload) in &layout.segments {
        // These describe how the old file was encoded.
        if marker == APP0 && (payload.starts_with(b"JFIF\0") || payload.starts_with(b"JFXX\0"))
            || marker == APP14 && payload.starts_with(ADOBE)
            || marker == APP2 && payload.starts_with(ICC)
            || fields.contains(&Some(payload.as_ptr()))
        {
            continue;
        }
        if marker == APP13 && payload.starts_with(PHOTOSHOP) {
            let part = &payload[PHOTOSHOP.len()..];
            let length = metadata.photoshop.len() + part.len();
            if resources_fit && length <= MAX_METADATA_BLOCK && budget.take(part.len()) {
                metadata.photoshop.extend_from_slice(part);
            } else if resources_fit {
                resources_fit = false;
                left_out = true;
                budget.give_back(metadata.photoshop.len());
                metadata.photoshop = Vec::new();
            }
        } else {
            if metadata.blocks.len() == MAX_BLOCKS || !budget.take(payload.len()) {
                left_out = true;
                continue;
            }
            let mut data = payload.to_vec();
            if marker == APP2 && payload.starts_with(MPF) {
                let place = |end: usize| {
                    let base = payload.as_ptr() as usize - bytes.as_ptr() as usize + MPF.len();
                    let pictures = Pictures::find(payload)?;
                    if pictures.count > 1 && !keeps_trailer {
                        return None;
                    }
                    pictures.offsets(&mut data, |offset| {
                        let relative = (base + offset as usize).checked_sub(end)?;
                        (relative < trailer.len()).then_some(relative as u32)
                    })
                };
                if end.and_then(place).is_none() {
                    budget.give_back(payload.len());
                    left_out = true;
                    continue;
                }
            }
            metadata.blocks.push(Block {
                format: BlockFormat::Jpeg,
                kind: marker.into(),
                place: BlockPlace::Before,
                data,
            });
        }
    }
    if keeps_trailer {
        // It takes the place of the last block if there are as many as can be.
        if metadata.blocks.len() == MAX_BLOCKS {
            metadata.blocks.pop();
            left_out = true;
        }
        metadata.blocks.push(Block {
            format: BlockFormat::Jpeg,
            kind: 0,
            place: BlockPlace::Trailer,
            data: trailer.to_vec(),
        });
    }
    if left_out && !losses.contains(&Loss::MetadataDiscarded) {
        losses.push(Loss::MetadataDiscarded);
    }
    metadata
}

fn segment(output: &mut Vec<u8>, marker: u8, prefix: &[u8], payload: &[u8]) {
    let length = prefix.len() + payload.len() + 2;
    output.extend_from_slice(&[0xff, marker]);
    output.extend_from_slice(&(length as u16).to_be_bytes());
    output.extend_from_slice(prefix);
    output.extend_from_slice(payload);
}

/// Whether a block of `length` bytes after `prefix` fits in one segment.
fn fits(prefix: &[u8], length: usize) -> bool {
    prefix.len() + length <= MAX_PAYLOAD
}

/// Photoshop resources holding the IPTC records `iptc`.
fn resources(iptc: &[u8]) -> Vec<u8> {
    let mut resources = b"8BIM".to_vec();
    resources.extend_from_slice(&IPTC_RESOURCE.to_be_bytes());
    // An empty name.
    resources.extend_from_slice(&[0, 0]);
    resources.extend_from_slice(&(iptc.len() as u32).to_be_bytes());
    resources.extend_from_slice(iptc);
    if !iptc.len().is_multiple_of(2) {
        resources.push(0);
    }
    resources
}

/// The data of the resource numbered `wanted` among Photoshop's: `None` if the
/// resources cannot be read to their end, and so cannot be added to.
fn resource(mut resources: &[u8], wanted: u16) -> Option<Option<&[u8]>> {
    let mut found = None;
    while !resources.is_empty() {
        let rest = resources.strip_prefix(b"8BIM")?;
        let (&number, rest) = rest.split_first_chunk::<2>()?;
        // A name of one length byte and as many more, padded to an even length.
        let name = (usize::from(*rest.first()?) + 2) & !1;
        let (&length, rest) = rest.get(name..)?.split_first_chunk::<4>()?;
        let length = u32::from_be_bytes(length) as usize;
        let data = rest.get(..length)?;
        if u16::from_be_bytes(number) == wanted {
            found = found.or(Some(data));
        }
        // The last may lack its padding, which then cannot be followed.
        if rest.len() == length {
            break;
        }
        resources = rest.get(length.checked_add(length % 2)?..)?;
    }
    Some(found)
}

/// IPTC records without the zeros that may pad them.
fn unpadded(records: &[u8]) -> &[u8] {
    let end = records.iter().rposition(|&byte| byte != 0);
    &records[..end.map_or(0, |last| last + 1)]
}

/// The Photoshop resources to save, which hold the IPTC records too, and
/// whether the records have no place there.
fn saved_resources(metadata: &Metadata) -> (Cow<'_, [u8]>, bool) {
    let Metadata {
        iptc, photoshop, ..
    } = metadata;
    if iptc.is_empty() {
        return (photoshop.into(), false);
    }
    match resource(photoshop, IPTC_RESOURCE) {
        Some(None) => {
            let mut all = photoshop.clone();
            if !all.len().is_multiple_of(2) {
                all.push(0);
            }
            all.extend_from_slice(&resources(iptc));
            (all.into(), false)
        }
        Some(Some(held)) => (photoshop.into(), unpadded(held) != unpadded(iptc)),
        None => (photoshop.into(), true),
    }
}

/// Whether the metadata holds something a JPEG file cannot.
pub(crate) fn cannot_hold(metadata: &Metadata) -> bool {
    saved_resources(metadata).1
        || !fits(EXIF, metadata.exif.len())
        || !fits(XMP, metadata.xmp.len())
        || img_core::icc::icc_jpeg_segments(&metadata.color_profile).is_err()
}

/// Puts the metadata of `document` into `encoded`, a JPEG file without any.
pub(crate) fn write(encoded: Vec<u8>, document: &Document) -> std::io::Result<Vec<u8>> {
    let metadata = document.metadata();
    let ours = |block: &&Block| block.format == BlockFormat::Jpeg;
    if metadata.exif.is_empty()
        && metadata.xmp.is_empty()
        && metadata.color_profile.is_empty()
        && metadata.iptc.is_empty()
        && metadata.photoshop.is_empty()
        && !metadata.blocks.iter().any(|block| ours(&block))
    {
        return Ok(encoded);
    }
    // The encoder's own application segment stays first.
    let start = match encoded.get(2..6) {
        Some(&[0xff, APP0, high, low]) => 4 + usize::from(u16::from_be_bytes([high, low])),
        _ => 2,
    };
    let (head, picture) = encoded.split_at(start.min(encoded.len()));
    let mut output = head.to_vec();

    let exif = super::saved_exif(document, MAX_PAYLOAD - EXIF.len())?;
    if !exif.is_empty() && fits(EXIF, exif.len()) {
        segment(&mut output, APP1, EXIF, &exif);
    }
    if !metadata.xmp.is_empty() && fits(XMP, metadata.xmp.len()) {
        segment(&mut output, APP1, XMP, &super::saved_xmp(&metadata.xmp));
    }
    if let Ok(segments) = img_core::icc::icc_jpeg_segments(&metadata.color_profile) {
        output.extend_from_slice(&segments);
    }
    let (photoshop, _) = saved_resources(metadata);
    for part in photoshop.chunks(MAX_PAYLOAD - PHOTOSHOP.len()) {
        segment(&mut output, APP13, PHOTOSHOP, part);
    }
    // Where the table of further pictures is, to be completed below.
    let mut table = None;
    for block in metadata.blocks.iter().filter(ours) {
        if block.place == BlockPlace::Before
            && block.data.len() <= MAX_PAYLOAD
            && let Ok(marker) = u8::try_from(block.kind)
        {
            if marker == APP2 && block.data.starts_with(MPF) {
                table = Some((output.len() + 4, block.data.len()));
            }
            segment(&mut output, marker, &[], &block.data);
        }
    }
    output.extend_from_slice(picture);
    let end = output.len();
    for block in metadata.blocks.iter().filter(ours) {
        if block.place == BlockPlace::Trailer {
            output.extend_from_slice(&block.data);
        }
    }
    if let Some((at, length)) = table {
        let payload = &mut output[at..at + length];
        if let Some(pictures) = Pictures::find(payload) {
            let base = at + MPF.len();
            // The first picture is the one just encoded; a table too short to
            // describe it stays as it is.
            if pictures.count > 0 {
                pictures.set(payload, pictures.table + 4, end as u32);
            }
            pictures.offsets(payload, |relative| {
                u32::try_from(end + relative as usize - base).ok()
            });
        }
    }
    Ok(output)
}

/// Whether the EXIF block of another format can be read as a tree, for the
/// formats that rebuild it.
pub(crate) fn exif_tree(block: &[u8]) -> Option<Tree> {
    let tiff = Tiff::new(block)?;
    Tree::read(tiff, tiff.first()?, &|_| false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_accepts_unpadded_odd_length_final_8bim_resource() {
        // 8BIM resource id 0x0425, empty name (\0\0), length 3, 3 bytes data (no trailing pad).
        let mut photoshop = b"8BIM\x04\x25\x00\x00\x00\x00\x00\x03abc".to_vec();
        assert_eq!(resource(&photoshop, 0x0425), Some(Some(b"abc".as_slice())));
        assert_eq!(resource(&photoshop, IPTC_RESOURCE), Some(None));

        let meta = Metadata {
            photoshop: photoshop.clone(),
            iptc: vec![0x1c, 0x02, 0x00, 0x00, 0x02, b'h', b'i'],
            ..Metadata::default()
        };
        let (saved, overflow) = saved_resources(&meta);
        assert!(!overflow);
        // Must have inserted the missing 1-byte pad so the appended IPTC block starts even.
        photoshop.push(0);
        assert_eq!(&saved[..photoshop.len()], photoshop.as_slice());
        assert_eq!(
            resource(&saved, IPTC_RESOURCE),
            Some(Some(meta.iptc.as_slice()))
        );
    }
}
