//! The operation context, as the SDK presents it to plugin code.

use crate::wit;

/// What an operation knows about the document and the request.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OperationContext {
    /// Document size in pixels.
    pub doc_width: u32,
    pub doc_height: u32,
    /// The primary and secondary colors, as straight RGBA8.
    pub primary: [u8; 4],
    pub secondary: [u8; 4],
    /// The selection's bounding box as `(min_x, min_y, max_x, max_y)`, if any.
    pub sel_bounds: Option<(u32, u32, u32, u32)>,
    /// The document's seed, for operations that take none of their own.
    pub seed: u64,
    pub dpi_x: f64,
    pub dpi_y: f64,
}

impl OperationContext {
    #[doc(hidden)]
    pub fn from_wit(ctx: wit::OperationContext) -> Self {
        Self {
            doc_width: ctx.doc_width,
            doc_height: ctx.doc_height,
            primary: rgba(&ctx.primary_rgba),
            secondary: rgba(&ctx.secondary_rgba),
            sel_bounds: ctx.sel_bounds,
            seed: ctx.seed,
            dpi_x: ctx.dpi_x,
            dpi_y: ctx.dpi_y,
        }
    }
}

/// The first four bytes of `bytes`; the host always sends four.
fn rgba(bytes: &[u8]) -> [u8; 4] {
    let mut out = [0u8; 4];
    for (slot, byte) in out.iter_mut().zip(bytes) {
        *slot = *byte;
    }
    out
}
