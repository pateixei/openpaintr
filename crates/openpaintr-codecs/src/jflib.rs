//! What the codecs built on JFLib share: reading under limits, turning its
//! surfaces into documents, and writing composites.

use std::io::{self, Write};

use gfx::{FMT_ARGB, FMT_PARGB, FMT_XRGB, Surface};
use img_core::{
    ERR_CANCEL, ERR_DIMS, ERR_LIMIT, ERR_NOMEM, ERR_UNSUPPORTED, IMF_ANIMATED, IMF_FLOAT,
    IMF_ORIENT_APPLIED, IMG_MAXDIM, IMGD_EXIF, IMGD_ICC, IMGD_PROBE, IMGD_STRAIGHT, IMGD_XMP,
    IMM_PAL, IMM_RGB, IMM_YCC, IMR_INCH, IOF_EMBED_EXIF, IOF_EMBED_ICC, IOF_EMBED_XMP, ImgDec,
    ImgMeta, ImgOpt,
};
use openpaintr_core::{
    DEFAULT_DPI, Document, MAX_METADATA_BLOCK, MAX_PIXELS, Metadata, Pixel, check_image_dimensions,
    out_of_memory, try_vec_with_capacity,
};

use crate::messages::{invalid_image, unsupported_variant};
use crate::meta;
use crate::{
    Choice, Decoded, Job, Loss, MetadataKinds, OptionKind, OptionSpec, Options, Source,
    invalid_option,
};

/// Whether a file keeps transparency, in 32 bits, or not, in 24.
pub(crate) const DEPTH: OptionSpec = OptionSpec {
    key: "depth",
    label_key: "color-depth",
    heading_key: None,
    kind: OptionKind::Choice {
        choices: &[
            Choice {
                value: "32",
                label_key: "png-rgba32",
            },
            Choice {
                value: "24",
                label_key: "depth-24",
            },
        ],
        default: "32",
    },
};

/// The color behind transparency, in files that keep none.
pub(crate) const BACKGROUND: OptionSpec = OptionSpec {
    key: "background",
    label_key: "background-color",
    heading_key: None,
    kind: OptionKind::Color {
        default: [255, 255, 255],
    },
};

pub(crate) const DEPTH_OPTIONS: &[OptionSpec] = &[DEPTH, BACKGROUND];

/// The bits per pixel that [`DEPTH`] asks for, and the background to flatten
/// onto when they hold no transparency.
pub(crate) fn depth(options: &Options) -> io::Result<(u32, Option<[u8; 3]>)> {
    let bits: u32 = options
        .choice("depth")?
        .parse()
        .map_err(|_| invalid_option())?;
    let background = options.color("background")?;
    Ok((bits, (bits == 24).then_some(background)))
}

pub(crate) fn preview_depth(options: &Options, pixels: &mut [Pixel]) {
    if depth(options).is_ok_and(|(_, background)| background.is_some()) {
        crate::flatten_preview(options, pixels);
    }
}

/// Adds the transparency that 24 bits do not keep.
pub(crate) fn depth_losses(options: &Options, losses: &mut Vec<Loss>) {
    if depth(options).is_ok_and(|(_, background)| background.is_some()) {
        losses.push(Loss::TransparencyRemoved);
    }
}

/// Paint.NET's quality, 0 to 100, as JFLib takes it: from 1, 0 meaning its
/// default.
pub(crate) fn quality(options: &Options) -> io::Result<u32> {
    one_or_more(options.integer("quality")?)
}

pub(crate) fn one_or_more(value: i64) -> io::Result<u32> {
    u32::try_from(value.max(1)).map_err(|_| invalid_option())
}

/// A reader of JFLib: the file, the surface to fill, options, and what it found.
pub(crate) type Decoder = fn(&[u8], &mut Surface, &ImgDec, &mut ImgMeta) -> i32;
/// A writer of JFLib.
pub(crate) type Encoder = fn(&Surface, &ImgOpt, &mut Vec<u8>) -> i32;

