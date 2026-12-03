#![forbid(unsafe_code)]

use std::{
    io::{self, Write},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use gfx::blendmode::{BM_OPAC_SHIFT, bm_row_inplace};

mod diagnostic;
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
mod pixels;
mod png_io;

use diagnostic::msg;
pub use diagnostic::{Diagnostic, Message};
pub use job::{CancelToken, MAX_FILE_BYTES, ReadLimits};
pub use layer::{BlendMode, LayerMeta, LayerProps};
pub(crate) use limits::check_layer_pixel_limit;
pub use limits::{MAX_IMAGE_SIDE, MAX_PIXELS, check_image_dimensions, image_too_large};
pub use metadata::{
    Block, BlockFormat, BlockPlace, MAX_BLOCKS, MAX_METADATA_BLOCK, MAX_METADATA_BYTES, Metadata,
    Resolution, ResolutionUnit,
};
pub use parallel::{for_each_row, for_each_row_with};
pub use pixels::Pixels;
pub use png_io::{DecodedPng, PngCompression, PngDepth, decode_png_rgba};

#[inline]
pub fn mul_u8(a: u8, b: u8) -> u8 {
    ((u32::from(a) * u32::from(b) + 127) / 255) as u8
}

pub fn is_valid_layer_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.contains('\0')
}

