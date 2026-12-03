//! The metadata of files, which codecs read into a document and write back:
//! nothing a file holds is dropped without saying so. Fields that describe the
//! picture are corrected when saving, and the rest is carried over as it was.

use std::io;

use gfx::{FMT_ARGB, Surface};
use img_core::ImgOpt;
use openpaintr_core::{
    Document, MAX_METADATA_BLOCK, MAX_METADATA_BYTES, Metadata, Pixel, try_vec_with_capacity,
};

use crate::Loss;

pub(crate) mod exif;
pub(crate) mod jpeg;
pub(crate) mod png;
pub(crate) mod tiff;

/// What is left of the limit on a document's metadata while a file is read, so
/// that what fits is kept and no more is copied.
pub(crate) struct Budget(usize);

impl Budget {
    pub fn new() -> Self {
        Self(MAX_METADATA_BYTES)
    }

    /// Whether a block of `length` bytes fits, which then is counted.
    pub fn take(&mut self, length: usize) -> bool {
        let fits = length <= MAX_METADATA_BLOCK && length <= self.0;
        if fits {
            self.0 -= length;
        }
        fits
    }

    /// Counts no longer a block that was left out after all.
    pub fn give_back(&mut self, length: usize) {
        self.0 += length;
    }
}

/// Gives `document` the metadata read from its file, which it shows the picture
/// of. What passes the limits is left out, from the data past the end of the
/// image to all of it, and reported in `losses`.
pub(crate) fn attach(document: &mut Document, mut metadata: Metadata, losses: &mut Vec<Loss>) {
    // The resolution is the one the image was read with.
    metadata.resolution = document.metadata().resolution;
    if metadata.check().is_err() {
        if !losses.contains(&Loss::MetadataDiscarded) {
            losses.push(Loss::MetadataDiscarded);
        }
        metadata
            .blocks
            .retain(|block| block.data.len() <= openpaintr_core::MAX_METADATA_BLOCK / 4);
    }
    // Without the rest, the metadata stays as it was.
    let _ = document.set_metadata(metadata);
    document.mark_source_picture();
}

/// Whether the maker's data in the EXIF block is no longer where the camera put
/// it: the block was built anew, from the tags of a TIFF file or the items of a
/// PDN file, which is known by its layout being the one this program builds.
pub(crate) fn maker_note_moved(metadata: &Metadata) -> bool {
    exif::has_maker_note(&metadata.exif)
        && jpeg::exif_tree(&metadata.exif).is_some_and(|tree| tree.to_block() == metadata.exif)
}

/// Whether the thumbnail of the document's EXIF block no longer shows its
/// picture: it changed, or was turned upright when opening.
fn thumbnail_is_old(document: &Document) -> bool {
    !document.has_source_picture() || exif::orientation(&document.metadata().exif) != 1
}

/// Whether a save keeps a preview that shows another picture, because it cannot
/// be rewritten.
pub(crate) fn thumbnail_stays_old(document: &Document) -> bool {
    thumbnail_is_old(document)
        && exif::thumbnail(&document.metadata().exif) == exif::Thumbnail::Other
}

/// The EXIF block to save with `document`, of at most `limit` bytes if its
/// thumbnail grows: its fields describe the picture, and so does its thumbnail.
/// Empty if the document has none.
pub(crate) fn saved_exif(document: &Document, limit: usize) -> io::Result<Vec<u8>> {
    let source = &document.metadata().exif;
    if source.is_empty() {
        return Ok(Vec::new());
    }
    let (width, height) = document.dimensions();
    let picture = exif::Picture { width, height };
    let block = exif::correct(source, &picture);
    let exif::Thumbnail::Jpeg { at, length } = exif::thumbnail(&block) else {
        return Ok(block);
    };
    if !thumbnail_is_old(document) {
        return Ok(block);
    }
    // As large as the old one.
    let side = jpeg::dimensions(&block[at..at + length])
        .map_or(160, |(width, height)| width.max(height))
        .clamp(16, 512);
    let scaled = Scaled::new(document, side)?;
    // The best quality that fits where the old one was, or else one at the end.
    let mut images = Vec::new();
    for quality in [85, 70, 55, 40] {
        let image = scaled.jpeg(quality)?;
        let fits = image.len() <= length;
        images.push(image);
        if fits {
            break;
        }
    }
    let last = images.len() - 1;
    let in_place = images[last].len() <= length;
    let order: Vec<usize> = if in_place {
        vec![last]
    } else {
        (0..=last).collect()
    };
    for index in order {
        if let Some(replaced) =
            exif::replace_thumbnail(&block, &images[index], scaled.size, limit.max(block.len()))
        {
            return Ok(replaced);
        }
    }
    Ok(block)
}