fn failure(code: i32, job: &Job, dims_too_large: bool) -> io::Error {
    // A cancelled codec reports one of several codes.
    if let Err(error) = job.cancel.check() {
        return error;
    }
    match code {
        ERR_LIMIT => openpaintr_core::image_too_large(),
        ERR_DIMS if dims_too_large => openpaintr_core::image_too_large(),
        ERR_NOMEM => out_of_memory(),
        ERR_UNSUPPORTED => unsupported_variant(),
        ERR_CANCEL => io::Error::from(io::ErrorKind::Interrupted),
        _ => invalid_image(),
    }
}

fn header_dims_too_large(meta: &ImgMeta, maxpx: u64, limits: &crate::ReadLimits) -> bool {
    meta.w > IMG_MAXDIM
        || meta.h > IMG_MAXDIM
        || meta.w > limits.max_side
        || meta.h > limits.max_side
        || (meta.w > 0 && meta.h > 0 && u64::from(meta.w) * u64::from(meta.h) > maxpx)
}

/// Reads a file as a document of one layer, with its orientation applied.
/// `several` is the loss reported when the file holds more than one image.
pub(crate) fn decode(
    input: &mut dyn Source,
    job: &Job,
    decoder: Decoder,
    several: Loss,
) -> io::Result<Decoded> {
    job.cancel.check()?;
    let bytes = job.limits.read_file(input)?;
    decode_bytes(&bytes, job, decoder, several)
}

pub(crate) fn decode_bytes(
    bytes: &[u8],
    job: &Job,
    decoder: Decoder,
    several: Loss,
) -> io::Result<Decoded> {
    decode_flags(bytes, job, decoder, several, 0).map(|(decoded, _)| decoded)
}

/// Reads a file with the metadata kinds supported by the format (`color_profile`,
/// `exif`, `xmp`), enforcing color-model compatibility and metadata byte budgets.
pub(crate) fn decode_with_metadata(
    input: &mut dyn Source,
    job: &Job,
    decoder: Decoder,
    several: Loss,
    kinds: MetadataKinds,
) -> io::Result<Decoded> {
    job.cancel.check()?;
    let bytes = job.limits.read_file(input)?;
    let mut extra = 0;
    if kinds.color_profile {
        extra |= IMGD_ICC;
    }
    if kinds.exif {
        extra |= IMGD_EXIF;
    }
    if kinds.xmp {
        extra |= IMGD_XMP;
    }
    let (mut decoded, meta) = decode_flags(&bytes, job, decoder, several, extra)?;
    let mut budget = meta::Budget::new();
    let mut metadata = Metadata::default();
    let mut discarded = false;
    if !meta.icc.is_empty() {
        let rgb_profile = matches!(meta.model, 0 | IMM_RGB | IMM_YCC | IMM_PAL);
        if rgb_profile && budget.take(meta.icc.len()) {
            metadata.color_profile = meta.icc;
        } else {
            decoded.losses.push(Loss::ProfileDiscarded);
        }
    }
    if !meta.exif.is_empty() {
        if budget.take(meta.exif.len()) {
            metadata.exif = meta.exif;
        } else {
            discarded = true;
        }
    }
    if !meta.xmp.is_empty() {
        if budget.take(meta.xmp.len()) {
            metadata.xmp = meta.xmp;
        } else {
            discarded = true;
        }
    }
    if discarded {
        decoded.losses.push(Loss::MetadataDiscarded);
    }
    if metadata != Metadata::default() {
        let Decoded { document, losses } = &mut decoded;
        meta::attach(document, metadata, losses);
    } else {
        decoded.document.mark_source_picture();
    }
    Ok(decoded)
}

