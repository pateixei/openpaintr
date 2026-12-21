//! Tile buffers: the expanded input a plugin reads, and the output it writes.
//!
//! Coordinates are relative to the output area's top-left corner. Input is
//! `(width + 2 * halo) × (height + 2 * halo)` pixels, so an effect with a halo
//! of `h` may read from `-h` to `width + h - 1` in each direction.

use alloc::{format, string::String, vec, vec::Vec};

use crate::wit;

/// The output area and halo of a tile or strip passed to [`EffectPlugin::source_regions`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub halo: u32,
}

impl TileRegion {
    #[doc(hidden)]
    pub fn from_wit(region: wit::TileRegion) -> Self {
        Self {
            x: region.out_x,
            y: region.out_y,
            width: region.out_w,
            height: region.out_h,
            halo: region.halo,
        }
    }
}

/// The input of one tile: the output area plus its halo, straight RGBA8, and
/// any declared source blocks.
#[derive(Clone, Copy, Debug)]
pub struct TileView<'a> {
    origin_x: u32,
    origin_y: u32,
    width: u32,
    height: u32,
    halo: u32,
    pixels: &'a [u8],
    sources: &'a [wit::SourceBlock],
}

impl PartialEq for TileView<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.origin_x == other.origin_x
            && self.origin_y == other.origin_y
            && self.width == other.width
            && self.height == other.height
            && self.halo == other.halo
            && self.pixels == other.pixels
            && self.sources.len() == other.sources.len()
            && self.sources.iter().zip(other.sources).all(|(a, b)| {
                a.rect.x == b.rect.x
                    && a.rect.y == b.rect.y
                    && a.rect.w == b.rect.w
                    && a.rect.h == b.rect.h
                    && a.pixels == b.pixels
            })
    }
}

impl Eq for TileView<'_> {}

impl<'a> TileView<'a> {
    #[doc(hidden)]
    pub fn from_wit(region: wit::TileRegion, pixels: &'a [u8]) -> Result<Self, String> {
        Self::from_wit_with_sources(region, pixels, &[])
    }

    #[doc(hidden)]
    pub fn from_wit_with_sources(
        region: wit::TileRegion,
        pixels: &'a [u8],
        sources: &'a [wit::SourceBlock],
    ) -> Result<Self, String> {
        let side_w = u64::from(region.out_w) + 2 * u64::from(region.halo);
        let side_h = u64::from(region.out_h) + 2 * u64::from(region.halo);
        let expected = side_w * side_h * 4;
        if pixels.len() as u64 != expected {
            return Err(format!(
                "expected {expected} input bytes for the tile, got {}",
                pixels.len()
            ));
        }
        for block in sources {
            let block_expected = u64::from(block.rect.w) * u64::from(block.rect.h) * 4;
            if block.pixels.len() as u64 != block_expected {
                return Err(format!(
                    "expected {block_expected} source block bytes, got {}",
                    block.pixels.len()
                ));
            }
        }
        Ok(Self {
            origin_x: region.out_x,
            origin_y: region.out_y,
            width: region.out_w,
            height: region.out_h,
            halo: region.halo,
            pixels,
            sources,
        })
    }

    /// The output area's position in the document.
    pub fn origin_x(&self) -> u32 {
        self.origin_x
    }

    pub fn origin_y(&self) -> u32 {
        self.origin_y
    }

    /// The output area's size.
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The halo, in pixels, on each side.
    pub fn halo(&self) -> u32 {
        self.halo
    }

    /// The input pixel at `(x, y)`, relative to the output area's top-left
    /// corner. Panics outside the tile and its halo.
    pub fn rgba8(&self, x: i32, y: i32) -> [u8; 4] {
        let halo = i64::from(self.halo);
        let (x, y) = (i64::from(x), i64::from(y));
        let inside = x >= -halo
            && x < i64::from(self.width) + halo
            && y >= -halo
            && y < i64::from(self.height) + halo;
        assert!(
            inside,
            "rgba8({x}, {y}) lies outside the tile and its halo of {} pixels",
            self.halo
        );
        let stride = u64::from(self.width) + 2 * u64::from(self.halo);
        let column = (x + halo) as u64;
        let row = (y + halo) as u64;
        let index = ((row * stride + column) * 4) as usize;
        [
            self.pixels[index],
            self.pixels[index + 1],
            self.pixels[index + 2],
            self.pixels[index + 3],
        ]
    }

    /// The input bytes of row `y` (including left and right halos), relative to
    /// the output area's top-left corner. Panics outside the tile and its halo.
    pub fn row_bytes(&self, y: i32) -> &'a [u8] {
        let halo = i64::from(self.halo);
        let y = i64::from(y);
        assert!(
            y >= -halo && y < i64::from(self.height) + halo,
            "row_bytes({y}) lies outside the tile and its halo of {} pixels",
            self.halo
        );
        let stride = (u64::from(self.width) + 2 * u64::from(self.halo)) as usize;
        let row = (y + halo) as usize;
        let start = row * stride * 4;
        &self.pixels[start..start + stride * 4]
    }

    /// Returns the pixel at **document** coordinates `(x, y)` from the first
    /// declared source block that contains it, or `None` when no block does.
    pub fn source(&self, x: i32, y: i32) -> Option<[u8; 4]> {
        let (px, py) = (i64::from(x), i64::from(y));
        for block in self.sources {
            let bx = i64::from(block.rect.x);
            let by = i64::from(block.rect.y);
            let bw = i64::from(block.rect.w);
            let bh = i64::from(block.rect.h);
            if px >= bx && px < bx + bw && py >= by && py < by + bh {
                let col = (px - bx) as u64;
                let row = (py - by) as u64;
                let index = ((row * (bw as u64) + col) * 4) as usize;
                return Some([
                    block.pixels[index],
                    block.pixels[index + 1],
                    block.pixels[index + 2],
                    block.pixels[index + 3],
                ]);
            }
        }
        None
    }
}

/// The output of one tile: `width × height` straight RGBA8 pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileMut {
    origin_x: u32,
    origin_y: u32,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl TileMut {
    #[doc(hidden)]
    pub fn new(origin_x: u32, origin_y: u32, width: u32, height: u32) -> Self {
        let len = (u64::from(width) * u64::from(height) * 4) as usize;
        Self {
            origin_x,
            origin_y,
            width,
            height,
            pixels: vec![0; len],
        }
    }

    /// Sets the output pixel at `(x, y)`, relative to the output area's top-left
    /// corner. Panics outside the tile.
    pub fn set_rgba8(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        assert!(
            x < self.width && y < self.height,
            "set_rgba8({x}, {y}) lies outside the {}×{} output",
            self.width,
            self.height
        );
        let index = ((u64::from(y) * u64::from(self.width) + u64::from(x)) * 4) as usize;
        self.pixels[index..index + 4].copy_from_slice(&rgba);
    }

    /// The output bytes of row `y` (`width * 4` bytes). Panics outside the tile.
    pub fn row_bytes_mut(&mut self, y: u32) -> &mut [u8] {
        assert!(
            y < self.height,
            "row_bytes_mut({y}) lies outside the {}×{} output",
            self.width,
            self.height
        );
        let row_bytes = self.width as usize * 4;
        let start = y as usize * row_bytes;
        &mut self.pixels[start..start + row_bytes]
    }

    pub fn origin_x(&self) -> u32 {
        self.origin_x
    }

    pub fn origin_y(&self) -> u32 {
        self.origin_y
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    #[doc(hidden)]
    pub fn into_bytes(self) -> Vec<u8> {
        self.pixels
    }
}