pub fn try_vec_with_capacity<T>(len: usize) -> io::Result<Vec<T>> {
    let mut vec = Vec::new();
    vec.try_reserve_exact(len)
        .map_err(|error| io::Error::new(io::ErrorKind::OutOfMemory, error))?;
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

/// An RGBA pixel, laid out exactly as its four bytes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(transparent)]
pub struct Pixel(pub [u8; 4]);

impl Pixel {
    #[inline]
    pub fn scale_alpha(self, factor: u8) -> Self {
        match factor {
            0 => Self::default(),
            255 => self,
            _ => {
                let alpha = mul_u8(self.0[3], factor);
                if alpha == 0 {
                    Self::default()
                } else {
                    Self([self.0[0], self.0[1], self.0[2], alpha])
                }
            }
        }
    }

    #[inline]
    pub fn premul_channels(self) -> [u8; 4] {
        let [r, g, b, a] = self.0;
        match a {
            0 => [0, 0, 0, 0],
            255 => [r, g, b, 255],
            _ => [mul_u8(r, a), mul_u8(g, a), mul_u8(b, a), a],
        }
    }

    #[inline]
    pub fn from_bgra([b, g, r, a]: [u8; 4]) -> Self {
        Self([r, g, b, a])
    }

    #[inline]
    pub fn to_bgra(self) -> [u8; 4] {
        let [r, g, b, a] = self.0;
        [b, g, r, a]
    }

    #[inline]
    pub fn to_argb_u32(self) -> u32 {
        let [r, g, b, a] = self.0;
        (u32::from(a) << 24) | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
    }

    /// A copy of the pixels' bytes. To only read them, borrow them with
    /// `bytemuck::cast_slice`.
    pub fn to_rgba_bytes(pixels: &[Self]) -> io::Result<Vec<u8>> {
        let bytes: &[u8] = bytemuck::cast_slice(pixels);
        let mut copy = try_vec_with_capacity(bytes.len())?;
        copy.extend_from_slice(bytes);
        Ok(copy)
    }

    /// A copy of the bytes as pixels. Trailing bytes that don't make a pixel
    /// are ignored.
    pub fn from_rgba_bytes(bytes: &[u8]) -> io::Result<Vec<Self>> {
        let whole: &[Self] = bytemuck::cast_slice(&bytes[..bytes.len() / 4 * 4]);
        let mut pixels = try_vec_with_capacity(whole.len())?;
        pixels.extend_from_slice(whole);
        Ok(pixels)
    }

    /// Like [`Self::from_rgba_bytes`], reusing the allocation when possible.
    pub fn from_rgba_vec(bytes: Vec<u8>) -> io::Result<Vec<Self>> {
        bytemuck::allocation::try_cast_vec(bytes)
            .or_else(|(_, bytes)| Self::from_rgba_bytes(&bytes))
    }

    /// This pixel merged over `background` as parts of one picture that do not
    /// overlap: their opacities add, and past full opacity the background gives
    /// only what this pixel leaves free. Over an opaque background that is
    /// Normal.
    pub fn merge(self, background: Self, opacity: u8) -> Self {
        let front = mul_u8(self.0[3], opacity);
        if front == 0 {
            return background;
        }
        let back = background.0[3].min(255 - front);
        let alpha = front + back;
        let (front, back, total) = (u32::from(front), u32::from(back), u32::from(alpha));
        let mut channels = [0, 0, 0, alpha];
        for (index, channel) in channels[..3].iter_mut().enumerate() {
            let value = u32::from(self.0[index]) * front + u32::from(background.0[index]) * back;
            *channel = ((value + total / 2) / total) as u8;
        }
        Self(channels)
    }

    pub fn over(self, background: Self, opacity: u8) -> Self {
        let front_alpha = u32::from(self.0[3]) * u32::from(opacity);
        let front_weight = front_alpha * 255;
        let back_weight = u32::from(background.0[3]) * (255 * 255 - front_alpha);
        let weight = front_weight + back_weight;
        let alpha = ((weight + 32_512) / 65_025) as u8;

        if alpha == 0 {
            return Self::default();
        }

        let mut channels = [0, 0, 0, alpha];
        for (index, channel) in channels[..3].iter_mut().enumerate() {
            let value = u32::from(self.0[index]) * front_weight
                + u32::from(background.0[index]) * back_weight;
            *channel = ((value + weight / 2) / weight) as u8;
        }
        Self(channels)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerData {
    pub name: String,
    pub visible: bool,
    pub opacity: u8,
    pub blend: BlendMode,
    pub pixels: Pixels,
    pub(crate) pdn_background: u8,
    pub(crate) pdn_metadata: Vec<u8>,
    pub(crate) cut_edge: CutEdge,
}

/// Whether a layer was made to keep the edges of soft cuts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CutEdge {
    #[default]
    No,
    /// Hidden, and as the program left it, so that it can take more edges.
    Intact,
    /// Changed since: a picture like any other, which may still hold what was
    /// cut.
    Changed,
}

impl LayerData {
    /// An opaque, visible layer in Normal mode.
    fn new(name: String, pixels: impl Into<Pixels>) -> Self {
        Self {
            name,
            visible: true,
            opacity: 255,
            blend: BlendMode::Normal,
            pixels: pixels.into(),
            pdn_background: 0,
            pdn_metadata: Vec::new(),
            cut_edge: CutEdge::No,
        }
    }

    /// No longer as the program left it, if it keeps edges.
    fn touch_cut_edge(&mut self) {
        if self.cut_edge == CutEdge::Intact {
            self.cut_edge = CutEdge::Changed;
        }
    }

    fn with_pixels(&self, pixels: Pixels) -> Self {
        Self {
            name: self.name.clone(),
            visible: self.visible,
            opacity: self.opacity,
            blend: self.blend,
            pixels,
            pdn_background: self.pdn_background,
            pdn_metadata: self.pdn_metadata.clone(),
            cut_edge: match self.cut_edge {
                CutEdge::No => CutEdge::No,
                _ => CutEdge::Changed,
            },
        }
    }
}

/// A layer of a document, with a stamp that changes whenever the layer may
/// have: no two states of any layers share one.
struct Layer {
    data: LayerData,
    revision: u64,
}

fn next_revision() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl std::ops::Deref for Layer {
    type Target = LayerData;

    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

/// Every change to a layer goes through here.
impl std::ops::DerefMut for Layer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.revision = next_revision();
        self.data.touch_cut_edge();
        &mut self.data
    }
}

impl Layer {
    fn new(data: LayerData) -> Self {
        Self {
            data,
            revision: next_revision(),
        }
    }

    /// Whether the layer contributes to composites.
    fn shows(&self) -> bool {
        self.visible && self.opacity != 0
    }
}

/// The composite of the layers below one layer, kept from call to call while
/// that layer is shown with other pixels. See
/// [`Document::composite_with_override`].
#[derive(Default)]
pub struct CompositeCache {
    /// The canvas size and the stamps of the layers composited into `below`.
    key: Option<(u32, u32, Vec<u64>)>,
    /// Empty when no layer below shows anything.
    below: Vec<Pixel>,
}

pub struct Document {
    width: u32,
    height: u32,
    layers: Vec<Layer>,
    /// Shared by copies of the document.
    metadata: Arc<Metadata>,
    /// The other items of a PDN file, as they were read.
    pdn_items: Arc<Vec<u8>>,
    /// The stamp of the only layer while it holds the picture of the file read,
    /// which previews and some blocks in the metadata describe.
    source_picture: Option<u64>,
}

impl Document {
    pub fn new(width: u32, height: u32) -> io::Result<Self> {
        check_image_dimensions(width, height, 1)?;
        let mut document = Self {
            width,
            height,
            layers: Vec::new(),
            metadata: Default::default(),
            pdn_items: Default::default(),
            source_picture: None,
        };
        document.add_layer("Background")?;
        Ok(document)
    }

    /// A single-layer document of `width` x `height` pixels, row by row, with
    /// `dpi` as its resolution if the file gave one.
    pub fn from_pixels(
        width: u32,
        height: u32,
        pixels: Vec<Pixel>,
        dpi: Option<(f64, f64)>,
    ) -> io::Result<Self> {
        let mut document = Self::from_layer_pixels(width, height, pixels)?;
        if let Some((x, y)) = dpi {
            document.set_resolution(Resolution::per_inch(x, y));
        }
        Ok(document)
    }

    /// A single-layer document that takes ownership of its pixels, like
    /// [`Self::new`] without first allocating a blank layer.
    pub(crate) fn from_layer_pixels(
        width: u32,
        height: u32,
        pixels: Vec<Pixel>,
    ) -> io::Result<Self> {
        let count = check_image_dimensions(width, height, 1)?;
        if pixels.len() as u64 != count {
            return Err(invalid_input(msg::INVALID_LAYER_SIZE));
        }
        Ok(Self {
            width,
            height,
            layers: vec![Layer::new(LayerData::new("Background".into(), pixels))],
            metadata: Default::default(),
            pdn_items: Default::default(),
            source_picture: None,
        })
    }

    /// A copy of the whole document, for work on another thread. It shares the
    /// pixels, which are copied only when either side writes them.
    pub fn snapshot(&self) -> io::Result<Self> {
        let layers = self
            .layers
            .iter()
            .map(|layer| Layer::new(layer.data.clone()))
            .collect();
        let mut copy = Self {
            width: self.width,
            height: self.height,
            layers,
            metadata: self.metadata.clone(),
            pdn_items: self.pdn_items.clone(),
            source_picture: None,
        };
        if self.has_source_picture() {
            copy.mark_source_picture();
        }
        Ok(copy)
    }

    /// Copies a layer's pixels if they are shared, without changing them, so
    /// that the writes that follow cannot fail.
    pub fn make_layer_writable(&mut self, layer: usize) -> io::Result<()> {
        let layer = self
            .layers
            .get_mut(layer)
            .ok_or_else(|| invalid_input(msg::LAYER_MISSING))?;
        // The contents stay, and so does the revision.
        layer.data.pixels.make_mut().map(drop)
    }

    pub fn add_layer(&mut self, name: impl Into<String>) -> io::Result<usize> {
        let index = self.layers.len();
        self.insert_blank_layer(index, name)?;
        Ok(index)
    }

    pub fn insert_blank_layer(&mut self, index: usize, name: impl Into<String>) -> io::Result<()> {
        self.check_insert_position(index)?;
        // All empty layers share one buffer.
        let blank = self.layers.iter().find(|layer| layer.pixels.is_blank());
        let pixels = match blank {
            Some(layer) => layer.pixels.clone(),
            None => Pixels::blank(self.pixel_count()?)?,
        };
        self.layers
            .insert(index, Layer::new(LayerData::new(name.into(), pixels)));
        Ok(())
    }

    pub fn layer_name(&self, layer: usize) -> Option<&str> {
        self.layers.get(layer).map(|layer| layer.name.as_str())
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn resolution_dpi(&self) -> (f64, f64) {
        self.metadata.resolution.dpi()
    }

    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    /// Replaces the metadata, if it is within the limits.
    pub fn set_metadata(&mut self, metadata: Metadata) -> io::Result<()> {
        metadata.check()?;
        self.metadata = Arc::new(metadata);
        Ok(())
    }

    /// Records that the document shows the picture of the file it was read
    /// from, which only a document of one layer can.
    pub fn mark_source_picture(&mut self) {
        self.source_picture = match self.layers.as_slice() {
            [layer] => Some(layer.revision),
            _ => None,
        };
    }

    /// Whether the picture is still the one of the file read: nothing of the
    /// only layer has changed since [`Self::mark_source_picture`]. Undoing a
    /// change does not bring this back.
    pub fn has_source_picture(&self) -> bool {
        matches!(self.layers.as_slice(), [layer] if self.source_picture == Some(layer.revision))
    }

    /// Whether a PDN file's items hold information that is not in
    /// [`Self::metadata`], which only PDN files keep.
    pub fn has_unread_pdn_items(&self) -> bool {
        pdn_metadata::holds_unread(&self.pdn_items, &self.metadata.exif)
    }

    fn set_color_profile(&mut self, profile: Vec<u8>) {
        Arc::make_mut(&mut self.metadata).color_profile = profile;
    }

    fn set_resolution(&mut self, resolution: Resolution) {
        Arc::make_mut(&mut self.metadata).resolution = resolution;
    }

    pub fn layer_pixels(&self, layer: usize) -> Option<&[Pixel]> {
        self.layers.get(layer).map(|layer| &*layer.pixels)
    }

    /// Exchanges the pixels of a layer with `pixels`, without copying either.
    pub fn swap_layer_pixels(&mut self, layer: usize, pixels: &mut Pixels) -> io::Result<()> {
        let layer = self.layer_mut(layer)?;
        if layer.pixels.len() != pixels.len() {
            return Err(invalid_input(msg::INVALID_LAYER_SIZE));
        }
        std::mem::swap(&mut layer.pixels, pixels);
        Ok(())
    }

    /// The rows of a layer from `min` to `max`, both included, top to bottom.
    /// `None` if the layer or the region does not exist.
    pub fn layer_rows(
        &self,
        layer: usize,
        min: (u32, u32),
        max: (u32, u32),
    ) -> Option<impl Iterator<Item = &[Pixel]>> {
        if min.0 > max.0 || min.1 > max.1 || max.0 >= self.width || max.1 >= self.height {
            return None;
        }
        let rows = self
            .layers
            .get(layer)?
            .pixels
            .chunks_exact(self.width as usize);
        let columns = min.0 as usize..max.0 as usize + 1;
        Some(
            rows.take(max.1 as usize + 1)
                .skip(min.1 as usize)
                .map(move |row| &row[columns.clone()]),
        )
    }

    /// The pixels of a layer, to change them. A buffer that is shared is copied
    /// first.
    pub fn layer_pixels_mut(&mut self, layer: usize) -> io::Result<&mut [Pixel]> {
        self.layer_mut(layer)?.pixels.make_mut()
    }

    /// Row `y` of a layer, to change it.
    pub fn layer_row_mut(&mut self, layer: usize, y: u32) -> io::Result<&mut [Pixel]> {
        if y >= self.height {
            return Err(invalid_input(msg::PIXEL_OUTSIDE));
        }
        let width = self.width as usize;
        let pixels = self.layer_pixels_mut(layer)?;
        Ok(&mut pixels[y as usize * width..][..width])
    }

    /// Exchanges the pixels from `min` to `max`, both included, with `pixels`,
    /// which holds them row by row.
    pub fn swap_layer_region(
        &mut self,
        layer: usize,
        min: (u32, u32),
        max: (u32, u32),
        pixels: &mut [Pixel],
    ) -> io::Result<()> {
        if min.0 > max.0 || min.1 > max.1 || max.0 >= self.width || max.1 >= self.height {
            return Err(invalid_input(msg::INVALID_LAYER_SIZE));
        }
        let (width, height) = (max.0 - min.0 + 1, max.1 - min.1 + 1);
        if pixels.len() as u64 != u64::from(width) * u64::from(height) {
            return Err(invalid_input(msg::INVALID_LAYER_SIZE));
        }
        let stride = self.width as usize;
        let target = self.layer_pixels_mut(layer)?;
        let rows = target.chunks_exact_mut(stride).skip(min.1 as usize);
        for (row, target) in pixels.chunks_exact_mut(width as usize).zip(rows) {
            target[min.0 as usize..][..row.len()].swap_with_slice(row);
        }
        Ok(())
    }

    pub fn remap(
        &self,
        width: u32,
        height: u32,
        sample: impl Fn(&[Pixel], u32, u32) -> Pixel + Sync,
    ) -> io::Result<Self> {
        check_image_dimensions(width, height, self.layers.len())?;
        let mut mapped = Self {
            width,
            height,
            layers: Vec::new(),
            metadata: self.metadata.clone(),
            pdn_items: self.pdn_items.clone(),
            source_picture: None,
        };
        let mut blank: Option<Pixels> = None;
        for layer in &self.layers {
            let mut pixels = mapped.allocate_pixels()?;
            let src: &[Pixel] = &layer.pixels;
            parallel::for_each_row(&mut pixels, width as usize, |y, row| {
                let y = y as u32;
                for (x, pixel) in row.iter_mut().enumerate() {
                    *pixel = sample(src, x as u32, y);
                }
            });
            // Layers that stay empty go on sharing one buffer.
            let pixels = if layer.pixels.is_blank() && pixels.iter().all(|p| *p == Pixel::default())
            {
                match &blank {
                    Some(blank) => blank.clone(),
                    None => blank.insert(Pixels::from_blank(pixels)).clone(),
                }
            } else {
                pixels.into()
            };
            mapped.layers.push(Layer::new(layer.with_pixels(pixels)));
        }
        Ok(mapped)
    }

    pub fn flattened(&self) -> io::Result<Self> {
        let pixels = self.composite()?;
        let mut document = Self {
            width: self.width,
            height: self.height,
            layers: Vec::new(),
            metadata: self.metadata.clone(),
            pdn_items: self.pdn_items.clone(),
            source_picture: None,
        };
        document.layers.push(Layer::new(LayerData::new(
            "Merged image".to_owned(),
            pixels,
        )));
        Ok(document)
    }

    /// A document like this one, with its resolution and metadata, whose only
    /// layer is `data`.
    pub fn with_only_layer(&self, data: LayerData) -> io::Result<Self> {
        self.validate_layer_data(&data)?;
        Ok(Self {
            width: self.width,
            height: self.height,
            layers: vec![Layer::new(data)],
            metadata: self.metadata.clone(),
            pdn_items: self.pdn_items.clone(),
            source_picture: None,
        })
    }

    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    pub fn layer_properties(&self, layer: usize) -> Option<LayerProps> {
        self.layers.get(layer).map(|layer| LayerProps {
            visible: layer.visible,
            opacity: layer.opacity,
        })
    }

    pub fn layer_meta(&self, layer: usize) -> Option<LayerMeta> {
        self.layers.get(layer).map(|layer| LayerMeta {
            name: layer.name.clone(),
            visible: layer.visible,
            opacity: layer.opacity,
            blend: layer.blend,
        })
    }

    /// A stamp that changes whenever the layer may have, and that no other
    /// layer state shares.
    pub fn layer_revision(&self, layer: usize) -> Option<u64> {
        self.layers.get(layer).map(|layer| layer.revision)
    }

    pub fn layer_blend_mode(&self, layer: usize) -> Option<BlendMode> {
        self.layers.get(layer).map(|layer| layer.blend)
    }

    pub fn set_layer_name(&mut self, layer: usize, name: impl Into<String>) -> io::Result<()> {
        let name = name.into();
        if !is_valid_layer_name(&name) {
            return Err(invalid_input(msg::INVALID_LAYER_NAME));
        }
        // A name changes nothing of the picture.
        let source = self.has_source_picture();
        self.layer_mut(layer)?.name = name;
        if source {
            self.mark_source_picture();
        }
        Ok(())
    }

    pub fn set_layer_blend_mode(&mut self, layer: usize, blend: BlendMode) -> io::Result<()> {
        self.layer_mut(layer)?.blend = blend;
        Ok(())
    }

    /// A layer's contents, whose pixels stay shared until written.
    pub fn clone_layer_data(&self, layer: usize) -> io::Result<LayerData> {
        Ok(self.layer(layer)?.data.clone())
    }

    pub fn replace_layer_data(&mut self, index: usize, data: LayerData) -> io::Result<LayerData> {
        self.validate_layer_data(&data)?;
        let slot = self.layer_mut(index)?;
        let previous = slot.data.clone();
        *slot = Layer::new(data);
        Ok(previous)
    }

    pub fn insert_layer_data(&mut self, index: usize, data: LayerData) -> io::Result<()> {
        self.check_insert_position(index)?;
        self.validate_layer_data(&data)?;
        self.layers.insert(index, Layer::new(data));
        Ok(())
    }

    /// Checks whether `count` more layers stay within the total pixel limit.
    pub fn check_room_for_layers(&self, count: usize) -> io::Result<()> {
        check_layer_pixel_limit(
            self.width,
            self.height,
            self.layers.len().saturating_add(count),
            io::ErrorKind::InvalidInput,
            msg::TOTAL_LAYER_LIMIT,
        )?;
        Ok(())
    }

    /// Whether `count` more layers stay within the total pixel limit.
    pub fn has_room_for_layers(&self, count: usize) -> bool {
        self.check_room_for_layers(count).is_ok()
    }

    /// Whether the layer keeps the edges of soft cuts and can take more: it is
    /// as [`Self::mark_cut_edge`] left it. Showing it, painting it, merging into
    /// it, or any other change ends that, as does copying it.
    pub fn is_cut_edge(&self, layer: usize) -> bool {
        self.layers.get(layer).is_some_and(|layer| {
            layer.cut_edge == CutEdge::Intact
                && !layer.visible
                && layer.opacity == 255
                && layer.blend == BlendMode::Normal
        })
    }

    /// Whether a hidden layer made to keep edges still holds pixels, and with
    /// them part of a picture that was cut.
    pub fn hides_cut_edges(&self) -> bool {
        self.layers.iter().any(|layer| {
            layer.cut_edge != CutEdge::No
                && !layer.visible
                && layer.pixels.iter().any(|pixel| pixel.0[3] != 0)
        })
    }

    /// Records that the layer, as it is now, keeps the edges of cuts from the
    /// layer above it. PDN files hold this in an item of the layer.
    pub fn mark_cut_edge(&mut self, layer: usize) -> io::Result<()> {
        // Set past the guard that records changes.
        self.layer_mut(layer)?.cut_edge = CutEdge::Intact;
        Ok(())
    }

    /// Checks that a new layer can be inserted at `index` without exceeding
    /// the total pixel limit.
    fn check_insert_position(&self, index: usize) -> io::Result<()> {
        if index > self.layers.len() {
            return Err(invalid_input(msg::INVALID_LAYER_POSITION));
        }
        check_layer_pixel_limit(
            self.width,
            self.height,
            self.layers.len() + 1,
            io::ErrorKind::InvalidInput,
            msg::TOTAL_LAYER_LIMIT,
        )?;
        Ok(())
    }

    pub fn remove_layer(&mut self, index: usize) -> io::Result<LayerData> {
        if self.layers.len() <= 1 {
            return Err(invalid_input(msg::LAST_LAYER));
        }
        self.layer(index)?;
        Ok(self.layers.remove(index).data)
    }

    pub fn duplicate_layer(&mut self, index: usize) -> io::Result<usize> {
        self.duplicate_layer_with_name(index, |name| format!("{name} (copy)"))
    }

    pub fn duplicate_layer_with_name(
        &mut self,
        index: usize,
        name: impl FnOnce(&str) -> String,
    ) -> io::Result<usize> {
        let mut copy = self.clone_layer_data(index)?;
        copy.name = name(&copy.name);
        copy.pdn_background = 0;
        if copy.cut_edge == CutEdge::Intact {
            copy.cut_edge = CutEdge::Changed;
        }
        let target = index + 1;
        self.insert_layer_data(target, copy)?;
        Ok(target)
    }

    pub fn move_layer(&mut self, from: usize, to: usize) -> io::Result<()> {
        if from >= self.layers.len() || to >= self.layers.len() {
            return Err(invalid_input(msg::INVALID_LAYER_INDEX));
        }
        if from == to {
            return Ok(());
        }
        let layer = self.layers.remove(from);
        self.layers.insert(to, layer);
        Ok(())
    }

    pub fn merge_layer_down(&mut self, index: usize) -> io::Result<(LayerData, LayerData)> {
        if index == 0 || index >= self.layers.len() {
            return Err(invalid_input(msg::NO_LAYER_BELOW));
        }
        let bottom_before = self.clone_layer_data(index - 1)?;
        let needs_blend = self.layers[index].visible && self.layers[index].opacity > 0;
        // Allocated before the top layer is removed, so a failure changes nothing.
        let merged = if needs_blend {
            Some(try_vec_filled(
                self.layers[index - 1].pixels.len(),
                Pixel::default(),
            )?)
        } else {
            None
        };
        let top = self.remove_layer(index)?;
        if let Some(mut merged) = merged {
            let width = self.width as usize;
            if bottom_before.visible {
                if bottom_before.opacity == 255 {
                    let bottom_px: &[Pixel] = &bottom_before.pixels;
                    let top_px: &[Pixel] = &top.pixels;
                    parallel::for_each_row(&mut merged, width, |y, row| {
                        let start = y * width;
                        let end = start + width;
                        row.copy_from_slice(&bottom_px[start..end]);
                        blend_onto(row, &top_px[start..end], top.blend, top.opacity);
                    });
                } else {
                    let bottom_px: &[Pixel] = &bottom_before.pixels;
                    let top_px: &[Pixel] = &top.pixels;
                    parallel::for_each_row(&mut merged, width, |y, row| {
                        let start = y * width;
                        let end = start + width;
                        blend_onto(
                            row,
                            &bottom_px[start..end],
                            BlendMode::Normal,
                            bottom_before.opacity,
                        );
                        blend_onto(row, &top_px[start..end], top.blend, top.opacity);
                    });
                    self.layers[index - 1].opacity = 255;
                }
            } else {
                let top_px: &[Pixel] = &top.pixels;
                parallel::for_each_row(&mut merged, width, |y, row| {
                    let start = y * width;
                    let end = start + width;
                    blend_onto(row, &top_px[start..end], BlendMode::Normal, top.opacity);
                });
                let bottom = &mut self.layers[index - 1];
                bottom.visible = true;
                bottom.opacity = 255;
                bottom.blend = top.blend;
            }
            self.layers[index - 1].pixels = merged.into();
        }
        Ok((top, bottom_before))
    }

    pub fn layer_thumbnail(&self, layer: usize, max_side: u32) -> Option<(u32, u32, Vec<Pixel>)> {
        let pixels = self.layer_pixels(layer)?;
        Some(sample_thumbnail(pixels, self.width, self.height, max_side))
    }

    pub fn composite_thumbnail(&self, max_side: u32) -> io::Result<(u32, u32, Vec<Pixel>)> {
        let pixels = self.composite()?;
        Ok(sample_thumbnail(&pixels, self.width, self.height, max_side))
    }

    fn validate_layer_data(&self, data: &LayerData) -> io::Result<()> {
        let expected = (u64::from(self.width) * u64::from(self.height)) as usize;
        if data.pixels.len() != expected || !is_valid_layer_name(&data.name) {
            return Err(invalid_input(msg::INCOMPATIBLE_LAYER_DATA));
        }
        Ok(())
    }

    pub fn remove_top_layer(&mut self) {
        self.take_top_layer_pixels();
    }

    pub fn take_top_layer_pixels(&mut self) -> Option<Pixels> {
        if self.layers.len() > 1 {
            self.layers.pop().map(|layer| layer.data.pixels)
        } else {
            None
        }
    }

    pub fn pixel(&self, layer: usize, x: u32, y: u32) -> Option<Pixel> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = (u64::from(y) * u64::from(self.width) + u64::from(x)) as usize;
        Some(self.layers.get(layer)?.pixels[index])
    }

    pub fn set_layer_properties(&mut self, layer: usize, props: LayerProps) -> io::Result<()> {
        let layer = self.layer_mut(layer)?;
        layer.visible = props.visible;
        layer.opacity = props.opacity;
        Ok(())
    }

    pub fn fill_layer(&mut self, layer: usize, pixel: Pixel) -> io::Result<()> {
        self.layer_pixels_mut(layer)?.fill(pixel);
        Ok(())
    }

    pub fn set_pixel(&mut self, layer: usize, x: u32, y: u32, pixel: Pixel) -> io::Result<()> {
        if x >= self.width || y >= self.height {
            return Err(invalid_input(msg::PIXEL_OUTSIDE));
        }
        let index = (u64::from(y) * u64::from(self.width) + u64::from(x)) as usize;
        self.layer_pixels_mut(layer)?[index] = pixel;
        Ok(())
    }

    pub fn composite(&self) -> io::Result<Vec<Pixel>> {
        self.composite_rect((0, 0), (self.width - 1, self.height - 1))
    }

    pub fn composite_pixel(&self, x: u32, y: u32) -> io::Result<Pixel> {
        Ok(self.composite_rect((x, y), (x, y))?[0])
    }

    pub fn composite_rect(&self, min: (u32, u32), max: (u32, u32)) -> io::Result<Vec<Pixel>> {
        let mut composite = self.blank_region(min, max)?;
        self.for_each_region_row(&mut composite, min, max, |_, row, start| {
            Self::blend_rows(row, start, &self.layers);
        });
        Ok(composite)
    }

    /// The composite from `min` to `max`, both included, as it would be if that
    /// region of `layer` held `pixels`, row by row. The layer keeps its own
    /// visibility, opacity, and blend mode.
    ///
    /// `cache` holds the layers below between calls and notices by itself when
    /// they, their order, or the canvas change.
    pub fn composite_with_override(
        &self,
        min: (u32, u32),
        max: (u32, u32),
        layer: usize,
        pixels: &[Pixel],
        cache: &mut CompositeCache,
    ) -> io::Result<Vec<Pixel>> {
        self.composite_with_override_as(min, max, layer, pixels, None, cache)
    }

    /// [`Self::composite_with_override`] with `layer` in the mode `blend`, if
    /// one is given.
    pub fn composite_with_override_as(
        &self,
        min: (u32, u32),
        max: (u32, u32),
        layer: usize,
        pixels: &[Pixel],
        blend: Option<BlendMode>,
        cache: &mut CompositeCache,
    ) -> io::Result<Vec<Pixel>> {
        let mut composite = self.blank_region(min, max)?;
        if pixels.len() != composite.len() {
            return Err(invalid_input(msg::INVALID_LAYER_SIZE));
        }
        let replaced = self.layer(layer)?;
        let below = &self.layers[..layer];
        let key = (
            self.width,
            self.height,
            below.iter().map(|layer| layer.revision).collect(),
        );
        if cache.key.as_ref() != Some(&key) {
            cache.key = None;
            cache.below = Vec::new();
            if below.iter().any(|layer| layer.shows()) {
                let (full_min, full_max) = ((0, 0), (self.width - 1, self.height - 1));
                cache.below = self.blank_region(full_min, full_max)?;
                self.for_each_region_row(&mut cache.below, full_min, full_max, |_, row, start| {
                    Self::blend_rows(row, start, below);
                });
            }
            cache.key = Some(key);
        }
        let width = (max.0 - min.0 + 1) as usize;
        let base = &cache.below;
        self.for_each_region_row(&mut composite, min, max, |index, row, start| {
            if !base.is_empty() {
                row.copy_from_slice(&base[start..start + row.len()]);
            }
            // The replacement pixels start at `min`.
            if replaced.shows() {
                let source = &pixels[index * width..][..width];
                let blend = blend.unwrap_or(replaced.blend);
                blend_onto(row, source, blend, replaced.opacity);
            }
            Self::blend_rows(row, start, &self.layers[layer + 1..]);
        });
        Ok(composite)
    }

    /// A transparent buffer for the region from `min` to `max`.
    fn blank_region(&self, min: (u32, u32), max: (u32, u32)) -> io::Result<Vec<Pixel>> {
        if min.0 > max.0 || min.1 > max.1 || max.0 >= self.width || max.1 >= self.height {
            return Err(invalid_input(msg::INVALID_COMPOSITE_REGION));
        }
        let width = (max.0 - min.0 + 1) as usize;
        let height = (max.1 - min.1 + 1) as usize;
        let count = width
            .checked_mul(height)
            .ok_or_else(|| invalid_input(msg::REGION_TOO_LARGE))?;
        try_vec_filled(count, Pixel::default())
    }

    /// Calls `row` with each row of a region buffer: its number in the region,
    /// its pixels, and where it starts in a full layer.
    fn for_each_region_row(
        &self,
        region: &mut [Pixel],
        min: (u32, u32),
        max: (u32, u32),
        row: impl Fn(usize, &mut [Pixel], usize) + Sync,
    ) {
        let stride = self.width as usize;
        let first = min.1 as usize * stride + min.0 as usize;
        for_each_row(region, (max.0 - min.0 + 1) as usize, |index, pixels| {
            row(index, pixels, first + index * stride);
        });
    }

    /// Blends the row of each of `layers` that begins at `start` onto `row`.
    fn blend_rows(row: &mut [Pixel], start: usize, layers: &[Layer]) {
        for layer in layers.iter().filter(|layer| layer.shows()) {
            blend_onto(
                row,
                &layer.pixels[start..start + row.len()],
                layer.blend,
                layer.opacity,
            );
        }
    }

    pub fn write_pam(&self, mut output: impl Write) -> io::Result<()> {
        let pixels = self.composite()?;
        writeln!(
            output,
            "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR",
            self.width, self.height,
        )?;
        output.write_all(bytemuck::cast_slice(&pixels))
    }

    fn layer(&self, layer: usize) -> io::Result<&Layer> {
        self.layers
            .get(layer)
            .ok_or_else(|| invalid_input(msg::LAYER_MISSING))
    }

    fn layer_mut(&mut self, layer: usize) -> io::Result<&mut Layer> {
        self.layers
            .get_mut(layer)
            .ok_or_else(|| invalid_input(msg::LAYER_MISSING))
    }

    fn pixel_count(&self) -> io::Result<usize> {
        usize::try_from(u64::from(self.width) * u64::from(self.height))
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
    }

    fn allocate_pixels(&self) -> io::Result<Vec<Pixel>> {
        try_vec_filled(self.pixel_count()?, Pixel::default())
    }
}

fn blend_mode_op(blend: BlendMode, opacity: u8) -> u32 {
    // The kernels number their modes as Paint.NET does.
    u32::from(blend.pdn_id()) | (u32::from(opacity) << BM_OPAC_SHIFT)
}

/// Blends a row of pixels onto another in place.
fn blend_onto(destination: &mut [Pixel], source: &[Pixel], blend: BlendMode, opacity: u8) {
    // The library has no such kernel.
    if blend == BlendMode::Merge {
        for (under, over) in destination.iter_mut().zip(source) {
            *under = over.merge(*under, opacity);
        }
        return;
    }
    bm_row_inplace(
        bytemuck::cast_slice_mut(destination),
        bytemuck::cast_slice(source),
        blend_mode_op(blend, opacity),
    );
}

/// The size of a canvas's thumbnail and the canvas pixel behind each of its
/// pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThumbnailGrid {
    pub width: u32,
    pub height: u32,
    source: (u32, u32),
}