fn decode_flags(
    bytes: &[u8],
    job: &Job,
    decoder: Decoder,
    several: Loss,
    extra: u32,
) -> io::Result<(Decoded, ImgMeta)> {
    job.cancel.check()?;
    let maxpx = job.limits.max_pixels.clamp(1, MAX_PIXELS);
    let options = |flags| ImgDec {
        flags: IMGD_STRAIGHT | flags,
        maxpx,
        maxmem: maxpx
            .saturating_mul(8)
            .saturating_add(128 * 1024)
            .min(MAX_PIXELS * 8),
        cancel: Some(job.cancel.flag()),
        ..ImgDec::default()
    };
    // The header alone first, so that nothing is allocated for a refused size.
    let (mut surface, mut header) = (Surface::default(), ImgMeta::default());
    let code = decoder(bytes, &mut surface, &options(IMGD_PROBE), &mut header);
    if code != 0 {
        return Err(failure(
            code,
            job,
            header_dims_too_large(&header, maxpx, &job.limits),
        ));
    }
    check_image_dimensions(header.w, header.h, 1)?;
    job.limits.check_image(header.w, header.h, 1)?;
    if header.flags & IMF_FLOAT != 0 {
        return Err(unsupported_variant());
    }

    let (mut surface, mut meta) = (Surface::default(), ImgMeta::default());
    let code = decoder(bytes, &mut surface, &options(extra), &mut meta);
    if code != 0 {
        return Err(failure(
            code,
            job,
            header_dims_too_large(&meta, maxpx, &job.limits),
        ));
    }
    job.cancel.check()?;
    let width = u32::try_from(surface.w).map_err(|_| invalid_image())?;
    let height = u32::try_from(surface.h).map_err(|_| invalid_image())?;
    check_image_dimensions(width, height, 1)?;
    job.limits.check_image(width, height, 1)?;
    if !matches!(surface.fmt, FMT_ARGB | FMT_XRGB | FMT_PARGB) {
        return Err(unsupported_variant());
    }
    let row = width as usize * 4;
    let stride = usize::try_from(surface.stride).unwrap_or_default();
    if stride < row || surface.px.len() / stride < height as usize {
        return Err(invalid_image());
    }
    if surface.fmt == FMT_PARGB {
        img_core::meta::unpremultiply(&mut surface);
    }
    let mut pixels = try_vec_with_capacity(width as usize * height as usize)?;
    let opaque = surface.fmt == FMT_XRGB;
    for line in surface.px.chunks_exact(stride).take(height as usize) {
        for &bgra in line[..row].as_chunks::<4>().0 {
            let mut pixel = Pixel::from_bgra(bgra);
            if opaque {
                pixel.0[3] = 255;
            }
            pixels.push(pixel);
        }
    }
    drop(surface);

    let mut size = (width, height);
    let dots = |value: u32| (value > 0).then(|| f64::from(value) / 65536.0);
    let mut resolution = dots(meta.dpix).zip(dots(meta.dpiy));
    if meta.flags & IMF_ORIENT_APPLIED == 0 && (2..=8).contains(&meta.orient) {
        pixels = oriented(&pixels, size, meta.orient)?;
        if meta.orient >= 5 {
            size = (height, width);
            resolution = resolution.map(|(x, y)| (y, x));
        }
    }
    let mut losses = Vec::new();
    if meta.flags & IMF_ANIMATED != 0 || meta.frames > 1 {
        losses.push(several);
    }
    if meta.bits > 8 {
        losses.push(Loss::Depth);
    }
    let decoded = Decoded {
        document: Document::from_pixels(size.0, size.1, pixels, resolution)?,
        losses,
    };
    Ok((decoded, meta))
}

/// The pixels turned as the EXIF orientation `orientation`, from 2 to 8, asks.
fn oriented(
    pixels: &[Pixel],
    (width, height): (u32, u32),
    orientation: u8,
) -> io::Result<Vec<Pixel>> {
    let (w, h) = (width as usize, height as usize);
    let (turned_w, turned_h) = if orientation >= 5 { (h, w) } else { (w, h) };
    let mut turned = try_vec_with_capacity(pixels.len())?;
    for y in 0..turned_h {
        for x in 0..turned_w {
            let (from_x, from_y) = match orientation {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                8 => (w - 1 - y, x),
                _ => (x, y),
            };
            turned.push(pixels[from_y * w + from_x]);
        }
    }
    Ok(turned)
}

