//! What a file holds about a picture besides its pixels and layers, in a form
//! of its own, independent of any format. It comes from outside the program:
//! readers keep it as they found it, and changes are checked against limits.

use std::io;

use crate::{Diagnostic, diagnostic::msg};

/// The most bytes of one block: the profile, the EXIF block, the XMP packet, or
/// any other.
pub const MAX_METADATA_BLOCK: usize = 32 * 1024 * 1024;
/// The most bytes of all the metadata of a document.
pub const MAX_METADATA_BYTES: usize = 64 * 1024 * 1024;
/// The most blocks of a document, besides those with fields of their own.
pub const MAX_BLOCKS: usize = 4096;

/// The resolution given to documents whose file states none.
pub const DEFAULT_DPI: f64 = 96.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolutionUnit {
    Inch,
    Centimeter,
    /// Any other unit of a file, by its EXIF number: 1 states only the shape
    /// of the pixels.
    Other(u32),
}

impl ResolutionUnit {
    /// From the number EXIF and PDN give the unit.
    pub(crate) fn from_exif(unit: u32) -> Self {
        match unit {
            2 => Self::Inch,
            3 => Self::Centimeter,
            other => Self::Other(other),
        }
    }

    pub(crate) fn exif(self) -> u32 {
        match self {
            Self::Inch => 2,
            Self::Centimeter => 3,
            Self::Other(other) => other,
        }
    }
}

/// The print resolution, as the file states it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resolution {
    pub unit: ResolutionUnit,
    /// Pixels per unit, across and down.
    pub x: f64,
    pub y: f64,
}

impl Resolution {
    pub fn per_inch(x: f64, y: f64) -> Self {
        Self {
            unit: ResolutionUnit::Inch,
            x,
            y,
        }
    }

    /// Dots per inch, with 96 where the file states no usable value.
    pub fn dpi(&self) -> (f64, f64) {
        let factor = match self.unit {
            ResolutionUnit::Centimeter => 2.54,
            ResolutionUnit::Inch => 1.0,
            ResolutionUnit::Other(_) => return (DEFAULT_DPI, DEFAULT_DPI),
        };
        let resolution = |value: f64| {
            let value = value * factor;
            if value.is_finite() && value > 0.0 {
                value
            } else {
                DEFAULT_DPI
            }
        };
        (resolution(self.x), resolution(self.y))
    }
}

impl Default for Resolution {
    fn default() -> Self {
        Self::per_inch(DEFAULT_DPI, DEFAULT_DPI)
    }
}

/// The format that a [`Block`] belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockFormat {
    Jpeg,
    Png,
}

/// Where a block stands in its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockPlace {
    /// Before the picture's data.
    Before,
    /// Between the picture's data and the end of the image.
    After,
    /// Past the end of the image.
    Trailer,
}

/// Information that only files of its format hold, kept as it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub format: BlockFormat,
    /// The marker of a JPEG segment, or the four letters of a PNG chunk. Zero
    /// for data past the end.
    pub kind: u32,
    pub place: BlockPlace,
    pub data: Vec<u8>,
}

/// The metadata of a document. Empty blocks are absent ones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metadata {
    pub resolution: Resolution,
    /// An ICC profile; without one the pixels are sRGB.
    pub color_profile: Vec<u8>,
    /// An EXIF block, starting at its TIFF header.
    pub exif: Vec<u8>,
    /// An XMP packet.
    pub xmp: Vec<u8>,
    /// IPTC records, outside Photoshop resources.
    pub iptc: Vec<u8>,
    /// Photoshop image resources, which can hold IPTC records too.
    pub photoshop: Vec<u8>,
    pub blocks: Vec<Block>,
}

impl Metadata {
    /// The bytes its blocks occupy.
    pub fn bytes(&self) -> usize {
        self.blocks().fold(0, usize::saturating_add)
    }

    fn blocks(&self) -> impl Iterator<Item = usize> {
        [
            &self.color_profile,
            &self.exif,
            &self.xmp,
            &self.iptc,
            &self.photoshop,
        ]
        .map(Vec::len)
        .into_iter()
        .chain(self.blocks.iter().map(|block| block.data.len()))
    }

    /// The description the color profile gives of itself.
    pub fn profile_name(&self) -> Option<String> {
        let mut text = [0; 256];
        // The library ends the text with a zero byte, and may report more.
        img_core::icc_xform::icc_describe(&self.color_profile, &mut text);
        let length = text
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(text.len());
        (length > 0).then(|| String::from_utf8_lossy(&text[..length]).into_owned())
    }

    /// The kinds of information held, besides resolution and color profile.
    pub fn kinds(&self) -> Vec<&'static str> {
        [
            ("EXIF", !self.exif.is_empty()),
            ("XMP", !self.xmp.is_empty()),
            ("IPTC", !self.iptc.is_empty()),
            ("Photoshop resources", !self.photoshop.is_empty()),
            ("other blocks", !self.blocks.is_empty()),
        ]
        .into_iter()
        .filter_map(|(name, held)| held.then_some(name))
        .collect()
    }

    /// Checks that the metadata stays within the configured block and byte limits.
    pub fn check(&self) -> io::Result<()> {
        if self.blocks.len() > MAX_BLOCKS
            || self.blocks().any(|bytes| bytes > MAX_METADATA_BLOCK)
            || self.bytes() > MAX_METADATA_BYTES
        {
            return Err(Diagnostic::io(
                io::ErrorKind::InvalidData,
                msg::METADATA_TOO_LARGE,
            ));
        }
        Ok(())
    }
}
