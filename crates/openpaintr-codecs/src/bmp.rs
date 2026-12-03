//! Windows bitmaps, through JFLib.

use std::io::{self, Write};

use gfx::Surface;
use img_core::{ImgDec, ImgMeta, ImgOpt};
use openpaintr_core::{Document, Pixel, try_vec_with_capacity};

use crate::{
    Alpha, Blocks, Capabilities, Codec, Decoded, Format, Job, Loss, MetadataKinds, OptionSpec,
    Options, Probe, Source, jflib, losses_of,
};

const FORMAT: Format = Format {
    id: "openpaintr.bmp",
    name_key: "bmp-image",
    name: "BMP image",
    extensions: &["bmp", "dib", "rle"],
    media_type: "image/bmp",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: false,
        blend_modes: false,
        alpha: Alpha::Full,
        animation: false,
        lossy: false,
        metadata: MetadataKinds {
            resolution: true,
            color_profile: false,
            exif: false,
            xmp: false,
            iptc: false,
            blocks: Blocks::None,
        },
        max_side: None,
    },
};

/// The sizes of the headers that a bitmap without its file header begins with.
const HEADER_SIZES: [u32; 6] = [12, 40, 52, 56, 108, 124];

/// Reads a bitmap, adding the file header that one stored without it lacks.
fn decode_bitmap(data: &[u8], surface: &mut Surface, dec: &ImgDec, meta: &mut ImgMeta) -> i32 {
    if data.starts_with(b"BM") {
        return img_bmp::decode_ex(data, surface, dec, meta);
    }
    match with_file_header(data) {
        Some(file) => img_bmp::decode_ex(&file, surface, dec, meta),
        None => img_core::ERR_HDR,
    }
}

/// `data`, which begins with a bitmap's information header, as a whole file.
/// `None` if the header is not one, or there is no memory for the copy.
fn with_file_header(data: &[u8]) -> Option<Vec<u8>> {
    let word = |at: usize| {
        data.get(at..at + 4)?
            .try_into()
            .ok()
            .map(u32::from_le_bytes)
    };
    let short = |at: usize| {
        data.get(at..at + 2)?
            .try_into()
            .ok()
            .map(u16::from_le_bytes)
    };
    let size = word(0)?;
    if !HEADER_SIZES.contains(&size) {
        return None;
    }
    // The pixels follow the header, any color masks, and the palette.
    let (bits, masks, entry) = if size == 12 {
        (short(10)?, 0, 3)
    } else {
        let masks = match (size, word(16)?) {
            (40, 3) => 12,
            (40, 6) => 16,
            _ => 0,
        };
        (short(14)?, masks, 4)
    };
    let used = if size == 12 { 0 } else { word(32)? };
    let colors = match bits {
        1..=8 if used == 0 => 1 << bits,
        _ => used,
    };
    let palette = colors.min(1 << 16) * entry;
    let offset = 14 + size + masks + palette;
    let length = u32::try_from(data.len()).ok()?.checked_add(14)?;
    let mut file = try_vec_with_capacity(data.len().checked_add(14)?).ok()?;
    file.extend_from_slice(b"BM");
    for value in [length, 0, offset] {
        file.extend_from_slice(&value.to_le_bytes());
    }
    file.extend_from_slice(data);
    Some(file)
}

pub struct BmpCodec;

impl Codec for BmpCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if head.starts_with(b"BM") {
            return Probe::Certain;
        }
        match head.first_chunk() {
            Some(bytes) if HEADER_SIZES.contains(&u32::from_le_bytes(*bytes)) => Probe::Possible,
            _ => Probe::No,
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        jflib::decode(input, job, decode_bitmap, Loss::Pages)
    }

    fn options(&self) -> &[OptionSpec] {
        jflib::DEPTH_OPTIONS
    }

    fn encode(
        &self,
        document: &Document,
        options: &Options,
        output: &mut dyn Write,
        job: &Job,
    ) -> io::Result<()> {
        let (bitdepth, background) = jflib::depth(options)?;
        let settings = ImgOpt {
            bitdepth,
            ..ImgOpt::default()
        };
        jflib::encode(
            document,
            background,
            settings,
            img_bmp::encode_opt,
            output,
            job,
        )
    }

    fn preview(&self, options: &Options, pixels: &mut [Pixel]) {
        jflib::preview_depth(options, pixels);
    }

    fn losses(&self, document: &Document, options: &Options) -> Vec<Loss> {
        let mut losses = losses_of(&FORMAT, document);
        jflib::depth_losses(options, &mut losses);
        losses
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headerless_alpha_bitfields_reserves_16_byte_mask_header() {
        let mut dib = Vec::new();
        dib.extend_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER
        dib.extend_from_slice(&1i32.to_le_bytes()); // width
        dib.extend_from_slice(&1i32.to_le_bytes()); // height
        dib.extend_from_slice(&1u16.to_le_bytes()); // planes
        dib.extend_from_slice(&32u16.to_le_bytes()); // bpp
        dib.extend_from_slice(&6u32.to_le_bytes()); // BI_ALPHABITFIELDS
        dib.extend_from_slice(&4u32.to_le_bytes()); // image size
        dib.extend_from_slice(&[0; 16]); // pels + colors used/important
        // 16 bytes RGBA masks + 4 bytes pixel
        dib.extend_from_slice(&[0xff; 20]);

        let wrapped = with_file_header(&dib).expect("wrapped DIB");
        assert_eq!(&wrapped[..2], b"BM");
        let pixel_offset = u32::from_le_bytes(wrapped[10..14].try_into().unwrap());
        assert_eq!(pixel_offset, 14 + 40 + 16);
    }
}
