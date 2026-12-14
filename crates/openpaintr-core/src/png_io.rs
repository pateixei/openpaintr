use std::io::{self, BufRead, Seek, Write};

use gfx::{FMT_ARGB, Surface};
use img_core::{ImgOpt, quantize};
use png::{BitDepth, ColorType, Compression, Decoder, Encoder, Limits, Transformations, Unit};

use crate::{
    CancelToken, Document, Pixel, ReadLimits, Resolution, check_image_dimensions, diagnostic::msg,
    out_of_memory, try_vec_filled, try_vec_with_capacity,
};

/// Memory the decoder may use for its own buffers and ancillary chunks.
const DECODER_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PngDepth {
    #[default]
    Rgba32,
    Rgb24White,
    Rgb24Black,
}

impl PngDepth {
    pub const ALL: [Self; 3] = [Self::Rgba32, Self::Rgb24White, Self::Rgb24Black];

    pub fn background(self) -> Option<Pixel> {
        match self {
            Self::Rgba32 => None,
            Self::Rgb24White => Some(Pixel([255, 255, 255, 255])),
            Self::Rgb24Black => Some(Pixel([0, 0, 0, 255])),
        }
    }

    pub fn flatten_pixel(self, pixel: Pixel) -> Pixel {
        match self.background() {
            Some(background) if pixel.0[3] < 255 => pixel.over(background, 255),
            _ => pixel,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PngCompression {
    None,
    Fast,
    #[default]
    Balanced,
    High,
}

impl PngCompression {
    pub const ALL: [Self; 4] = [Self::None, Self::Fast, Self::Balanced, Self::High];

    fn into_png(self) -> Compression {
        match self {
            Self::None => Compression::NoCompression,
            Self::Fast => Compression::Fast,
            Self::Balanced => Compression::Balanced,
            Self::High => Compression::High,
        }
    }
}

pub struct DecodedPng {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<Pixel>,
    pub dpi: Option<(f64, f64)>,
    /// Whether the file is an animation, of which these are the first image.
    pub animated: bool,
    /// The ICC profile, empty if the file has none that can be read.
    pub color_profile: Vec<u8>,
}

struct CappedBufRead<R> {
    inner: R,
    read: u64,
    limit: u64,
}

impl<R: BufRead> io::Read for CappedBufRead<R> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        if dst.is_empty() {
            return Ok(0);
        }
        let buf = self.fill_buf()?;
        let count = buf.len().min(dst.len());
        dst[..count].copy_from_slice(&buf[..count]);
        self.consume(count);
        Ok(count)
    }
}

impl<R: BufRead> BufRead for CappedBufRead<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.read >= self.limit {
            if self.inner.fill_buf()?.is_empty() {
                return Ok(&[]);
            }
            return Err(crate::Diagnostic::io(
                io::ErrorKind::InvalidData,
                msg::FILE_TOO_LARGE,
            ));
        }
        let buf = self.inner.fill_buf()?;
        let avail = (self.limit - self.read).min(buf.len() as u64) as usize;
        Ok(&buf[..avail])
    }

    fn consume(&mut self, amt: usize) {
        let allowed = (amt as u64).min(self.limit.saturating_sub(self.read)) as usize;
        self.inner.consume(allowed);
        self.read += allowed as u64;
    }
}

