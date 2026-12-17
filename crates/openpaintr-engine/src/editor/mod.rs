mod history;
mod layers;
mod profile;
mod selection_ops;
mod stroke;
#[cfg(test)]
mod tests;

pub use history::HistoryLabel;
pub use stroke::StrokeSpec;

use std::{
    borrow::Cow,
    collections::{BTreeSet, VecDeque},
    io, mem,
};

use openpaintr_core::{Document, Pixel, Pixels, try_vec_filled};

use self::{
    history::{Edit, HistoryEntry, Restoring},
    stroke::Stroke,
};
use crate::{
    engine_messages::{MISSING_ACTIVE_LAYER, failed},
    paint,
    selection::{Bounds, Point, Selection, bounds_size},
};

/// How moved or pasted pixels combine with the layer under them.
type Join = fn(Pixel, Pixel) -> Pixel;

fn over(piece: Pixel, under: Pixel) -> Pixel {
    piece.over(under, 255)
}

/// For a piece put back where it was cut.
fn summed(piece: Pixel, under: Pixel) -> Pixel {
    piece.merge(under, 255)
}

/// The layers whose pixels changed, which their thumbnails must follow.
#[derive(Debug, Default)]
pub struct LayerChanges {
    /// Layers were added, removed, or reordered, so every index may differ.
    all: bool,
    layers: BTreeSet<usize>,
}

impl LayerChanges {
    pub fn contains(&self, layer: usize) -> bool {
        self.all || self.layers.contains(&layer)
    }

    pub fn is_empty(&self) -> bool {
        !self.all && self.layers.is_empty()
    }

    pub fn merge(&mut self, other: Self) {
        self.all |= other.all;
        self.layers.extend(other.layers);
    }

