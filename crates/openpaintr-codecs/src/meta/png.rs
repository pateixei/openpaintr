//! The chunks of a PNG file that hold information besides the picture.

use std::io;

use openpaintr_core::{Block, BlockFormat, BlockPlace, Document, MAX_BLOCKS, Metadata};

use crate::Loss;

use super::Budget;

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The header of an international text chunk holding XMP, uncompressed.
const XMP: &[u8] = b"XML:com.adobe.xmp\0\0\0\0\0";
const PROFILE_NAME: &[u8] = b"ICC profile\0\0";
/// Meters in an inch.
const INCH: f64 = 0.0254;
/// The most bytes of a stored block of a zlib stream.
const STORED: usize = 65535;

struct Chunk<'a> {
    kind: [u8; 4],
    data: &'a [u8],
    /// The whole chunk, with its length and checksum.
    whole: &'a [u8],
}

/// The chunks of a file, up to its end chunk or the first that is cut short.
fn chunks(bytes: &[u8]) -> impl Iterator<Item = Chunk<'_>> {
    let mut rest = bytes.get(SIGNATURE.len()..).unwrap_or_default();
    std::iter::from_fn(move || {
        let (&length, tail) = rest.split_first_chunk::<4>()?;
        let length = u32::from_be_bytes(length) as usize;
        let (&kind, tail) = tail.split_first_chunk::<4>()?;
        let data = tail.get(..length)?;
        let whole = rest.get(..length.checked_add(12)?)?;
        rest = if &kind == b"IEND" {
            &[]
        } else {
            &rest[whole.len()..]
        };
        Some(Chunk { kind, data, whole })
    })
}

/// What follows the end chunk of a file.
fn trailer(bytes: &[u8]) -> &[u8] {
    let mut end = SIGNATURE.len();
    for chunk in chunks(bytes) {
        end += chunk.whole.len();
        if &chunk.kind == b"IEND" {
            return bytes.get(end..).unwrap_or_default();
        }
    }
    &[]
}

/// Whether a chunk belongs to how the picture is stored, which a save replaces
/// with its own.
fn describes_encoding(chunk: &Chunk) -> bool {
    match &chunk.kind {
        b"IHDR" | b"PLTE" | b"IDAT" | b"IEND" | b"tRNS" | b"iCCP" => true,
        // Of an animation, whose other frames do not open.
        b"acTL" | b"fcTL" | b"fdAT" => true,
        // In terms of the old color type.
        b"sBIT" | b"bKGD" | b"hIST" => true,
        // A resolution in meters is read into the document.
        b"pHYs" => chunk.data.get(8) == Some(&1),
        _ => false,
    }
}

/// Whether a chunk stays valid after the picture changes: those marked safe to
/// copy, and the known ones that do not describe pixel values.
fn outlives_changes(kind: u32) -> bool {
    let kind = kind.to_be_bytes();
    kind[3].is_ascii_lowercase()
        || matches!(
            &kind,
            b"cHRM" | b"gAMA" | b"sRGB" | b"cICP" | b"mDCV" | b"cLLI" | b"tIME" | b"sPLT"
        )
}