// `png 0.18`'s `Decoder` requires `BufRead + Seek` on its type bound even though it reads sequentially via `BufRead`.
impl<R: BufRead> Seek for CappedBufRead<R> {
    fn seek(&mut self, _: io::SeekFrom) -> io::Result<u64> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

pub fn decode_png_rgba(input: impl BufRead + Seek) -> io::Result<DecodedPng> {
    decode_png_within(input, &ReadLimits::default(), &CancelToken::new())
}

pub fn decode_png_rgba_stream(input: impl BufRead, max_bytes: u64) -> io::Result<DecodedPng> {
    let cap = max_bytes.min(crate::MAX_FILE_BYTES);
    let limits = ReadLimits {
        max_bytes: cap,
        ..ReadLimits::default()
    };
    decode_png_reader(
        CappedBufRead {
            inner: input,
            read: 0,
            limit: cap,
        },
        &limits,
        &CancelToken::new(),
    )
}

fn decode_png_within(
    mut input: impl BufRead + Seek,
    limits: &ReadLimits,
    cancel: &CancelToken,
) -> io::Result<DecodedPng> {
    cancel.check()?;
    limits.check_length(&mut input)?;
    decode_png_reader(input, limits, cancel)
}

fn map_decode_error(error: png::DecodingError) -> io::Error {
    match error {
        png::DecodingError::IoError(err) => {
            if err
                .get_ref()
                .is_some_and(|inner| inner.is::<crate::Diagnostic>())
            {
                err
            } else if err.kind() == io::ErrorKind::UnexpectedEof {
                crate::Diagnostic::io(io::ErrorKind::InvalidData, msg::PNG_INVALID)
            } else {
                err
            }
        }
        png::DecodingError::LimitsExceeded => {
            crate::Diagnostic::io(io::ErrorKind::InvalidData, msg::IMAGE_TOO_LARGE)
        }
        png::DecodingError::Format(_) | png::DecodingError::Parameter(_) => {
            crate::Diagnostic::io(io::ErrorKind::InvalidData, msg::PNG_INVALID)
        }
    }
}

fn decode_png_reader(
    input: impl BufRead + Seek,
    limits: &ReadLimits,
    cancel: &CancelToken,
) -> io::Result<DecodedPng> {
    cancel.check()?;
    let mut decoder = Decoder::new_with_limits(
        input,
        Limits {
            bytes: DECODER_BYTES,
        },
    );
    decoder.set_transformations(Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(map_decode_error)?;
    // The header alone decides how much is allocated below.
    check_image_dimensions(reader.info().width, reader.info().height, 1)?;
    limits.check_image(reader.info().width, reader.info().height, 1)?;
    // Of an animation, the first image is read.
    let animated = reader.info().animation_control.is_some();

    let size = reader
        .output_buffer_size()
        .ok_or_else(|| crate::Diagnostic::io(io::ErrorKind::InvalidData, msg::INVALID_PNG_SIZE))?;
    let mut bytes = try_vec_filled(size, 0u8)?;
    let frame = reader.next_frame(&mut bytes).map_err(map_decode_error)?;
    reader.finish().map_err(map_decode_error)?;
    cancel.check()?;

    let pixel_count = usize::try_from(u64::from(frame.width) * u64::from(frame.height))
        .map_err(|_| crate::Diagnostic::io(io::ErrorKind::InvalidData, msg::INVALID_PNG_SIZE))?;
    bytes.truncate(frame.buffer_size());
    let channels = frame.color_type.samples();
    let pixels = if channels == 4 {
        // RGBA samples already are pixels.
        Pixel::from_rgba_vec(bytes)?
    } else {
        let mut pixels = try_vec_with_capacity(pixel_count)?;
        for sample in bytes.chunks_exact(channels) {
            pixels.push(Pixel(match sample {
                [gray] => [*gray, *gray, *gray, 255],
                [gray, alpha] => [*gray, *gray, *gray, *alpha],
                [red, green, blue] => [*red, *green, *blue, 255],
                _ => unreachable!("invalid PNG color type"),
            }));
        }
        pixels
    };
    let dpi = reader
        .info()
        .pixel_dims
        .filter(|density| density.unit == Unit::Meter)
        .map(|density| {
            (
                f64::from(density.xppu) * 0.0254,
                f64::from(density.yppu) * 0.0254,
            )
        });
    let color_profile = reader
        .info()
        .icc_profile
        .as_deref()
        .map_or_else(Vec::new, <[u8]>::to_vec);
    Ok(DecodedPng {
        color_profile,
        animated,
        width: frame.width,
        height: frame.height,
        pixels,
        dpi,
    })
}

impl Document {
    pub fn read_png(input: impl BufRead + Seek) -> io::Result<Self> {
        Self::read_png_within(input, &ReadLimits::default(), &CancelToken::new())
            .map(|(document, _)| document)
    }

    /// [`Self::read_png`] under stricter limits, stopping when cancelled. The
    /// second value tells whether the file is an animation.
    pub fn read_png_within(
        input: impl BufRead + Seek,
        limits: &ReadLimits,
        cancel: &CancelToken,
    ) -> io::Result<(Self, bool)> {
        let decoded = decode_png_within(input, limits, cancel)?;
        let mut document = Self::from_layer_pixels(decoded.width, decoded.height, decoded.pixels)?;
        if let Some((dpi_x, dpi_y)) = decoded.dpi {
            document.set_resolution(Resolution::per_inch(dpi_x, dpi_y));
        }
        if !decoded.color_profile.is_empty() {
            document.set_color_profile(decoded.color_profile);
        }
        Ok((document, decoded.animated))
    }

    /// Writes the composite with a palette of at most 256 colors, where a
    /// color is either opaque or transparent, stopping when cancelled.
    pub fn write_png_palette(
        &self,
        output: impl Write,
        compression: PngCompression,
        cancel: &CancelToken,
    ) -> io::Result<()> {
        cancel.check()?;
        let mut bytes = try_vec_with_capacity(self.width as usize * self.height as usize * 4)?;
        for pixel in self.composite()? {
            bytes.extend_from_slice(&pixel.to_bgra());
        }
        let side = |value: u32| i32::try_from(value).map_err(|_| crate::image_too_large());
        let surface = Surface {
            px: bytes,
            w: side(self.width)?,
            h: side(self.height)?,
            stride: side(self.width * 4)?,
            fmt: FMT_ARGB,
            ..Surface::default()
        };
        // Full error diffusion, and half transparency as the threshold.
        let options = ImgOpt {
            dither: 9,
            athresh: 129,
            ..ImgOpt::default()
        };
        let mut palette = [0_u32; 256];
        let (colors, transparent, indices) =
            quantize::quantize_alloc(&surface, 256, quantize::opt_qcfg(&options), &mut palette)
                .ok_or_else(out_of_memory)?;
        cancel.check()?;
        let entries = &palette[..(colors as usize).min(palette.len())];
        let mut encoder = Encoder::new(output, self.width, self.height);
        encoder.set_color(ColorType::Indexed);
        encoder.set_depth(BitDepth::Eight);
        encoder.set_compression(compression.into_png());
        let rgb: Vec<u8> = entries
            .iter()
            .flat_map(|color| {
                let [_, red, green, blue] = color.to_be_bytes();
                [red, green, blue]
            })
            .collect();
        encoder.set_palette(rgb);
        if let Ok(transparent) = usize::try_from(transparent)
            && transparent < entries.len()
        {
            // Entries up to the transparent one; the others are opaque.
            let mut alphas = vec![255; transparent + 1];
            alphas[transparent] = 0;
            encoder.set_trns(alphas);
        }
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&indices)?;
        writer.finish()?;
        Ok(())
    }

    pub fn write_png(&self, output: impl Write) -> io::Result<()> {
        self.write_png_with_options(output, PngDepth::Rgba32, PngCompression::Balanced)
    }

    pub fn write_png_with_options(
        &self,
        output: impl Write,
        depth: PngDepth,
        compression: PngCompression,
    ) -> io::Result<()> {
        self.write_png_cancellable(output, depth, compression, &CancelToken::new(), &|_| {})
    }

    /// [`Self::write_png_with_options`], stopping when cancelled, which leaves
    /// `output` incomplete. `progress` receives the fraction of rows written.
    pub fn write_png_cancellable(
        &self,
        output: impl Write,
        depth: PngDepth,
        compression: PngCompression,
        cancel: &CancelToken,
        progress: &dyn Fn(f32),
    ) -> io::Result<()> {
        cancel.check()?;
        let pixels = self.composite()?;
        let mut encoder = Encoder::new(output, self.width, self.height);
        let color_type = match depth {
            PngDepth::Rgba32 => ColorType::Rgba,
            PngDepth::Rgb24White | PngDepth::Rgb24Black => ColorType::Rgb,
        };
        encoder.set_color(color_type);
        encoder.set_depth(BitDepth::Eight);
        encoder.set_compression(compression.into_png());
        let mut writer = encoder.write_header()?;
        let mut stream = writer.stream_writer()?;
        let stride = self.width as usize * if depth == PngDepth::Rgba32 { 4 } else { 3 };
        let mut row = try_vec_with_capacity(stride)?;
        let bg = depth.background();
        for (index, pixels) in pixels.chunks_exact(self.width as usize).enumerate() {
            cancel.check()?;
            progress((index + 1) as f32 / self.height as f32);
            if bg.is_none() {
                stream.write_all(bytemuck::cast_slice(pixels))?;
                continue;
            }
            row.clear();
            for &pixel in pixels {
                let Pixel([r, g, b, _]) = depth.flatten_pixel(pixel);
                row.extend_from_slice(&[r, g, b]);
            }
            stream.write_all(&row)?;
        }
        stream.finish()?;
        writer.finish()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn reads_physical_density_for_document_rulers() -> io::Result<()> {
        let mut bytes = Vec::new();
        let mut encoder = Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(ColorType::Rgba);
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: 10000,
            yppu: 5000,
            unit: Unit::Meter,
        }));
        encoder.write_header()?.write_image_data(&[0; 4])?;
        assert_eq!(
            Document::read_png(Cursor::new(bytes))?.resolution_dpi(),
            (254.0, 127.0)
        );
        Ok(())
    }

    #[test]
    fn round_trips_composited_rgba() -> io::Result<()> {
        let mut original = Document::new(2, 2)?;
        original.set_pixel(0, 0, 0, Pixel([30, 40, 50, 128]))?;
        let overlay = original.add_layer("Teste")?;
        original.set_pixel(overlay, 0, 0, Pixel([10, 20, 30, 200]))?;
        original.set_pixel(overlay, 1, 1, Pixel([200, 100, 50, 255]))?;

        let mut bytes = Vec::new();
        original.write_png(&mut bytes)?;
        let decoded = Document::read_png(Cursor::new(bytes))?;
        assert_eq!((decoded.width, decoded.height), (2, 2));
        assert_eq!(decoded.layers.len(), 1);
        assert_eq!(decoded.composite()?, original.composite()?);
        Ok(())
    }

    #[test]
    fn expands_palette_and_preserves_alpha() -> io::Result<()> {
        let mut bytes = Vec::new();
        let mut encoder = Encoder::new(&mut bytes, 2, 1);
        encoder.set_color(ColorType::Indexed);
        encoder.set_depth(BitDepth::One);
        encoder.set_palette(vec![10, 20, 30, 100, 110, 120]);
        encoder.set_trns(vec![40]);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&[0b0100_0000])?;
        writer.finish()?;

        let decoded = Document::read_png(Cursor::new(bytes))?;
        assert_eq!(
            decoded.composite()?,
            [Pixel([10, 20, 30, 40]), Pixel([100, 110, 120, 255])]
        );
        Ok(())
    }

    #[test]
    fn decode_png_rgba_stream_decodes_unseekable_input_and_enforces_cap() -> io::Result<()> {
        struct ReadOnly<R>(R);
        impl<R: io::Read> io::Read for ReadOnly<R> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.0.read(buf)
            }
        }

        let mut doc = Document::new(2, 1)?;
        doc.set_pixel(0, 0, 0, Pixel([12, 34, 56, 200]))?;
        doc.set_pixel(0, 1, 0, Pixel([210, 120, 30, 255]))?;
        let mut encoded = Vec::new();
        doc.write_png(&mut encoded)?;

        let exact = decode_png_rgba_stream(
            io::BufReader::with_capacity(17, ReadOnly(encoded.as_slice())),
            encoded.len() as u64,
        )?;
        assert_eq!((exact.width, exact.height), (2, 1));
        assert_eq!(
            exact.pixels,
            [Pixel([12, 34, 56, 200]), Pixel([210, 120, 30, 255])]
        );

        let err = match decode_png_rgba_stream(
            io::BufReader::with_capacity(17, ReadOnly(encoded.as_slice())),
            (encoded.len() - 1) as u64,
        ) {
            Ok(_) => panic!("oversized stream accepted"),
            Err(err) => err,
        };
        let diag = err
            .get_ref()
            .and_then(|e| e.downcast_ref::<crate::Diagnostic>())
            .expect("diagnostic");
        assert_eq!(diag.key(), "error.file-too-large");
        Ok(())
    }

    #[test]
    fn corrupt_and_truncated_png_return_png_invalid_diagnostic() -> io::Result<()> {
        for bytes in [b"not-a-png".as_slice(), b"\x89PNG\r\n\x1a\n\x00".as_slice()] {
            let err = match Document::read_png(Cursor::new(bytes)) {
                Ok(_) => panic!("corrupt PNG accepted"),
                Err(err) => err,
            };
            let diag = err
                .get_ref()
                .and_then(|e| e.downcast_ref::<crate::Diagnostic>())
                .expect("diagnostic");
            assert_eq!(diag.key(), "error.png-invalid");
        }
        Ok(())
    }
}