/// The composite of `document` as a surface, over `background` if the file
/// keeps no transparency.
pub(crate) fn composite(document: &Document, background: Option<[u8; 3]>) -> io::Result<Surface> {
    let (width, height) = document.dimensions();
    let pixels = document.composite()?;
    let backdrop = background.map(|[red, green, blue]| Pixel([red, green, blue, 255]));
    let mut bytes = try_vec_with_capacity(pixels.len() * 4)?;
    for mut pixel in pixels {
        if let Some(backdrop) = backdrop
            && pixel.0[3] < 255
        {
            pixel = pixel.over(backdrop, 255);
        }
        bytes.extend_from_slice(&pixel.to_bgra());
    }
    let side = |value: u32| i32::try_from(value).map_err(|_| invalid_option());
    Ok(Surface {
        px: bytes,
        w: side(width)?,
        h: side(height)?,
        stride: side(width * 4)?,
        fmt: FMT_ARGB,
        ..Surface::default()
    })
}

/// Writes the composite of `document` with `encoder` and `options`, over
/// `background` if given, with the document's resolution.
pub(crate) fn encode(
    document: &Document,
    background: Option<[u8; 3]>,
    options: ImgOpt,
    encoder: Encoder,
    output: &mut dyn Write,
    job: &Job,
) -> io::Result<()> {
    encode_embedding(document, background, options, encoder, output, job, None)
}

/// As [`encode`], also embedding the metadata kinds supported by the format.
pub(crate) fn encode_with_metadata(
    document: &Document,
    background: Option<[u8; 3]>,
    options: ImgOpt,
    encoder: Encoder,
    output: &mut dyn Write,
    job: &Job,
    kinds: MetadataKinds,
) -> io::Result<()> {
    encode_embedding(
        document,
        background,
        options,
        encoder,
        output,
        job,
        Some(kinds),
    )
}