    fn note(&mut self, edit: &Edit) {
        match edit {
            Edit::Raster { layer, .. }
            | Edit::RasterRect { layer, .. }
            | Edit::LayerPixels { layer, .. }
            | Edit::PastedMerge { layer, .. } => {
                self.layers.insert(*layer);
            }
            Edit::Document { .. }
            | Edit::Restored { .. }
            | Edit::LayerInserted { .. }
            | Edit::LayerRemoved { .. }
            | Edit::LayerMoved { .. }
            | Edit::LayerMergedDown { .. }
            | Edit::Profile { .. } => self.all = true,
            Edit::Selection { .. } | Edit::LayerMetadata { .. } => {}
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DirtyState {
    pub full: bool,
    pub rect: Option<Bounds>,
}

type PixelChange = (Point, Pixel, Pixel);

/// The selection that applying an edit exchanges with the current one, when the
/// edit changes it.
type SelectionSwap = Option<Option<Selection>>;

/// How a change to a layer's pixels is kept in the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Storage {
    /// Each changed pixel with its position: 16 bytes apiece.
    Sparse,
    /// The bounding rectangle of the change: 4 bytes per pixel of it.
    Rect,
    /// The whole layer, which is exchanged without copying.
    Layer,
}

impl Storage {
    fn for_change(changed: usize, rect: Bounds, canvas: Point) -> Self {
        let (width, height) = bounds_size(rect);
        let area = u64::from(width) * u64::from(height);
        if (changed as u64) * 4 < area {
            Self::Sparse
        } else if area * 10 >= u64::from(canvas.0) * u64::from(canvas.1) * 9 {
            Self::Layer
        } else {
            Self::Rect
        }
    }
}

/// The rectangle around `points`, `None` without any.
fn bounds_of(points: impl IntoIterator<Item = Point>) -> Option<Bounds> {
    points.into_iter().fold(None, |bounds, (x, y)| {
        let (min, max) = bounds.unwrap_or(((x, y), (x, y)));
        Some(((min.0.min(x), min.1.min(y)), (max.0.max(x), max.1.max(y))))
    })
}

/// How many pixels differ between two layers `width` pixels wide, and the
/// rectangle around them.
fn difference(before: &[Pixel], after: &[Pixel], width: u32) -> (usize, Option<Bounds>) {
    let width = width as usize;
    let mut changed = 0;
    let mut bounds: Option<Bounds> = None;
    let rows = before.chunks_exact(width).zip(after.chunks_exact(width));
    for (y, (before, after)) in (0_u32..).zip(rows) {
        // Comparing a whole row at once skips unchanged ones quickly.
        if before == after {
            continue;
        }
        let differs = |(before, after): (&Pixel, &Pixel)| before != after;
        let mut pairs = before.iter().zip(after);
        let first = pairs.position(differs).unwrap_or_default();
        let last = before.iter().zip(after).rposition(differs).unwrap_or(first);
        changed += before[first..=last]
            .iter()
            .zip(&after[first..=last])
            .map(|pair| usize::from(differs(pair)))
            .sum::<usize>();
        let (min, max) = bounds.unwrap_or(((first as u32, y), (last as u32, y)));
        bounds = Some((
            (min.0.min(first as u32), min.1),
            (max.0.max(last as u32), y),
        ));
    }
    (changed, bounds)
}

/// The names the editor gives the layers it creates.
#[derive(Clone, Copy)]
pub struct LayerNames {
    /// A new layer, from the number it brings the document to.
    pub numbered: fn(usize) -> String,
    /// A duplicate, from the name of the original.
    pub copy: fn(&str) -> String,
    /// The hidden layer that keeps the edge of a soft cut.
    pub cut_edge: fn() -> String,
}

/// English names.
impl Default for LayerNames {
    fn default() -> Self {
        Self {
            numbered: |number| format!("Layer {number}"),
            copy: |original| format!("{original} (copy)"),
            cut_edge: || "Cut edge".to_owned(),
        }
    }
}

pub struct Editor {
    names: LayerNames,
    pub document: Document,
    pub selected: usize,
    pub selection: Option<Selection>,
    undo: VecDeque<HistoryEntry>,
    redo: VecDeque<HistoryEntry>,
    undo_bytes: usize,
    revision: u64,
    saved_revision: u64,
    next_revision: u64,
    stroke: Option<Stroke>,
    /// How the pixels being pasted restore what was cut, if they can.
    restoring: Option<Restoring>,
    /// Whether the last paste that restored a cut had no room for its edge.
    edge_missed: bool,
    /// The cuts that a paste of the history restores.
    restored: BTreeSet<u64>,
    dirty: DirtyState,
    layer_changes: LayerChanges,
}

impl Editor {
    /// An editor that names new layers in English.
    pub fn new(document: Document) -> Self {
        Self::with_names(document, LayerNames::default())
    }

    pub fn with_names(document: Document, names: LayerNames) -> Self {
        Self {
            names,
            document,
            selected: 0,
            selection: None,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            undo_bytes: 0,
            revision: 0,
            saved_revision: 0,
            next_revision: 1,
            stroke: None,
            restoring: None,
            edge_missed: false,
            restored: BTreeSet::new(),
            dirty: DirtyState {
                full: true,
                rect: None,
            },
            layer_changes: LayerChanges {
                all: true,
                ..LayerChanges::default()
            },
        }
    }

    pub fn has_edits(&self) -> bool {
        !self.undo.is_empty()
            || self
                .stroke
                .as_ref()
                .is_some_and(|stroke| !stroke.is_empty())
    }

    pub fn has_unsaved_edits(&self) -> bool {
        self.saved_revision != self.revision
    }

    pub fn mark_saved(&mut self) {
        self.saved_revision = self.revision;
    }

    /// Notes that no file holds the document as it is, even if it was saved
    /// before: its latest file does not keep all of it.
    pub fn mark_not_kept(&mut self) {
        self.saved_revision = u64::MAX;
    }

    pub fn mark_new_content(&mut self) {
        self.revision = self.next_revision;
        self.next_revision += 1;
    }

    pub fn mark_full_refresh(&mut self) {
        self.dirty.full = true;
        self.dirty.rect = None;
    }

    pub fn mark_dirty_point(&mut self, point: Point) {
        if self.dirty.full {
            return;
        }
        self.dirty.rect = Some(match self.dirty.rect {
            None => (point, point),
            Some((min, max)) => (
                (min.0.min(point.0), min.1.min(point.1)),
                (max.0.max(point.0), max.1.max(point.1)),
            ),
        });
    }

    /// The layers changed since the last call, including by a live stroke.
    pub fn take_layer_changes(&mut self) -> LayerChanges {
        mem::take(&mut self.layer_changes)
    }

    pub fn take_dirty(&mut self) -> DirtyState {
        mem::take(&mut self.dirty)
    }

    /// The pixels of the selected layer.
    pub fn active_pixels(&self) -> io::Result<&[Pixel]> {
        self.document
            .layer_pixels(self.selected)
            .ok_or_else(|| failed(MISSING_ACTIVE_LAYER))
    }

    /// A shared O(1) handle to the pixels of the selected layer.
    pub fn active_pixels_shared(&self) -> io::Result<Pixels> {
        self.document
            .layer_pixels_shared(self.selected)
            .ok_or_else(|| failed(MISSING_ACTIVE_LAYER))
    }

    pub fn sample_buffer(&self, composite: bool) -> io::Result<Cow<'_, [Pixel]>> {
        if composite {
            Ok(Cow::Owned(self.document.composite()?))
        } else {
            Ok(Cow::Borrowed(self.active_pixels()?))
        }
    }

    pub fn sample_pixel(&self, point: Point, composite: bool) -> Pixel {
        if composite {
            self.document
                .composite_pixel(point.0, point.1)
                .unwrap_or_default()
        } else {
            self.document
                .pixel(self.selected, point.0, point.1)
                .unwrap_or_default()
        }
    }
}

fn blit_onto_blank(
    src: &[Pixel],
    src_size: Point,
    dst_size: Point,
    origin: Point,
) -> io::Result<Vec<Pixel>> {
    let len = usize::try_from(u64::from(dst_size.0) * u64::from(dst_size.1))
        .map_err(|_| openpaintr_core::out_of_memory())?;
    let mut pixels = try_vec_filled(len, Pixel::default())?;
    let copy_w = src_size.0.min(dst_size.0.saturating_sub(origin.0)) as usize;
    let copy_h = src_size.1.min(dst_size.1.saturating_sub(origin.1)) as usize;
    let src_stride = src_size.0 as usize;
    let dst_stride = dst_size.0 as usize;
    for y in 0..copy_h {
        let src_start = y * src_stride;
        let dst_start = (y + origin.1 as usize) * dst_stride + origin.0 as usize;
        pixels[dst_start..dst_start + copy_w].copy_from_slice(&src[src_start..src_start + copy_w]);
    }
    Ok(pixels)
}

/// The canvas that holds both the current one, `canvas`, and an image of
/// `image`'s size placed at its top left.
#[must_use]
pub fn canvas_fitting(canvas: Point, image: Point) -> Point {
    (canvas.0.max(image.0), canvas.1.max(image.1))
}