/// The XMP packet to save, with the orientation it may state made normal.
pub(crate) fn saved_xmp(xmp: &[u8]) -> Vec<u8> {
    let mut xmp = xmp.to_vec();
    // The value is one digit, as an attribute or as the text of an element.
    for (before, after) in [
        (&b"tiff:Orientation=\""[..], b'"'),
        (b"tiff:Orientation='", b'\''),
        (b"<tiff:Orientation>", b'<'),
    ] {
        let mut from = 0;
        while let Some(found) = xmp[from..]
            .windows(before.len())
            .position(|window| window == before)
        {
            let digit = from + found + before.len();
            if xmp.get(digit).is_some_and(u8::is_ascii_digit) && xmp.get(digit + 1) == Some(&after)
            {
                xmp[digit] = b'1';
            }
            from = digit;
        }
    }
    xmp
}

/// A copy of the picture within a square, over white.
struct Scaled {
    size: (u32, u32),
    pixels: Vec<Pixel>,
}

impl Scaled {
    /// Averages the pixels each point of the copy covers.
    fn new(document: &Document, side: u32) -> io::Result<Self> {
        let (width, height) = document.dimensions();
        let long = width.max(height);
        let side = side.min(long);
        let scale = |value: u32| {
            ((u64::from(value) * u64::from(side) + u64::from(long) / 2) / u64::from(long)).max(1)
                as u32
        };
        let size = (scale(width), scale(height));
        let source = document.composite()?;
        let white = Pixel([255, 255, 255, 255]);
        let mut pixels = try_vec_with_capacity(size.0 as usize * size.1 as usize)?;
        let range = |index: u32, from: u32, to: u32| {
            let at = |i: u32| (u64::from(i) * u64::from(from) / u64::from(to)) as u32;
            at(index)..at(index + 1).max(at(index) + 1)
        };
        for y in 0..size.1 {
            for x in 0..size.0 {
                let (mut sum, mut count) = ([0u64; 3], 0);
                for from_y in range(y, height, size.1) {
                    for from_x in range(x, width, size.0) {
                        let index = from_y as usize * width as usize + from_x as usize;
                        let pixel = source[index].over(white, 255);
                        for (sum, value) in sum.iter_mut().zip(pixel.0) {
                            *sum += u64::from(value);
                        }
                        count += 1;
                    }
                }
                let [red, green, blue] = sum.map(|sum| ((sum + count / 2) / count) as u8);
                pixels.push(Pixel([red, green, blue, 255]));
            }
        }
        Ok(Self { size, pixels })
    }

    fn jpeg(&self, quality: u32) -> io::Result<Vec<u8>> {
        let (width, height) = (self.size.0 as i32, self.size.1 as i32);
        let surface = Surface {
            px: self.pixels.iter().flat_map(|p| p.to_bgra()).collect(),
            w: width,
            h: height,
            stride: width * 4,
            fmt: FMT_ARGB,
            ..Surface::default()
        };
        let options = ImgOpt {
            quality,
            ..ImgOpt::default()
        };
        let mut bytes = Vec::new();
        match img_jpeg::encode_opt(&surface, &options, &mut bytes) {
            0 => Ok(bytes),
            _ => Err(crate::messages::invalid_image()),
        }
    }
}