impl ThumbnailGrid {
    /// A thumbnail of a `width` x `height` canvas at most `max_side` wide and
    /// tall.
    pub fn new(width: u32, height: u32, max_side: u32) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let max_side = max_side.max(1);
        let (thumb_w, thumb_h) = if width >= height {
            let thumb_w = width.min(max_side).max(1);
            let thumb_h = ((u64::from(height) * u64::from(thumb_w)).div_ceil(u64::from(width))
                as u32)
                .clamp(1, max_side);
            (thumb_w, thumb_h)
        } else {
            let thumb_h = height.min(max_side).max(1);
            let thumb_w = ((u64::from(width) * u64::from(thumb_h)).div_ceil(u64::from(height))
                as u32)
                .clamp(1, max_side);
            (thumb_w, thumb_h)
        };
        Self {
            width: thumb_w,
            height: thumb_h,
            source: (width, height),
        }
    }

    /// The canvas pixel sampled by each thumbnail pixel, row by row.
    pub fn positions(self) -> impl Iterator<Item = (u32, u32)> {
        let center = |index: u32, count: u32, length: u32| {
            ((u64::from(index) * 2 + 1) * u64::from(length) / (2 * u64::from(count)))
                .min(u64::from(length - 1)) as u32
        };
        (0..self.height).flat_map(move |ty| {
            let y = center(ty, self.height, self.source.1);
            (0..self.width).map(move |tx| (center(tx, self.width, self.source.0), y))
        })
    }
}

