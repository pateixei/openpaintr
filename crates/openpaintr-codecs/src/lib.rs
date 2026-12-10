//! Every file format behind one interface. A format declares what it is, what
//! survives a save, and its options; its codec reads and writes streams, never
//! files, within limits and until cancelled. The registry chooses the codec, so
//! that adding a format changes nothing in the programs that use it. See
//! `docs/codec-design.md`.

#![forbid(unsafe_code)]

mod bmp;
mod codec;
mod dds;
mod format;
mod gif;
mod jflib;
mod jpeg;
mod jxl;
mod jxr;
mod kept;
mod loss;
mod messages;
mod meta;
mod options;
mod pdn;
mod png;
mod registry;
mod tga;
mod tiff;
mod webp;

pub use bmp::BmpCodec;
pub use codec::{Codec, Decoded, Job, Probe, Source};
pub use dds::DdsCodec;
pub use format::{Alpha, Blocks, Capabilities, Format, MetadataKinds};
pub use gif::GifCodec;
pub use jpeg::JpegCodec;
pub use jxl::JxlCodec;
pub use jxr::JxrCodec;
pub use kept::keeps;
pub use loss::{Loss, losses_of};
pub use messages::{invalid_option, unsupported_format};
pub use openpaintr_core::{CancelToken, ReadLimits};
pub use options::{Choice, OptionKind, OptionSpec, Options, Value};
pub use pdn::PdnCodec;
pub use png::PngCodec;
pub use registry::Registry;
pub use tga::TgaCodec;
pub use tiff::TiffCodec;
pub use webp::WebpCodec;

/// Shows over the option `background` what a save without transparency would.
fn flatten_preview(options: &Options, pixels: &mut [openpaintr_core::Pixel]) {
    if let Ok(background) = options.color("background") {
        flatten_onto(pixels, background);
    }
}

/// Shows `pixels` over an opaque `background`, as a file without an alpha
/// channel stores them.
fn flatten_onto(pixels: &mut [openpaintr_core::Pixel], [red, green, blue]: [u8; 3]) {
    let background = openpaintr_core::Pixel([red, green, blue, 255]);
    for pixel in pixels {
        if pixel.0[3] < 255 {
            *pixel = pixel.over(background, 255);
        }
    }
}
