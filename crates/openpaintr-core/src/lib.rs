#![forbid(unsafe_code)]

use std::io;

mod cicp;
mod color_profile;
mod diagnostic;
mod document;
pub mod exif;
mod job;
mod layer;
mod limits;
pub mod math;
mod metadata;
mod parallel;
mod pdn_exif;
mod pdn_io;
mod pdn_metadata;
mod pixel;
mod pixels;
mod png_io;
mod thumbnail;

pub use cicp::{Cicp, describe as describe_cicp, profile_of as cicp_profile};
pub use color_profile::{
    BuiltinProfile, ProfileTransform, check_profile, convert_pixels, same_profile,
};
use diagnostic::msg;
pub use diagnostic::{Diagnostic, Message};
pub use document::{CompositeCache, Document, LayerData};
pub(crate) use document::{CutEdge, Layer};
pub use job::{CancelToken, MAX_FILE_BYTES, ReadLimits};
pub use layer::{BlendMode, LayerMeta, LayerProps};
pub(crate) use limits::check_layer_pixel_limit;
pub use limits::{MAX_IMAGE_SIDE, MAX_PIXELS, check_image_dimensions, image_too_large};
pub use metadata::{
    Block, BlockFormat, BlockPlace, DEFAULT_DPI, MAX_BLOCKS, MAX_METADATA_BLOCK,
    MAX_METADATA_BYTES, Metadata, Resolution, ResolutionUnit,
};
pub use parallel::{for_each_item_with, for_each_row, for_each_row_with};
pub use pixel::Pixel;
pub use pixels::Pixels;
pub use png_io::{DecodedPng, PngCompression, PngDepth, decode_png_rgba, decode_png_rgba_stream};
pub use thumbnail::ThumbnailGrid;

#[inline]
pub fn mul_u8(a: u8, b: u8) -> u8 {
    ((u32::from(a) * u32::from(b) + 127) / 255) as u8
}

pub fn is_valid_layer_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.contains('\0')
}

pub fn out_of_memory() -> io::Error {
    Diagnostic::io(io::ErrorKind::OutOfMemory, msg::OUT_OF_MEMORY)
}

pub fn try_vec_with_capacity<T>(len: usize) -> io::Result<Vec<T>> {
    let mut vec = Vec::new();
    vec.try_reserve_exact(len).map_err(|_| out_of_memory())?;
    Ok(vec)
}

pub fn try_vec_filled<T: Clone>(len: usize, value: T) -> io::Result<Vec<T>> {
    let mut vec = try_vec_with_capacity(len)?;
    vec.resize(len, value);
    Ok(vec)
}

fn invalid_input(message: Message) -> io::Error {
    Diagnostic::io(io::ErrorKind::InvalidInput, message)
}