fn encode_embedding(
    document: &Document,
    background: Option<[u8; 3]>,
    options: ImgOpt,
    encoder: Encoder,
    output: &mut dyn Write,
    job: &Job,
    embed: Option<MetadataKinds>,
) -> io::Result<()> {
    job.cancel.check()?;
    let surface = composite(document, background)?;
    let (x, y) = document.resolution_dpi();
    let fixed = |dpi: f64| {
        let dpi = if dpi.is_finite() && dpi > 0.0 {
            dpi
        } else {
            DEFAULT_DPI
        };
        (dpi * 65536.0).round().min(f64::from(u32::MAX)) as u32
    };
    let mut meta = ImgMeta {
        dpix: fixed(x),
        dpiy: fixed(y),
        resunit: IMR_INCH,
        ..ImgMeta::default()
    };
    let mut flags = options.flags;
    if let Some(kinds) = embed {
        let metadata = document.metadata();
        if kinds.color_profile {
            meta.icc.clone_from(&metadata.color_profile);
        }
        if kinds.exif {
            meta.exif = meta::saved_exif(document, MAX_METADATA_BLOCK)?;
        }
        if kinds.xmp {
            meta.xmp = meta::saved_xmp(&metadata.xmp);
        }
        for (block, flag) in [
            (&meta.icc, IOF_EMBED_ICC),
            (&meta.exif, IOF_EMBED_EXIF),
            (&meta.xmp, IOF_EMBED_XMP),
        ] {
            if !block.is_empty() {
                flags |= flag;
            }
        }
    }
    let options = ImgOpt {
        flags,
        meta: Some(&meta),
        cancel: Some(job.cancel.flag()),
        ..options
    };
    let mut bytes = Vec::new();
    let code = encoder(&surface, &options, &mut bytes);
    if code != 0 {
        // Every Document has width >= 1 and height >= 1, so ERR_DIMS on encode
        // unambiguously means the dimensions exceed the format's limit.
        return Err(failure(code, job, true));
    }
    job.cancel.check()?;
    output.write_all(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orientations_turn_and_mirror_as_exif_says() -> io::Result<()> {
        // 0 1 2
        // 3 4 5
        let pixels: Vec<_> = (0..6).map(|value| Pixel([value, 0, 0, 255])).collect();
        let turned = |orientation| -> io::Result<Vec<u8>> {
            Ok(oriented(&pixels, (3, 2), orientation)?
                .iter()
                .map(|pixel| pixel.0[0])
                .collect())
        };
        assert_eq!(turned(2)?, [2, 1, 0, 5, 4, 3]);
        assert_eq!(turned(3)?, [5, 4, 3, 2, 1, 0]);
        assert_eq!(turned(4)?, [3, 4, 5, 0, 1, 2]);
        assert_eq!(turned(5)?, [0, 3, 1, 4, 2, 5]);
        assert_eq!(turned(6)?, [3, 0, 4, 1, 5, 2]);
        assert_eq!(turned(7)?, [5, 2, 4, 1, 3, 0]);
        assert_eq!(turned(8)?, [2, 5, 1, 4, 0, 3]);
        Ok(())
    }

    fn stub_rgb_surface(surface: &mut Surface) {
        surface.w = 1;
        surface.h = 1;
        surface.stride = 4;
        surface.fmt = FMT_ARGB;
        surface.px = vec![10, 20, 30, 255];
    }

    #[test]
    fn decode_with_metadata_filters_non_rgb_icc_and_enforces_independent_budgets() -> io::Result<()>
    {
        fn cmyk_decoder(
            _: &[u8],
            surface: &mut Surface,
            options: &ImgDec,
            meta: &mut ImgMeta,
        ) -> i32 {
            meta.w = 1;
            meta.h = 1;
            meta.model = img_core::IMM_CMYK;
            if options.flags & IMGD_PROBE == 0 {
                stub_rgb_surface(surface);
                meta.icc = vec![0xAA; 16];
                meta.xmp = b"<xmp/>".to_vec();
            }
            0
        }

        let cancel = openpaintr_core::CancelToken::default();
        let all_meta = MetadataKinds {
            color_profile: true,
            exif: true,
            xmp: true,
            ..MetadataKinds::default()
        };
        let mut cursor = io::Cursor::new(b"stub".as_slice());
        let decoded = decode_with_metadata(
            &mut cursor,
            &Job::new(&cancel),
            cmyk_decoder,
            Loss::Animation,
            all_meta,
        )?;
        assert!(decoded.losses.contains(&Loss::ProfileDiscarded));
        assert!(decoded.document.metadata().color_profile.is_empty());
        assert_eq!(decoded.document.metadata().xmp, b"<xmp/>");

        fn oversized_exif_decoder(
            _: &[u8],
            surface: &mut Surface,
            options: &ImgDec,
            meta: &mut ImgMeta,
        ) -> i32 {
            meta.w = 1;
            meta.h = 1;
            meta.model = IMM_RGB;
            if options.flags & IMGD_PROBE == 0 {
                stub_rgb_surface(surface);
                meta.icc = vec![0xBB; 32];
                meta.exif = vec![0xCC; 33 * 1024 * 1024];
                meta.xmp = b"<xmp>ok</xmp>".to_vec();
            }
            0
        }

        let mut cursor = io::Cursor::new(b"stub".as_slice());
        let decoded = decode_with_metadata(
            &mut cursor,
            &Job::new(&cancel),
            oversized_exif_decoder,
            Loss::Animation,
            all_meta,
        )?;
        assert!(decoded.losses.contains(&Loss::MetadataDiscarded));
        assert_eq!(decoded.document.metadata().color_profile, vec![0xBB; 32]);
        assert!(decoded.document.metadata().exif.is_empty());
        assert_eq!(decoded.document.metadata().xmp, b"<xmp>ok</xmp>");
        Ok(())
    }

    #[test]
    fn err_dims_maps_to_image_too_large_only_when_dimensions_exceed_limits() {
        let cancel = openpaintr_core::CancelToken::default();
        let job = Job::new(&cancel);
        let corrupt = failure(ERR_DIMS, &job, false);
        assert_eq!(corrupt.kind(), io::ErrorKind::InvalidData);
        let too_large = failure(ERR_DIMS, &job, true);
        let diag = too_large
            .get_ref()
            .and_then(|err| err.downcast_ref::<openpaintr_core::Diagnostic>())
            .expect("diagnostic");
        assert_eq!(diag.key(), "error.image-too-large");
    }
}