/// What a PNG file holds besides its picture. The resolution and the profile are
/// read with the picture: `profile` is the one found.
pub(crate) fn read(bytes: &[u8], profile: &[u8], losses: &mut Vec<Loss>) -> Metadata {
    let mut metadata = Metadata::default();
    // A profile of gray pixels says nothing about the colors of the opened image.
    let gray = chunks(bytes)
        .next()
        .and_then(|header| header.data.get(9))
        .is_some_and(|color| matches!(color, 0 | 4));
    let mut budget = Budget::new();
    if chunks(bytes).any(|chunk| &chunk.kind == b"iCCP") {
        if !gray && !profile.is_empty() && budget.take(profile.len()) {
            metadata.color_profile = profile.to_vec();
        } else {
            losses.push(Loss::ProfileDiscarded);
        }
    }
    let mut left_out = false;
    // The chunks with fields of their own come first, and then the data past
    // the end, so that others do not take their room.
    let mut field = |kind: &[u8; 4], prefix: &[u8], value: &mut Vec<u8>| {
        let chunk =
            chunks(bytes).find(|chunk| &chunk.kind == kind && chunk.data.starts_with(prefix))?;
        if budget.take(chunk.data.len() - prefix.len()) {
            *value = chunk.data[prefix.len()..].to_vec();
        } else {
            left_out = true;
        }
        Some(chunk.data.as_ptr())
    };
    let fields = [
        field(b"eXIf", &[], &mut metadata.exif),
        field(b"iTXt", XMP, &mut metadata.xmp),
    ];
    let trailer = trailer(bytes);
    let keeps_trailer = !trailer.is_empty() && budget.take(trailer.len());
    left_out |= !trailer.is_empty() && !keeps_trailer;
    let mut place = BlockPlace::Before;
    for chunk in chunks(bytes) {
        if &chunk.kind == b"IDAT" {
            place = BlockPlace::After;
        }
        if describes_encoding(&chunk) || fields.contains(&Some(chunk.data.as_ptr())) {
            continue;
        }
        if &chunk.kind == b"eXIf" {
            left_out = true;
            continue;
        }
        if metadata.blocks.len() < MAX_BLOCKS && budget.take(chunk.data.len()) {
            metadata.blocks.push(Block {
                format: BlockFormat::Png,
                kind: u32::from_be_bytes(chunk.kind),
                place,
                data: chunk.data.to_vec(),
            });
        } else {
            left_out = true;
        }
    }
    if keeps_trailer {
        // It takes the place of the last block if there are as many as can be.
        if metadata.blocks.len() == MAX_BLOCKS {
            metadata.blocks.pop();
            left_out = true;
        }
        metadata.blocks.push(Block {
            format: BlockFormat::Png,
            kind: 0,
            place: BlockPlace::Trailer,
            data: trailer.to_vec(),
        });
    }
    if left_out {
        losses.push(Loss::MetadataDiscarded);
    }
    read_cicp(bytes, &mut metadata, losses);
    metadata
}

/// What a `cICP` chunk adds to what the file's profile says. Without a profile,
/// a chunk of Display P3 gives the document that profile (sRGB is what it has
/// without one), and a chunk of a high dynamic range is reported, as the colors
/// are shown without tone mapping.
fn read_cicp(bytes: &[u8], metadata: &mut Metadata, losses: &mut Vec<Loss>) {
    let Some(chunk) = chunks(bytes).find(|chunk| &chunk.kind == b"cICP") else {
        return;
    };
    let cicp = openpaintr_core::describe_cicp(chunk.data);
    if cicp == openpaintr_core::Cicp::Hdr {
        losses.push(Loss::HdrNotToneMapped);
    } else if metadata.color_profile.is_empty()
        && let Some(profile) = openpaintr_core::cicp_profile(cicp)
    {
        metadata.color_profile = profile.to_vec();
    }
}

/// Whether the document holds data that followed the end of a PNG file.
pub(crate) fn has_trailer(document: &Document) -> bool {
    document
        .metadata()
        .blocks
        .iter()
        .any(|block| block.format == BlockFormat::Png && block.place == BlockPlace::Trailer)
}

/// Whether a save of `document` leaves out chunks that its changes made invalid.
pub(crate) fn drops_chunks(document: &Document) -> bool {
    !document.has_source_picture()
        && document.metadata().blocks.iter().any(|block| {
            block.format == BlockFormat::Png
                && block.place != BlockPlace::Trailer
                && !outlives_changes(block.kind)
        })
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

fn push(output: &mut Vec<u8>, kind: [u8; 4], data: &[&[u8]]) -> io::Result<()> {
    let length: usize = data.iter().map(|part| part.len()).sum();
    let length = u32::try_from(length).map_err(|_| crate::invalid_option())?;
    output.extend_from_slice(&length.to_be_bytes());
    let start = output.len();
    output.extend_from_slice(&kind);
    for part in data {
        output.extend_from_slice(part);
    }
    let crc = crc32(&output[start..]);
    output.extend_from_slice(&crc.to_be_bytes());
    Ok(())
}

/// `bytes` as a zlib stream that stores them as they are.
fn stored(bytes: &[u8]) -> Vec<u8> {
    let mut stream = vec![0x78, 0x01];
    let count = bytes.len().div_ceil(STORED).max(1);
    for index in 0..count {
        let part = &bytes[index * STORED..bytes.len().min((index + 1) * STORED)];
        stream.push(u8::from(index + 1 == count));
        let length = part.len() as u16;
        stream.extend_from_slice(&length.to_le_bytes());
        stream.extend_from_slice(&(!length).to_le_bytes());
        stream.extend_from_slice(part);
    }
    let (a, b) = bytes.iter().fold((1u32, 0u32), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65521;
        (a, (b + a) % 65521)
    });
    stream.extend_from_slice(&(b << 16 | a).to_be_bytes());
    stream
}