fn sample_thumbnail(
    pixels: &[Pixel],
    width: u32,
    height: u32,
    max_side: u32,
) -> (u32, u32, Vec<Pixel>) {
    let grid = ThumbnailGrid::new(width, height, max_side);
    let out = grid
        .positions()
        .map(|(x, y)| pixels[y as usize * width as usize + x as usize])
        .collect();
    (grid.width, grid.height, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_rows_give_a_region_of_a_layer() -> io::Result<()> {
        let mut document = Document::new(4, 3)?;
        for y in 0..3 {
            let row = document.layer_row_mut(0, y)?;
            for (x, pixel) in (0..).zip(row) {
                *pixel = Pixel([x, y as u8, 0, 255]);
            }
        }
        let region: Vec<Vec<[u8; 4]>> = document
            .layer_rows(0, (1, 1), (2, 2))
            .expect("region")
            .map(|row| row.iter().map(|pixel| pixel.0).collect())
            .collect();
        assert_eq!(
            region,
            [
                [[1, 1, 0, 255], [2, 1, 0, 255]],
                [[1, 2, 0, 255], [2, 2, 0, 255]]
            ]
        );
        for (min, max) in [((1, 1), (4, 2)), ((0, 2), (0, 1)), ((0, 0), (0, 3))] {
            assert!(document.layer_rows(0, min, max).is_none());
        }
        assert!(document.layer_rows(1, (0, 0), (0, 0)).is_none());
        assert!(document.layer_row_mut(0, 3).is_err());
        assert!(document.layer_row_mut(1, 0).is_err());
        Ok(())
    }

    #[test]
    fn a_cached_composite_follows_every_change_to_the_document() -> io::Result<()> {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut below = move |limit: u32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % u64::from(limit.max(1))) as u32
        };
        let mut document = Document::new(31, 23)?;
        let mut cache = CompositeCache::default();
        let mut compared = 0;
        for _ in 0..4000 {
            let layers = document.layer_count() as u32;
            let (width, height) = document.dimensions();
            let layer = below(layers) as usize;
            let color = Pixel([below(256) as u8, below(256) as u8, 99, below(256) as u8]);
            match below(11) {
                0 if layers < 5 => {
                    document.add_layer("Layer")?;
                }
                1 if layers > 1 => {
                    document.remove_layer(layer)?;
                }
                2 => document.move_layer(layer, below(layers) as usize)?,
                3 => document.set_pixel(layer, below(width), below(height), color)?,
                4 => document.fill_layer(layer, color)?,
                5 => {
                    let props = LayerProps {
                        visible: below(4) != 0,
                        opacity: below(256) as u8,
                    };
                    document.set_layer_properties(layer, props)?;
                }
                6 => document.set_layer_blend_mode(layer, BlendMode::ALL[below(14) as usize])?,
                7 if layer > 0 => {
                    document.merge_layer_down(layer)?;
                }
                8 => {
                    let data = document.clone_layer_data((layer + 1) % layers as usize)?;
                    document.replace_layer_data(layer, data)?;
                }
                9 => {
                    let pixels = vec![color; (width * height) as usize];
                    document.swap_layer_pixels(layer, &mut pixels.into())?;
                }
                10 if below(20) == 0 => {
                    let size = (20 + below(20), 20 + below(20));
                    document = document
                        .remap(size.0, size.1, |_, x, y| Pixel([x as u8, y as u8, 7, 200]))?;
                }
                _ => {}
            }
            // Compare for one layer over a random region, usually the same one
            // as before so that the cache is reused.
            let (width, height) = document.dimensions();
            let active = (document.layer_count() - 1) / 2;
            let (x, y) = (below(width), below(height));
            let max = (x + below(width - x), y + below(height - y));
            let count = ((max.0 - x + 1) * (max.1 - y + 1)) as usize;
            let replacement = vec![color; count];
            let cached =
                document.composite_with_override((x, y), max, active, &replacement, &mut cache)?;
            let mut whole = document.layer_pixels(active).expect("layer").to_vec();
            for row in y..=max.1 {
                for column in x..=max.0 {
                    whole[(row * width + column) as usize] = color;
                }
            }
            let mut whole = Pixels::from(whole);
            document.swap_layer_pixels(active, &mut whole)?;
            let expected = document.composite_rect((x, y), max);
            document.swap_layer_pixels(active, &mut whole)?;
            assert_eq!(cached, expected?);
            compared += 1;
        }
        assert_eq!(compared, 4000);
        Ok(())
    }

    #[test]
    fn documents_cannot_exceed_the_size_limits() -> io::Result<()> {
        for (width, height) in [(MAX_IMAGE_SIDE + 1, 1), (1, 65535), (16384, 4097)] {
            let error = Document::new(width, height).err().expect("accepted");
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            let document = Document::new(1, 1)?;
            assert!(
                document
                    .remap(width, height, |_, _, _| Pixel::default())
                    .is_err()
            );
        }
        let mut document = Document::new(4096, 4096)?;
        for _ in 0..3 {
            document.add_layer("Layer")?;
        }
        assert!(document.add_layer("One too many").is_err());
        assert!(
            document
                .remap(4097, 4096, |_, _, _| Pixel::default())
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn composites_layers_in_order_and_honors_visibility() -> io::Result<()> {
        let mut doc = Document::new(1, 1)?;
        let red = Pixel([255, 0, 0, 255]);
        doc.fill_layer(0, red)?;
        let overlay = doc.add_layer("Azul")?;
        assert_eq!(doc.layer_name(overlay), Some("Azul"));
        doc.fill_layer(overlay, Pixel([0, 0, 255, 255]))?;
        doc.set_layer_properties(
            overlay,
            LayerProps {
                visible: true,
                opacity: 128,
            },
        )?;
        assert_eq!(doc.composite()?, [Pixel([127, 0, 128, 255])]);
        doc.set_layer_properties(
            overlay,
            LayerProps {
                visible: false,
                opacity: 255,
            },
        )?;
        assert_eq!(doc.composite()?, [red]);
        Ok(())
    }

    #[test]
    fn combines_pixel_alpha_and_layer_opacity() -> io::Result<()> {
        let mut doc = Document::new(1, 1)?;
        doc.fill_layer(0, Pixel([0, 255, 0, 128]))?;
        doc.set_layer_properties(
            0,
            LayerProps {
                visible: true,
                opacity: 128,
            },
        )?;
        assert_eq!(doc.composite()?, [Pixel([0, 255, 0, 64])]);
        Ok(())
    }

    #[test]
    fn exports_rgba_in_row_order() -> io::Result<()> {
        let mut doc = Document::new(2, 2)?;
        doc.set_pixel(0, 0, 1, Pixel([4, 5, 6, 255]))?;
        let mut output = Vec::new();
        doc.write_pam(&mut output)?;
        assert_eq!(
            output,
            b"P7\nWIDTH 2\nHEIGHT 2\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n\0\0\0\0\0\0\0\0\x04\x05\x06\xff\0\0\0\0"
        );
        Ok(())
    }

    #[test]
    fn rejects_empty_canvas_and_invalid_coordinates() -> io::Result<()> {
        assert!(Document::new(0, 1).is_err());
        let mut doc = Document::new(2, 2)?;
        assert!(doc.set_pixel(0, 2, 0, Pixel::default()).is_err());
        assert!(doc.set_pixel(0, 0, 2, Pixel::default()).is_err());
        assert!(doc.fill_layer(1, Pixel::default()).is_err());
        Ok(())
    }

    #[test]
    fn layer_operations_and_partial_composite_preserve_pixels() -> io::Result<()> {
        let mut doc = Document::new(3, 3)?;
        doc.fill_layer(0, Pixel([200, 100, 50, 255]))?;
        let top = doc.add_layer("Topo")?;
        doc.set_pixel(top, 1, 1, Pixel([10, 20, 30, 128]))?;
        doc.set_layer_blend_mode(top, BlendMode::Multiply)?;
        assert_eq!(doc.layer_blend_mode(top), Some(BlendMode::Multiply));

        let dup_idx = doc.duplicate_layer(top)?;
        assert_eq!(doc.layer_name(dup_idx), Some("Topo (copy)"));
        doc.set_layer_name(dup_idx, "Duplicada")?;
        assert_eq!(doc.layer_name(dup_idx), Some("Duplicada"));
        assert!(doc.set_layer_name(dup_idx, "   ").is_err());

        doc.move_layer(dup_idx, 0)?;
        assert_eq!(doc.layer_name(0), Some("Duplicada"));
        assert_eq!(doc.remove_layer(0)?.name, "Duplicada");

        let full = doc.composite()?;
        let partial = doc.composite_rect((1, 1), (2, 2))?;
        assert_eq!(partial[0], full[4]);
        assert_eq!(partial[3], full[8]);

        let (removed_top, bottom_before) = doc.merge_layer_down(1)?;
        assert_eq!(doc.layer_count(), 1);
        assert_eq!(doc.composite()?, full);
        doc.replace_layer_data(0, bottom_before)?;
        doc.insert_layer_data(1, removed_top)?;
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(doc.composite()?, full);
        Ok(())
    }
}