/// Puts the metadata of `document` into `encoded`, a PNG file without any.
pub(crate) fn write(encoded: Vec<u8>, document: &Document) -> io::Result<Vec<u8>> {
    let metadata = document.metadata();
    // Documents at the default resolution state none, as before.
    let resolution = metadata.resolution != Default::default();
    let unchanged = document.has_source_picture();
    let has_profile = !metadata.color_profile.is_empty();
    let blocks = || {
        metadata.blocks.iter().filter(move |block| {
            block.format == BlockFormat::Png
                && (!has_profile || &block.kind.to_be_bytes() != b"sRGB")
                && (unchanged || block.place == BlockPlace::Trailer || outlives_changes(block.kind))
        })
    };
    if !resolution
        && metadata.color_profile.is_empty()
        && metadata.exif.is_empty()
        && metadata.xmp.is_empty()
        && blocks().next().is_none()
    {
        return Ok(encoded);
    }
    let mut rest = chunks(&encoded);
    let Some(header) = rest.next() else {
        return Err(crate::messages::invalid_image());
    };
    let mut output = SIGNATURE.to_vec();
    output.extend_from_slice(header.whole);
    // Everything goes before the palette, where color chunks must be.
    if resolution && !blocks().any(|block| &block.kind.to_be_bytes() == b"pHYs") {
        let (x, y) = document.resolution_dpi();
        let per_meter = |dpi: f64| ((dpi / INCH).round() as u32).to_be_bytes();
        push(&mut output, *b"pHYs", &[&per_meter(x), &per_meter(y), &[1]])?;
    }
    if !metadata.color_profile.is_empty() {
        let profile = stored(&metadata.color_profile);
        push(&mut output, *b"iCCP", &[PROFILE_NAME, &profile])?;
    }
    let exif = super::saved_exif(document, openpaintr_core::MAX_METADATA_BLOCK)?;
    if !exif.is_empty() {
        push(&mut output, *b"eXIf", &[&exif])?;
    }
    if !metadata.xmp.is_empty() {
        push(
            &mut output,
            *b"iTXt",
            &[XMP, &super::saved_xmp(&metadata.xmp)],
        )?;
    }
    for block in blocks().filter(|block| block.place == BlockPlace::Before) {
        push(&mut output, block.kind.to_be_bytes(), &[&block.data])?;
    }
    for chunk in rest.filter(|chunk| &chunk.kind != b"IEND") {
        output.extend_from_slice(chunk.whole);
    }
    for block in blocks().filter(|block| block.place == BlockPlace::After) {
        push(&mut output, block.kind.to_be_bytes(), &[&block.data])?;
    }
    push(&mut output, *b"IEND", &[])?;
    for block in blocks().filter(|block| block.place == BlockPlace::Trailer) {
        output.extend_from_slice(&block.data);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openpaintr_core::Pixel;

    #[test]
    fn duplicate_exif_reports_discarded_and_iccp_suppresses_srgb() -> io::Result<()> {
        let mut doc = Document::new(2, 2)?;
        doc.fill_layer(0, Pixel([10, 20, 30, 255]))?;
        let mut base = Vec::new();
        doc.write_png(&mut base)?;

        let mut with_dup = SIGNATURE.to_vec();
        let mut rest = chunks(&base);
        let ihdr = rest.next().expect("IHDR");
        with_dup.extend_from_slice(ihdr.whole);
        push(&mut with_dup, *b"eXIf", &[b"II*\0\x08\0\0\0\0\0\0\0\0\0"])?;
        push(&mut with_dup, *b"eXIf", &[b"II*\0\x08\0\0\0\0\0\0\0\0\0"])?;
        for chunk in rest {
            with_dup.extend_from_slice(chunk.whole);
        }

        let mut losses = Vec::new();
        let parsed = read(&with_dup, &[], &mut losses);
        assert!(losses.contains(&Loss::MetadataDiscarded));
        assert!(
            parsed
                .blocks
                .iter()
                .all(|b| &b.kind.to_be_bytes() != b"eXIf")
        );

        let mut doc_with_profile = Document::new(2, 2)?;
        doc_with_profile.set_metadata(Metadata {
            color_profile: vec![1, 2, 3, 4],
            blocks: vec![Block {
                format: BlockFormat::Png,
                kind: u32::from_be_bytes(*b"sRGB"),
                place: BlockPlace::Before,
                data: vec![0],
            }],
            ..Metadata::default()
        })?;
        let written = write(base, &doc_with_profile)?;
        assert!(chunks(&written).any(|c| &c.kind == b"iCCP"));
        assert!(!chunks(&written).any(|c| &c.kind == b"sRGB"));
        Ok(())
    }
}
