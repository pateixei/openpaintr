use super::engine_messages::{
    EMPTY_SELECTION, INVALID_PARAMETER, INVALID_PREVIEW_SIZE, MISSING_ACTIVE_LAYER, failed,
    invalid_input,
};
use openpaintr_core::{LayerMeta, LayerProps};
use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap, VecDeque},
    io, mem,
    sync::atomic::{AtomicBool, Ordering},
};

use openpaintr_core::{
    BlendMode, Document, LayerData, Pixel, Pixels, for_each_row, mul_u8, try_vec_filled,
    try_vec_with_capacity,
};

use super::selection::{Bounds, Point, Selection, Shape, bounds_size};
use super::{
    bucket_edges,
    floating::Image,
    geometry::{self, Affine, Area, Resampling},
    paint,
    render_settings::AaMode,
    soft_cut, stroke_raster,
    tolerance::{self, AlphaMatchMode, FillPattern, StrokeBlend},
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

const TILE_SHIFT: u32 = 6;
const TILE_SIDE: usize = 64;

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
            | Edit::LayerMergedDown { .. } => self.all = true,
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

/// A copy of the pixels of `rect` in a layer `stride` pixels wide.
fn copy_rect(pixels: &[Pixel], stride: u32, (min, max): Bounds) -> io::Result<Vec<Pixel>> {
    let (width, height) = bounds_size((min, max));
    let mut copy = try_vec_with_capacity(width as usize * height as usize)?;
    for y in min.1..=max.1 {
        let start = y as usize * stride as usize + min.0 as usize;
        copy.extend_from_slice(&pixels[start..start + width as usize]);
    }
    Ok(copy)
}

enum Edit {
    Raster {
        label: &'static str,
        layer: usize,
        pixels: Vec<PixelChange>,
        selection: SelectionSwap,
    },
    /// Applying it exchanges `other` with that rectangle of the layer.
    RasterRect {
        label: &'static str,
        layer: usize,
        rect: Bounds,
        other: Vec<Pixel>,
        selection: SelectionSwap,
    },
    Selection {
        label: &'static str,
        before: Option<Selection>,
        after: Option<Selection>,
    },
    Document {
        label: &'static str,
        other: Document,
        other_layer: usize,
        other_selection: Option<Selection>,
    },
    LayerPixels {
        label: &'static str,
        layer: usize,
        other: Pixels,
        selection: SelectionSwap,
    },
    LayerInserted {
        label: &'static str,
        index: usize,
        data: Option<LayerData>,
        prev_selected: usize,
        prev_selection: Option<Selection>,
    },
    LayerRemoved {
        label: &'static str,
        index: usize,
        data: Option<LayerData>,
        prev_selected: usize,
    },
    LayerMoved {
        label: &'static str,
        from: usize,
        to: usize,
        prev_selected: usize,
    },
    LayerMergedDown {
        top_index: usize,
        top: Option<LayerData>,
        bottom_before: Option<LayerData>,
        prev_selected: usize,
    },
    LayerMetadata {
        label: &'static str,
        layer: usize,
        before: LayerMeta,
        after: LayerMeta,
    },
    /// A paste into an empty layer, which gives it the Merge mode.
    PastedMerge {
        layer: usize,
        other: Pixels,
        blend: BlendMode,
        selection: SelectionSwap,
    },
    /// A paste that restores a cut, with what it adds to the hidden layer of
    /// edges under the layer cut from, if there was room for it.
    Restored {
        paste: Box<Edit>,
        edge: Option<EdgeChange>,
        /// The cut it restores, which no other paste then does.
        cut: u64,
    },
}

/// How a paste changes the layer of edges.
enum EdgeChange {
    /// It adds the layer.
    Added {
        index: usize,
        data: Option<LayerData>,
    },
    /// It adds to the layer there is; applying this exchanges its pixels.
    Updated { index: usize, other: Pixels },
}

/// A paste at the place of a cut: the piece restores the picture when it is
/// committed without being moved.
struct Restoring {
    /// The state of the layer pasted into.
    stamp: u64,
    /// The state of the layer cut from.
    cut: u64,
    /// The states of all layers when the paste began: after any change, the
    /// conditions it was prepared under may no longer hold.
    layers: Vec<u64>,
    origin: Point,
    size: Point,
    /// Into the layer cut from, whose pixels are summed; otherwise into an empty
    /// layer, which takes the Merge mode.
    same_layer: bool,
}

impl Edit {
    fn label(&self) -> &str {
        match self {
            Self::Raster { label, .. }
            | Self::RasterRect { label, .. }
            | Self::Selection { label, .. }
            | Self::Document { label, .. }
            | Self::LayerPixels { label, .. }
            | Self::LayerInserted { label, .. }
            | Self::LayerRemoved { label, .. }
            | Self::LayerMoved { label, .. }
            | Self::LayerMetadata { label, .. } => label,
            Self::LayerMergedDown { .. } => "merge-layer-down",
            Self::PastedMerge { .. } => "paste",
            Self::Restored { paste, .. } => paste.label(),
        }
    }

    fn approx_bytes(&self) -> usize {
        match self {
            Self::Raster { pixels, .. } => pixels.len() * mem::size_of::<PixelChange>() + 64,
            Self::RasterRect { other, .. } => other.len() * mem::size_of::<Pixel>() + 128,
            Self::Selection { .. } => 256,
            Self::Document { other, .. } => {
                let (w, h) = other.dimensions();
                w as usize * h as usize * 4 * other.layer_count() + 256
            }
            Self::LayerPixels { other, .. } | Self::PastedMerge { other, .. } => {
                other.len() * mem::size_of::<Pixel>() + 128
            }
            Self::LayerInserted { data, .. } | Self::LayerRemoved { data, .. } => {
                data.as_ref().map_or(0, |d| d.pixels.len() * 4) + 128
            }
            Self::LayerMoved { .. } | Self::LayerMetadata { .. } => 128,
            Self::Restored { paste, edge, .. } => {
                paste.approx_bytes()
                    + match edge {
                        Some(EdgeChange::Added { data, .. }) => {
                            data.as_ref().map_or(0, |d| d.pixels.len() * 4)
                        }
                        Some(EdgeChange::Updated { other, .. }) => other.len() * 4,
                        None => 0,
                    }
            }
            Self::LayerMergedDown {
                top, bottom_before, ..
            } => {
                top.as_ref().map_or(0, |d| d.pixels.len() * 4)
                    + bottom_before.as_ref().map_or(0, |d| d.pixels.len() * 4)
                    + 128
            }
        }
    }

    /// The selection this edit replaced, if it changes the selection. Valid
    /// once the edit has been applied.
    fn replaced_selection(&self) -> Option<Option<&Selection>> {
        match self {
            Self::Raster { selection, .. }
            | Self::RasterRect { selection, .. }
            | Self::LayerPixels { selection, .. }
            | Self::PastedMerge { selection, .. } => selection.as_ref().map(Option::as_ref),
            Self::Selection { before, .. } => Some(before.as_ref()),
            Self::Document {
                other_selection, ..
            } => Some(other_selection.as_ref()),
            Self::LayerInserted { prev_selection, .. } => Some(prev_selection.as_ref()),
            Self::Restored { paste, .. } => paste.replaced_selection(),
            Self::LayerRemoved { .. }
            | Self::LayerMoved { .. }
            | Self::LayerMergedDown { .. }
            | Self::LayerMetadata { .. } => None,
        }
    }

    fn touches_pixels(&self) -> bool {
        !matches!(self, Self::Selection { .. })
    }

    fn apply(&mut self, editor: &mut Editor, redo: bool) -> io::Result<()> {
        let document = &mut editor.document;
        match self {
            Self::Restored { paste, edge, cut } => {
                if redo {
                    let added_layers = usize::from(matches!(**paste, Self::LayerInserted { .. }))
                        + usize::from(matches!(edge, Some(EdgeChange::Added { .. })));
                    if added_layers > 0 {
                        editor.document.check_room_for_layers(added_layers)?;
                    }
                    paste.apply(editor, true)?;
                    match edge {
                        Some(EdgeChange::Added { index, data }) => {
                            let layer = data.take().expect("edge layer data");
                            if let Err(error) = editor.document.insert_layer_data(*index, layer) {
                                paste.apply(editor, false)?;
                                return Err(error);
                            }
                            // The layer pasted into is above the edge.
                            editor.selected += 1;
                        }
                        Some(EdgeChange::Updated { index, other }) => {
                            editor.document.swap_layer_pixels(*index, other)?;
                            editor.document.mark_cut_edge(*index)?;
                        }
                        None => {}
                    }
                    editor.restored.insert(*cut);
                } else {
                    match edge {
                        Some(EdgeChange::Added { index, data }) => {
                            *data = Some(editor.document.remove_layer(*index)?);
                            editor.selected = editor.selected.saturating_sub(1);
                        }
                        Some(EdgeChange::Updated { index, other }) => {
                            editor.document.swap_layer_pixels(*index, other)?;
                            editor.document.mark_cut_edge(*index)?;
                        }
                        None => {}
                    }
                    paste.apply(editor, false)?;
                    editor.restored.remove(cut);
                }
                editor.mark_full_refresh();
            }
            Self::PastedMerge {
                layer,
                other,
                blend,
                selection,
            } => {
                let mut meta = document
                    .layer_meta(*layer)
                    .ok_or_else(|| failed(MISSING_ACTIVE_LAYER))?;
                mem::swap(&mut meta.blend, blend);
                document.set_layer_blend_mode(*layer, meta.blend)?;
                document.swap_layer_pixels(*layer, other)?;
                editor.mark_full_refresh();
                editor.selected = *layer;
                editor.swap_selection(selection);
            }
            Self::Raster {
                layer,
                pixels,
                selection,
                ..
            } => {
                for &((x, y), before, after) in pixels.iter() {
                    editor
                        .document
                        .set_pixel(*layer, x, y, if redo { after } else { before })?;
                    editor.mark_dirty_point((x, y));
                }
                editor.selected = *layer;
                editor.swap_selection(selection);
            }
            Self::RasterRect {
                layer,
                rect,
                other,
                selection,
                ..
            } => {
                document.swap_layer_region(*layer, rect.0, rect.1, other)?;
                editor.mark_dirty_point(rect.0);
                editor.mark_dirty_point(rect.1);
                editor.selected = *layer;
                editor.swap_selection(selection);
            }
            Self::Selection { before, after, .. } => {
                editor.selection = if redo { after.clone() } else { before.clone() };
            }
            Self::Document {
                other,
                other_layer,
                other_selection,
                ..
            } => {
                mem::swap(document, other);
                mem::swap(&mut editor.selected, other_layer);
                mem::swap(&mut editor.selection, other_selection);
                editor.mark_full_refresh();
            }
            Self::LayerPixels {
                layer,
                other,
                selection,
                ..
            } => {
                document.swap_layer_pixels(*layer, other)?;
                editor.selected = *layer;
                editor.swap_selection(selection);
                editor.mark_full_refresh();
            }
            Self::LayerInserted {
                index,
                data,
                prev_selected,
                prev_selection,
                ..
            } => {
                if redo {
                    document.check_room_for_layers(1)?;
                    let layer_data = data.take().expect("inserted layer data");
                    document.insert_layer_data(*index, layer_data)?;
                    editor.selected = *index;
                } else {
                    *data = Some(document.remove_layer(*index)?);
                    editor.selected = (*prev_selected).min(document.layer_count() - 1);
                }
                mem::swap(&mut editor.selection, prev_selection);
                editor.mark_full_refresh();
            }
            Self::LayerRemoved {
                index,
                data,
                prev_selected,
                ..
            } => {
                if redo {
                    *data = Some(document.remove_layer(*index)?);
                    editor.selected = (*index).min(document.layer_count() - 1);
                } else {
                    document.check_room_for_layers(1)?;
                    let layer_data = data.take().expect("removed layer data");
                    document.insert_layer_data(*index, layer_data)?;
                    editor.selected = *prev_selected;
                }
                editor.mark_full_refresh();
            }
            Self::LayerMoved {
                from,
                to,
                prev_selected,
                ..
            } => {
                if redo {
                    document.move_layer(*from, *to)?;
                    editor.selected = *to;
                } else {
                    document.move_layer(*to, *from)?;
                    editor.selected = *prev_selected;
                }
                editor.mark_full_refresh();
            }
            Self::LayerMergedDown {
                top_index,
                top,
                bottom_before,
                prev_selected,
            } => {
                if redo {
                    let (removed_top, prev_bottom) = document.merge_layer_down(*top_index)?;
                    *top = Some(removed_top);
                    *bottom_before = Some(prev_bottom);
                    editor.selected = *top_index - 1;
                } else {
                    document.check_room_for_layers(1)?;
                    let prev_bottom = bottom_before.take().expect("previous bottom layer");
                    let removed_top = top.take().expect("merged top layer");
                    document.replace_layer_data(*top_index - 1, prev_bottom)?;
                    document.insert_layer_data(*top_index, removed_top)?;
                    editor.selected = *prev_selected;
                }
                editor.mark_full_refresh();
            }
            Self::LayerMetadata {
                layer,
                before,
                after,
                ..
            } => {
                let target = if redo { after } else { before };
                document.set_layer_name(*layer, target.name.as_str())?;
                document.set_layer_properties(
                    *layer,
                    LayerProps {
                        visible: target.visible,
                        opacity: target.opacity,
                    },
                )?;
                document.set_layer_blend_mode(*layer, target.blend)?;
                editor.selected = *layer;
                editor.mark_full_refresh();
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub enum StrokeSpec {
    Paint {
        primary: Pixel,
        secondary: Pixel,
        pattern: FillPattern,
        blend: StrokeBlend,
        hardness: u8,
        spacing: u8,
        is_eraser: bool,
    },
    Recolor {
        target: Pixel,
        replacement: Pixel,
        tolerance_pct: u8,
        alpha_mode: AlphaMatchMode,
        hardness: u8,
        spacing: u8,
    },
    /// Copies the layer as it was when the stroke started.
    Clone {
        /// From the painted pixel to the copied one.
        offset: (i64, i64),
        blend: StrokeBlend,
        hardness: u8,
        spacing: u8,
    },
}

impl StrokeSpec {
    fn label(&self) -> &'static str {
        match self {
            Self::Paint {
                is_eraser: true, ..
            } => "eraser",
            Self::Paint { .. } => "brush",
            Self::Recolor { .. } => "recolor",
            Self::Clone { .. } => "clone-stamp",
        }
    }

    fn hardness(&self) -> u8 {
        match self {
            Self::Paint { hardness, .. }
            | Self::Recolor { hardness, .. }
            | Self::Clone { hardness, .. } => *hardness,
        }
    }

    fn spacing(&self) -> u8 {
        match self {
            Self::Paint { spacing, .. }
            | Self::Recolor { spacing, .. }
            | Self::Clone { spacing, .. } => *spacing,
        }
    }

    /// The pixel that Clone Stamp copies onto `point`, if the canvas has it.
    fn source_of(&self, (x, y): Point, canvas: Point) -> Option<Point> {
        let Self::Clone { offset, .. } = self else {
            return None;
        };
        let within =
            |value: i64, limit: u32| u32::try_from(value).ok().filter(|&value| value < limit);
        Some((
            within(i64::from(x) + offset.0, canvas.0)?,
            within(i64::from(y) + offset.1, canvas.1)?,
        ))
    }

    /// The new value of a pixel that was `before` when the stroke started.
    /// `source` is the original value of the pixel Clone Stamp copies.
    fn apply_pixel(
        &self,
        (x, y): Point,
        before: Pixel,
        stroke_alpha: u8,
        sel_cov: u8,
        source: Option<Pixel>,
    ) -> Pixel {
        let eff = mul_u8(stroke_alpha, sel_cov);
        if eff == 0 {
            return before;
        }
        match self {
            Self::Paint {
                primary,
                secondary,
                pattern,
                blend,
                is_eraser,
                ..
            } => {
                if *is_eraser {
                    stroke_raster::apply_u8(Pixel::default(), before, eff)
                } else {
                    let fg = pattern.sample(x, y, *primary, *secondary);
                    tolerance::blend_covered(fg, before, eff, *blend)
                }
            }
            Self::Recolor {
                target,
                replacement,
                tolerance_pct,
                alpha_mode,
                ..
            } => {
                let Some(recolored) = tolerance::recolor_pixel(
                    before,
                    *target,
                    *replacement,
                    *tolerance_pct,
                    *alpha_mode,
                ) else {
                    return before;
                };
                tolerance::blend_covered(recolored, before, eff, StrokeBlend::Overwrite)
            }
            Self::Clone { blend, .. } => source.map_or(before, |fg| {
                tolerance::blend_covered(fg, before, eff, *blend)
            }),
        }
    }
}

struct StrokeTile {
    entries: Box<[(Pixel, u16, u8, u8); TILE_SIDE * TILE_SIDE]>,
    touched: Vec<Point>,
}

impl StrokeTile {
    fn new() -> Self {
        Self {
            entries: vec![(Pixel::default(), 0, 0, 255); TILE_SIDE * TILE_SIDE]
                .into_boxed_slice()
                .try_into()
                .expect("tamanho fixo de tile"),
            touched: Vec::new(),
        }
    }

    fn slot(point: Point) -> usize {
        (point.1 as usize & (TILE_SIDE - 1)) * TILE_SIDE + (point.0 as usize & (TILE_SIDE - 1))
    }
}

struct Stroke {
    layer: usize,
    tiles: HashMap<(u16, u16), StrokeTile>,
    spec: StrokeSpec,
    size: u32,
    aa_mode: AaMode,
    carry: f64,
    last: Option<Point>,
}

impl Stroke {
    fn is_empty(&self) -> bool {
        self.tiles.values().all(|tile| tile.touched.is_empty())
    }

    fn get(&self, point: Point) -> Option<(Pixel, u16, u8, u8)> {
        let key = (
            (point.0 >> TILE_SHIFT) as u16,
            (point.1 >> TILE_SHIFT) as u16,
        );
        let entry = self.tiles.get(&key)?.entries[StrokeTile::slot(point)];
        (entry.1 != 0 || entry.2 != 0).then_some(entry)
    }

    fn insert(&mut self, point: Point, before: Pixel, mask: u16, alpha: u8, sel_cov: u8) {
        let key = (
            (point.0 >> TILE_SHIFT) as u16,
            (point.1 >> TILE_SHIFT) as u16,
        );
        let tile = self.tiles.entry(key).or_insert_with(StrokeTile::new);
        let slot = StrokeTile::slot(point);
        if tile.entries[slot].1 == 0 && tile.entries[slot].2 == 0 {
            tile.touched.push(point);
        }
        tile.entries[slot] = (before, mask, alpha, sel_cov);
    }

    /// The pixels the stroke changed, given the layer as it painted it.
    fn into_changes(self, layer: &[Pixel], width: u32) -> Vec<PixelChange> {
        let mut pixels = Vec::new();
        for tile in self.tiles.into_values() {
            for point in tile.touched {
                let before = tile.entries[StrokeTile::slot(point)].0;
                let after = layer[point.1 as usize * width as usize + point.0 as usize];
                if before != after {
                    pixels.push((point, before, after));
                }
            }
        }
        pixels
    }
}

struct HistoryEntry {
    edit: Edit,
    before: u64,
    after: u64,
    mask_bytes: usize,
    bytes: usize,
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
    redo: Vec<HistoryEntry>,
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
            redo: Vec::new(),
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

    pub fn history(&self) -> impl DoubleEndedIterator<Item = &str> + ExactSizeIterator {
        self.undo.iter().map(|entry| entry.edit.label())
    }

    pub fn redo_history(&self) -> impl DoubleEndedIterator<Item = &str> + ExactSizeIterator {
        self.redo.iter().map(|entry| entry.edit.label())
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn undo_bytes(&self) -> usize {
        self.undo_bytes
    }

    /// Bytes accounted for the whole history, undone entries included.
    pub fn history_bytes(&self) -> usize {
        self.undo_bytes + self.redo.iter().map(|entry| entry.bytes).sum::<usize>()
    }

    /// Forgets the oldest entry, keeping at least one, and returns the bytes it
    /// accounted for.
    pub fn drop_oldest_entry(&mut self) -> Option<usize> {
        if self.undo.len() <= 1 {
            return None;
        }
        let dropped = self.undo.pop_front()?;
        self.undo_bytes -= dropped.bytes;
        Some(dropped.bytes)
    }

    /// Bytes accounted for the newest undo entry.
    #[cfg(any(test, feature = "test-support"))]
    pub fn last_undo_entry_bytes(&self) -> Option<usize> {
        self.undo.back().map(|entry| entry.bytes)
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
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

    pub fn set_layer_meta(&mut self, layer: usize, meta: LayerMeta) -> io::Result<()> {
        self.document.set_layer_name(layer, meta.name)?;
        self.document.set_layer_properties(
            layer,
            LayerProps {
                visible: meta.visible,
                opacity: meta.opacity,
            },
        )?;
        self.document.set_layer_blend_mode(layer, meta.blend)?;
        self.mark_full_refresh();
        Ok(())
    }

    pub fn record_layer_meta(&mut self, layer: usize, before: LayerMeta, label: &'static str) {
        let Some(after) = self.document.layer_meta(layer) else {
            return;
        };
        if before != after {
            self.record(Edit::LayerMetadata {
                label,
                layer,
                before,
                after,
            });
        }
    }

    fn record_inserted_layer(
        &mut self,
        label: &'static str,
        index: usize,
        prev_selected: usize,
        prev_selection: Option<Selection>,
    ) {
        self.selected = index;
        self.mark_full_refresh();
        self.record(Edit::LayerInserted {
            label,
            index,
            data: None,
            prev_selected,
            prev_selection,
        });
    }

    fn swap_selection(&mut self, swap: &mut SelectionSwap) {
        if let Some(other) = swap {
            mem::swap(&mut self.selection, other);
        }
    }

    /// Applies and records new pixel values for the active layer, optionally
    /// replacing the selection too.
    fn commit_changes(
        &mut self,
        changes: Vec<PixelChange>,
        label: &'static str,
    ) -> io::Result<bool> {
        let Some(rect) = bounds_of(changes.iter().map(|change| change.0)) else {
            return Ok(false);
        };
        let size = self.document.dimensions();
        let layer = self.selected;
        let edit = match Storage::for_change(changes.len(), rect, size) {
            Storage::Sparse => Edit::Raster {
                label,
                layer,
                pixels: changes,
                selection: None,
            },
            storage => {
                let area = match storage {
                    Storage::Rect => rect,
                    _ => ((0, 0), (size.0 - 1, size.1 - 1)),
                };
                let source = self
                    .document
                    .layer_pixels(layer)
                    .ok_or_else(|| failed(MISSING_ACTIVE_LAYER))?;
                let mut other = copy_rect(source, size.0, area)?;
                let width = bounds_size(area).0;
                for ((x, y), _, after) in changes {
                    other[((y - area.0.1) * width + (x - area.0.0)) as usize] = after;
                }
                match storage {
                    Storage::Rect => Edit::RasterRect {
                        label,
                        layer,
                        rect,
                        other,
                        selection: None,
                    },
                    _ => Edit::LayerPixels {
                        label,
                        layer,
                        other: other.into(),
                        selection: None,
                    },
                }
            }
        };
        self.apply_and_record(edit)?;
        Ok(true)
    }

    /// Replaces the active layer's pixels, keeping in the history only what the
    /// change needs. Records an entry even if nothing differs.
    fn commit_buffer(
        &mut self,
        after: Vec<Pixel>,
        selection: SelectionSwap,
        label: &'static str,
    ) -> io::Result<()> {
        self.finish_stroke();
        let size = self.document.dimensions();
        let layer = self.selected;
        let source = self
            .document
            .layer_pixels(layer)
            .ok_or_else(|| failed(MISSING_ACTIVE_LAYER))?;
        if after.len() != source.len() {
            return Err(invalid_input(INVALID_PREVIEW_SIZE));
        }
        let (changed, rect) = difference(source, &after, size.0);
        let storage = rect.map_or(Storage::Sparse, |rect| {
            Storage::for_change(changed, rect, size)
        });
        let edit = match (storage, rect) {
            (Storage::Rect, Some(rect)) => Edit::RasterRect {
                label,
                layer,
                rect,
                other: copy_rect(&after, size.0, rect)?,
                selection,
            },
            (Storage::Layer, _) => Edit::LayerPixels {
                label,
                layer,
                other: after.into(),
                selection,
            },
            _ => {
                let mut pixels = try_vec_with_capacity(changed)?;
                if let Some((min, max)) = rect {
                    for y in min.1..=max.1 {
                        let row = y as usize * size.0 as usize;
                        for x in min.0..=max.0 {
                            let index = row + x as usize;
                            if source[index] != after[index] {
                                pixels.push(((x, y), source[index], after[index]));
                            }
                        }
                    }
                }
                Edit::Raster {
                    label,
                    layer,
                    pixels,
                    selection,
                }
            }
        };
        self.apply_and_record(edit)
    }

    fn apply_and_record(&mut self, mut edit: Edit) -> io::Result<()> {
        edit.apply(self, true)?;
        self.record(edit);
        Ok(())
    }

    /// The pixels of the selected layer.
    pub fn active_pixels(&self) -> io::Result<&[Pixel]> {
        self.document
            .layer_pixels(self.selected)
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

    pub fn add_layer(&mut self) -> io::Result<()> {
        self.insert_blank_layer(self.document.layer_count())
    }

    pub fn insert_blank_layer(&mut self, index: usize) -> io::Result<()> {
        self.finish_stroke();
        let name = (self.names.numbered)(self.document.layer_count() + 1);
        self.document.insert_blank_layer(index, name)?;
        let prev_selected = self.selected;
        self.record_inserted_layer("add-layer", index, prev_selected, self.selection.clone());
        Ok(())
    }

    pub fn delete_layer(&mut self, index: usize) -> io::Result<()> {
        self.finish_stroke();
        let prev_selected = self.selected;
        let removed = self.document.remove_layer(index)?;
        self.selected = index.min(self.document.layer_count() - 1);
        self.mark_full_refresh();
        self.record(Edit::LayerRemoved {
            label: "delete-layer",
            index,
            data: Some(removed),
            prev_selected,
        });
        Ok(())
    }

    pub fn duplicate_layer(&mut self, index: usize) -> io::Result<()> {
        self.finish_stroke();
        let prev_selected = self.selected;
        let target = self
            .document
            .duplicate_layer_with_name(index, |name| (self.names.copy)(name))?;
        self.record_inserted_layer(
            "duplicate-layer",
            target,
            prev_selected,
            self.selection.clone(),
        );
        Ok(())
    }

    pub fn merge_layer_down(&mut self, index: usize) -> io::Result<()> {
        self.finish_stroke();
        let prev_selected = self.selected;
        let (top, bottom_before) = self.document.merge_layer_down(index)?;
        self.selected = index - 1;
        self.mark_full_refresh();
        self.record(Edit::LayerMergedDown {
            top_index: index,
            top: Some(top),
            bottom_before: Some(bottom_before),
            prev_selected,
        });
        Ok(())
    }

    pub fn move_layer(&mut self, from: usize, to: usize, label: &'static str) -> io::Result<()> {
        if from == to {
            return Ok(());
        }
        self.finish_stroke();
        let prev_selected = self.selected;
        self.document.move_layer(from, to)?;
        self.selected = to;
        self.mark_full_refresh();
        self.record(Edit::LayerMoved {
            label,
            from,
            to,
            prev_selected,
        });
        Ok(())
    }

    pub fn import_document_layers(&mut self, imported: Document) -> io::Result<()> {
        self.finish_stroke();
        let cur = self.document.dimensions();
        let imp = imported.dimensions();
        let target_size = (cur.0.max(imp.0), cur.1.max(imp.1));
        if imported.layer_count() == 1 && target_size == cur {
            let mut data = imported.clone_layer_data(0)?;
            if imp != cur {
                data.pixels = blit_onto_blank(&data.pixels, imp, cur, (0, 0))?.into();
            }
            let index = self.document.layer_count();
            let prev_selected = self.selected;
            self.document.insert_layer_data(index, data)?;
            self.record_inserted_layer(
                "import-layer",
                index,
                prev_selected,
                self.selection.clone(),
            );
            return Ok(());
        }

        let mut next = if target_size == cur {
            self.document.remap(cur.0, cur.1, |src, x, y| {
                geometry::pixel(src, cur, i64::from(x), i64::from(y))
            })?
        } else {
            geometry::canvas_size(&self.document, target_size, (0, 0))?
        };
        for idx in 0..imported.layer_count() {
            let mut data = imported.clone_layer_data(idx)?;
            if imp != target_size {
                data.pixels = blit_onto_blank(&data.pixels, imp, target_size, (0, 0))?.into();
            }
            next.insert_layer_data(next.layer_count(), data)?;
        }
        let target_layer = next.layer_count() - 1;
        self.replace_geometry(next, target_layer, "import-layer")
    }

    pub fn select_first_layer(&mut self) {
        self.selected = self.document.layer_count() - 1;
    }

    pub fn select_last_layer(&mut self) {
        self.selected = 0;
    }

    pub fn select_prev_layer(&mut self) {
        if self.selected + 1 < self.document.layer_count() {
            self.selected += 1;
        }
    }

    pub fn select_next_layer(&mut self) {
        if self.selected > 0 {
            self.selected -= 1;
        }
    }

    pub fn set_properties(&mut self, layer: usize, properties: LayerProps) -> io::Result<()> {
        self.document.set_layer_properties(layer, properties)?;
        self.mark_full_refresh();
        Ok(())
    }

    pub fn record_properties(&mut self, layer: usize, before: LayerProps) {
        let Some(after) = self.document.layer_meta(layer) else {
            return;
        };
        let prev = LayerMeta {
            name: after.name.clone(),
            visible: before.visible,
            opacity: before.opacity,
            blend: after.blend,
        };
        let label = if prev.visible != after.visible {
            "visibility"
        } else {
            "opacity"
        };
        self.record_layer_meta(layer, prev, label);
    }

    pub fn set_selection(&mut self, selection: Option<Selection>, label: &'static str) {
        self.finish_stroke();
        let size = self.document.dimensions();
        let selection = selection.filter(|s| s.bounds(size).is_some());
        if self.selection != selection {
            let before = mem::replace(&mut self.selection, selection.clone());
            self.record(Edit::Selection {
                label,
                before,
                after: selection,
            });
        }
    }

    pub fn select_all(&mut self) {
        let (width, height) = self.document.dimensions();
        self.set_selection(
            Some(Selection::new(
                Shape::Rectangle,
                (0, 0),
                (width - 1, height - 1),
            )),
            "select-all",
        );
    }

    pub fn invert_selection(&mut self) {
        let Some(mut selection) = self.selection.clone() else {
            self.select_all();
            return;
        };
        selection.inverted = !selection.inverted;
        self.set_selection(Some(selection), "invert-selection");
    }

    pub fn fill_selection(&mut self, color: Pixel, label: &'static str) -> io::Result<bool> {
        self.edit_selection(color, label)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn bucket_fill(
        &mut self,
        seed: Point,
        primary: Pixel,
        secondary: Pixel,
        pattern: FillPattern,
        blend: StrokeBlend,
        tolerance_pct: u8,
        alpha_mode: AlphaMatchMode,
        contiguous: bool,
        sample_composite: bool,
        aa_mode: AaMode,
    ) -> io::Result<bool> {
        self.finish_stroke();
        let Some(target_layer) = self.document.pixel(self.selected, seed.0, seed.1) else {
            return Ok(false);
        };
        let selection = self.selection.as_ref();
        let coverage = |point| selection.map_or(255, |selection| selection.coverage_u8(point));
        if coverage(seed) == 0 {
            return Ok(false);
        }

        let size = self.document.dimensions();
        let sample_src = self.sample_buffer(sample_composite)?;
        let source = self.active_pixels()?;
        let index = |(x, y): Point| y as usize * size.0 as usize + x as usize;
        let sample_px = |point: Point| sample_src[index(point)];
        let target = if sample_composite {
            sample_px(seed)
        } else {
            target_layer
        };

        let mut pixels = try_vec_with_capacity(source.len())?;
        pixels.extend_from_slice(source);
        let mut changed = false;
        let matches = |point: Point| {
            coverage(point) != 0
                && tolerance::color_matches(target, sample_px(point), tolerance_pct, alpha_mode)
        };

        let paint_at = |point: Point, base: Pixel, mask: u8| {
            let fg = pattern.sample(point.0, point.1, primary, secondary);
            tolerance::blend_covered(fg, base, mask, blend)
        };

        if !contiguous {
            let any = AtomicBool::new(false);
            for_each_row(&mut pixels, size.0 as usize, |y, row| {
                // Written once a row: threads sharing the flag would slow
                // each other down.
                let mut painted = false;
                for (x, pixel) in (0..).zip(row) {
                    let point = (x, y as u32);
                    if matches(point) {
                        let before = source[index(point)];
                        let after = paint_at(point, before, coverage(point));
                        if after != before {
                            *pixel = after;
                            painted = true;
                        }
                    }
                }
                if painted {
                    any.store(true, Ordering::Relaxed);
                }
            });
            changed = any.into_inner();
        } else {
            Selection::visit_connected(size, seed, matches, |point| {
                let i = index(point);
                let after = paint_at(point, source[i], coverage(point));
                pixels[i] = after;
                changed |= after != source[i];

                for direction in bucket_edges::NEIGHBORS {
                    let Some(edge) = bucket_edges::offset(point, direction, size) else {
                        continue;
                    };
                    let edge_index = index(edge);
                    let mask = coverage(edge);
                    if mask == 0 || matches(edge) || source[edge_index] != pixels[edge_index] {
                        continue;
                    }
                    let local_bg = source[i];
                    if let Some(transition) =
                        bucket_edges::detect(edge, direction, size, local_bg, aa_mode, |p| {
                            source[index(p)]
                        })
                    {
                        let edge_fg = paint_at(edge, local_bg, mask);
                        let recolored = transition.over(edge_fg);
                        changed |= recolored != source[edge_index];
                        pixels[edge_index] = recolored;

                        if let Some(deeper) = bucket_edges::offset(edge, direction, size) {
                            let di = index(deeper);
                            let dmask = coverage(deeper);
                            if dmask != 0
                                && !matches(deeper)
                                && pixels[di] == source[di]
                                && let Some(deeper_edge) =
                                    transition.deeper(source[di], local_bg, aa_mode)
                            {
                                let deeper_fg = paint_at(deeper, local_bg, dmask);
                                let recolored = deeper_edge.over(deeper_fg);
                                changed |= recolored != source[di];
                                pixels[di] = recolored;
                            }
                        }
                    }
                }
            })?;
        }
        if changed {
            self.commit_buffer(pixels, None, "bucket")?;
        }
        Ok(changed)
    }

    pub fn commit_layer_preview(
        &mut self,
        after_pixels: Vec<Pixel>,
        label: &'static str,
    ) -> io::Result<bool> {
        self.finish_stroke();
        let source = self.active_pixels()?;
        if *after_pixels == *source {
            return Ok(false);
        }
        self.commit_buffer(after_pixels, None, label)?;
        Ok(true)
    }

    fn edit_selection(&mut self, color: Pixel, label: &'static str) -> io::Result<bool> {
        self.finish_stroke();
        let Some(selection) = &self.selection else {
            return Ok(false);
        };
        let size = self.document.dimensions();
        let bounds = if selection.inverted {
            Some(((0, 0), (size.0 - 1, size.1 - 1)))
        } else {
            selection.bounds(size)
        };
        let Some((min, max)) = bounds else {
            return Ok(false);
        };
        let mut pixels = Vec::new();
        for y in min.1..=max.1 {
            for x in min.0..=max.0 {
                let coverage = selection.coverage_u8((x, y));
                if coverage != 0
                    && let Some(previous) = self.document.pixel(self.selected, x, y)
                {
                    let after = if coverage == 255 {
                        color
                    } else {
                        stroke_raster::apply_u8(color, previous, coverage)
                    };
                    if previous != after {
                        pixels.try_reserve(1).map_err(io::Error::other)?;
                        pixels.push(((x, y), previous, after));
                    }
                }
            }
        }
        self.commit_changes(pixels, label)
    }

    pub fn replace_geometry(
        &mut self,
        document: Document,
        layer: usize,
        label: &'static str,
    ) -> io::Result<()> {
        self.finish_stroke();
        let mut edit = Edit::Document {
            label,
            other: document,
            other_layer: layer,
            other_selection: None,
        };
        edit.apply(self, true)?;
        self.record(edit);
        Ok(())
    }

    pub fn copy_image(&self, flattened: bool) -> io::Result<Image> {
        let size = self.document.dimensions();
        let (min, max) = match self.selection.as_ref() {
            Some(selection) => selection
                .bounds(size)
                .ok_or_else(|| failed(EMPTY_SELECTION))?,
            None => ((0, 0), (size.0 - 1, size.1 - 1)),
        };
        let source = self.sample_buffer(flattened)?;
        let copied_size = bounds_size((min, max));
        let mut pixels = try_vec_with_capacity(copied_size.0 as usize * copied_size.1 as usize)?;
        for y in min.1..=max.1 {
            for x in min.0..=max.0 {
                let px = match self.selection.as_ref() {
                    Some(sel) => sel.mask_pixel(&source, size, (x, y)),
                    None => geometry::pixel(&source, size, i64::from(x), i64::from(y)),
                };
                pixels.push(px);
            }
        }
        Ok(Image {
            size: copied_size,
            origin: min,
            pixels,
        })
    }

    pub fn cut_image(&mut self) -> io::Result<bool> {
        if self.selection.is_some() {
            self.edit_selection(Pixel::default(), "cut")
        } else {
            let size = self.document.dimensions();
            let pixels = try_vec_filled(size.0 as usize * size.1 as usize, Pixel::default())?;
            self.commit_buffer(pixels, None, "cut").map(|()| true)
        }
    }

    /// Whether the selection covers some pixels in part, so that cutting it
    /// leaves part of them behind.
    pub fn has_soft_selection(&self) -> bool {
        let size = self.document.dimensions();
        self.selection
            .as_ref()
            .is_some_and(|selection| soft_cut::is_soft(selection, size))
    }

    /// Adds `image` as a new layer on top. With `cut`, the state of the layer it
    /// was cut from in part, the new layer takes the Merge mode where that
    /// restores the picture; returns whether it did.
    pub fn paste_cut_into_new_layer(&mut self, image: Image, cut: Option<u64>) -> io::Result<bool> {
        let size = self.document.dimensions();
        let top = self.document.layer_count();
        let cut = cut.filter(|stamp| !self.restored.contains(stamp));
        let source = cut
            .filter(|&stamp| {
                image.clamped_origin(size) == image.origin
                    && soft_cut::merges_at(&self.document, stamp, &image, top)
            })
            .and_then(|stamp| soft_cut::source(&self.document, stamp));
        self.insert_pasted_layer(image, source.zip(cut))?;
        Ok(source.is_some())
    }

    /// Adds `image` as a new top layer, expanding the canvas top-left anchored
    /// to `(max(cur.w, img.w), max(cur.h, img.h))` as one history entry when
    /// `expand_canvas` is true and the image exceeds the canvas.
    pub fn paste_cut_into_new_layer_expanding(
        &mut self,
        image: Image,
        cut: Option<u64>,
        expand_canvas: bool,
    ) -> io::Result<bool> {
        let cur = self.document.dimensions();
        let target = (cur.0.max(image.size.0), cur.1.max(image.size.1));
        if !expand_canvas || target == cur {
            return self.paste_cut_into_new_layer(image, cut);
        }
        self.finish_stroke();
        self.edge_missed = false;
        let mut next = geometry::canvas_size(&self.document, target, (0, 0))?;
        let mut pixels = blit_onto_blank(&image.pixels, image.size, target, (0, 0))?.into();
        let name = (self.names.numbered)(next.layer_count() + 1);
        let index = next.add_layer(name)?;
        next.swap_layer_pixels(index, &mut pixels)?;
        self.replace_geometry(next, index, "paste-new-layer")?;
        Ok(false)
    }

    pub fn paste_into_new_layer(&mut self, image: Image) -> io::Result<()> {
        self.insert_pasted_layer(image, None)
    }

    /// Prepares the paste of `image`, cut in part from the layer in the state
    /// `cut`, to restore the picture if it is committed where it was cut.
    pub fn restore_cut(&mut self, image: &Image, cut: Option<u64>) {
        self.finish_stroke();
        let layer = self.selected;
        let current = self.document.layer_revision(layer);
        let layers = self.layer_states();
        let cut = cut.filter(|stamp| !self.restored.contains(stamp));
        self.restoring = cut.and_then(|stamp| {
            let same_layer = current == Some(stamp);
            let empty = || {
                self.document
                    .layer_pixels(layer)
                    .is_some_and(|pixels| pixels.iter().all(|pixel| pixel.0[3] == 0))
            };
            let restores =
                same_layer || empty() && soft_cut::merges_at(&self.document, stamp, image, layer);
            current.filter(|_| restores).map(|current| Restoring {
                stamp: current,
                cut: stamp,
                layers,
                origin: image.origin,
                size: image.size,
                same_layer,
            })
        });
    }

    fn layer_states(&self) -> Vec<u64> {
        (0..self.document.layer_count())
            .filter_map(|layer| self.document.layer_revision(layer))
            .collect()
    }

    /// The paste in progress, if `floating` stands where it restores the cut.
    fn restores(&self, floating: &Image, transform: Affine) -> Option<&Restoring> {
        self.restoring.as_ref().filter(|restoring| {
            transform.is_identity()
                && restoring.origin == floating.origin
                && restoring.size == floating.size
                && self.document.layer_revision(self.selected) == Some(restoring.stamp)
                && restoring.layers == self.layer_states()
        })
    }

    /// The mode the active layer takes if `floating` is committed with
    /// `transform`, when it differs from its own.
    pub fn floating_blend(&self, floating: &Image, transform: Affine) -> Option<BlendMode> {
        self.restores(floating, transform)
            .filter(|restoring| !restoring.same_layer)
            .map(|_| BlendMode::Merge)
    }

    /// Whether the last paste that restored a cut found no room for the layer of
    /// its edge; asking forgets it.
    pub fn take_edge_missed(&mut self) -> bool {
        mem::take(&mut self.edge_missed)
    }

    /// The change that keeps the edge of `image`, cut from `source`: in the layer
    /// of edges under it, or in a new one if there is room for it besides
    /// `others` layers to be added.
    fn edge_change(
        &mut self,
        source: usize,
        image: &Image,
        others: usize,
    ) -> io::Result<Option<EdgeChange>> {
        let existing = soft_cut::edge_under(&self.document, source);
        if existing.is_none() && !self.document.has_room_for_layers(others + 1) {
            self.edge_missed = true;
            return Ok(None);
        }
        let size = self.document.dimensions();
        let mut pixels = match existing.and_then(|index| self.document.layer_pixels(index)) {
            Some(held) => {
                let mut pixels = try_vec_with_capacity(held.len())?;
                pixels.extend_from_slice(held);
                pixels
            }
            None => try_vec_filled(size.0 as usize * size.1 as usize, Pixel::default())?,
        };
        soft_cut::add_to_edge(&mut pixels, &self.document, source, image);
        Ok(Some(match existing {
            Some(index) => EdgeChange::Updated {
                index,
                other: pixels.into(),
            },
            None => {
                let name = (self.names.cut_edge)();
                let data = soft_cut::edge_layer(&mut self.document, pixels, name)?;
                EdgeChange::Added {
                    index: source,
                    data: Some(data),
                }
            }
        }))
    }

    /// With `cut_from`, the layer that `image` restores, the new layer takes the
    /// Merge mode, and a hidden layer keeps the edges of the cuts under that one.
    fn insert_pasted_layer(
        &mut self,
        image: Image,
        cut_from: Option<(usize, u64)>,
    ) -> io::Result<()> {
        self.finish_stroke();
        self.edge_missed = false;
        let size = self.document.dimensions();
        let origin = image.clamped_origin(size);
        let mut pixels = blit_onto_blank(&image.pixels, image.size, size, origin)?.into();
        let edge = match cut_from {
            // Besides the piece.
            Some((source, _)) => self.edge_change(source, &image, 1)?,
            None => None,
        };
        // Numbered as the last of the layers there will be.
        let added = usize::from(matches!(edge, Some(EdgeChange::Added { .. })));
        let name = (self.names.numbered)(self.document.layer_count() + added + 1);
        let index = self.document.add_layer(name)?;
        self.document.swap_layer_pixels(index, &mut pixels)?;
        if cut_from.is_some() {
            self.document
                .set_layer_blend_mode(index, BlendMode::Merge)?;
        }
        if let Some((_, cut)) = cut_from {
            // Taken out again, for the history to add both layers together.
            let piece = self.document.remove_layer(index)?;
            return self.apply_and_record(Edit::Restored {
                paste: Box::new(Edit::LayerInserted {
                    label: "paste-new-layer",
                    index,
                    data: Some(piece),
                    prev_selected: self.selected,
                    prev_selection: None,
                }),
                edge,
                cut,
            });
        }
        let prev_selected = self.selected;
        let prev_selection = self.selection.take();
        self.record_inserted_layer("paste-new-layer", index, prev_selected, prev_selection);
        Ok(())
    }

    pub fn orthogonal_layer(&mut self, operation: geometry::Orthogonal) -> io::Result<()> {
        let size = self.document.dimensions();
        if operation.size(size) != size {
            return Err(invalid_input(INVALID_PARAMETER));
        }
        let source = self.active_pixels()?;
        let mut pixels = try_vec_with_capacity(source.len())?;
        for y in 0..size.1 {
            for x in 0..size.0 {
                let (sx, sy) = operation.source(size, (x, y));
                pixels.push(geometry::pixel(source, size, i64::from(sx), i64::from(sy)));
            }
        }
        self.commit_buffer(pixels, None, operation.label_key())
    }

    pub fn transform_mask(&mut self, transform: Affine) -> io::Result<()> {
        let selection = self.transformed_mask(transform)?;
        self.set_selection(selection, "transform-selection");
        Ok(())
    }

    fn transformed_mask(&self, transform: Affine) -> io::Result<Option<Selection>> {
        let size = self.document.dimensions();
        let Some(selection) = self.selection.as_ref() else {
            return Ok(None);
        };
        let inverse = transform.prepared();
        let next = Selection::from_coverage(size, |(x, y)| {
            let (x, y) = inverse.inverse((f64::from(x) + 0.5, f64::from(y) + 0.5));
            if x >= 0.0 && y >= 0.0 && x < f64::from(size.0) && y < f64::from(size.1) {
                selection.coverage_u8((x as u32, y as u32))
            } else {
                0
            }
        })?;
        Ok(Some(next).filter(|selection| selection.bounds(size).is_some()))
    }

    /// Resamples the content of `at`, which is transparent outside `content`,
    /// onto the base of `under`, joined by its function, or onto transparency,
    /// inside `region`.
    fn resample_over(
        &self,
        transform: Affine,
        method: Resampling,
        content: Option<Area>,
        at: impl Fn(i64, i64) -> Pixel + Sync,
        under: Option<(impl Fn(u32, u32) -> Pixel + Sync, Join)>,
        (min, max): Bounds,
    ) -> io::Result<Vec<Pixel>> {
        let size = self.document.dimensions();
        let transform = transform.prepared();
        // Only these pixels can receive content.
        let reach = content.map(|content| transform.destination(content, size));
        let (width, height) = bounds_size((min, max));
        let mut out = try_vec_filled(width as usize * height as usize, Pixel::default())?;
        let untouched = |x: u32, y: u32| {
            under
                .as_ref()
                .map_or_else(Pixel::default, |(base_at, _)| base_at(x, y))
        };
        let end = max.0 + 1;
        for_each_row(&mut out, width as usize, |index, row| {
            let y = min.1 + index as u32;
            let columns = reach
                .as_ref()
                .filter(|reach| reach.y.contains(&y))
                .map_or(0..0, |reach| reach.x.clone());
            // The reachable columns inside the requested ones.
            let start = columns.start.clamp(min.0, end);
            let columns = start..columns.end.clamp(start, end);
            for (x, out) in (min.0..).zip(row) {
                if !columns.contains(&x) {
                    *out = untouched(x, y);
                    continue;
                }
                let fg = geometry::resample(&at, |pt| transform.inverse(pt), (x, y), method);
                *out = match &under {
                    None => fg,
                    Some((base_at, _)) if fg.0[3] == 0 => base_at(x, y),
                    Some((base_at, join)) => join(fg, base_at(x, y)),
                };
            }
        });
        Ok(out)
    }

    pub fn destination_bounds(&self, transform: Affine, area: Area) -> Option<Bounds> {
        let size = self.document.dimensions();
        let reach = transform.prepared().destination(area, size);
        (!reach.x.is_empty() && !reach.y.is_empty()).then(|| {
            (
                (reach.x.start, reach.y.start),
                (reach.x.end - 1, reach.y.end - 1),
            )
        })
    }

    pub fn transform_pixels(
        &self,
        transform: Affine,
        method: Resampling,
        use_selection: bool,
        clone_source: bool,
    ) -> io::Result<Vec<Pixel>> {
        let canvas = paint::whole(self.document.dimensions());
        self.transform_region(transform, method, use_selection, clone_source, canvas)
    }

    /// The part of [`Self::transform_pixels`] inside `region`.
    pub fn transform_region(
        &self,
        transform: Affine,
        method: Resampling,
        use_selection: bool,
        clone_source: bool,
        region: Bounds,
    ) -> io::Result<Vec<Pixel>> {
        let size = self.document.dimensions();
        let source = self.active_pixels()?;
        let selection = self.selection.as_ref().filter(|_| use_selection);
        let content = match selection {
            Some(selection) => selection
                .coverage_area(size)
                .map(|(min, max)| Area::new(min, (max.0 - min.0 + 1, max.1 - min.1 + 1))),
            None => Some(Area::new((0, 0), size)),
        };
        self.resample_over(
            transform,
            method,
            content,
            |x, y| match selection {
                Some(sel) if x >= 0 && y >= 0 && x < i64::from(size.0) && y < i64::from(size.1) => {
                    sel.mask_pixel(source, size, (x as u32, y as u32))
                }
                Some(_) => Pixel::default(),
                None => geometry::pixel(source, size, x, y),
            },
            // The moved pixels go over the layer they leave.
            selection.map(|selection| {
                let base = move |x, y| {
                    let pixel = geometry::pixel(source, size, i64::from(x), i64::from(y));
                    if clone_source {
                        pixel
                    } else {
                        pixel.scale_alpha(255 - selection.coverage_u8((x, y)))
                    }
                };
                (base, over as Join)
            }),
            region,
        )
    }

    pub fn preview_floating(
        &self,
        floating: &Image,
        transform: Affine,
        method: Resampling,
    ) -> io::Result<Vec<Pixel>> {
        let canvas = paint::whole(self.document.dimensions());
        self.preview_floating_region(floating, transform, method, canvas)
    }

    /// The part of [`Self::preview_floating`] inside `region`.
    pub fn preview_floating_region(
        &self,
        floating: &Image,
        transform: Affine,
        method: Resampling,
        region: Bounds,
    ) -> io::Result<Vec<Pixel>> {
        let size = self.document.dimensions();
        let source = self.active_pixels()?;
        let origin = floating.origin;
        let sum = self
            .restores(floating, transform)
            .is_some_and(|restoring| restoring.same_layer);
        let join: Join = if sum { summed } else { over };
        self.resample_over(
            transform,
            method,
            Some(Area::new(origin, floating.size)),
            |x, y| {
                geometry::pixel(
                    &floating.pixels,
                    floating.size,
                    x - i64::from(origin.0),
                    y - i64::from(origin.1),
                )
            },
            Some((
                |x, y| geometry::pixel(source, size, i64::from(x), i64::from(y)),
                join,
            )),
            region,
        )
    }

    pub fn clear_restoring(&mut self) {
        self.restoring = None;
    }

    pub fn commit_floating(
        &mut self,
        floating: &Image,
        transform: Affine,
        method: Resampling,
    ) -> io::Result<()> {
        let previous_selection = self.selection.clone();
        self.commit_floating_from(floating, transform, method, previous_selection, None)
    }

    pub fn commit_floating_from(
        &mut self,
        floating: &Image,
        transform: Affine,
        method: Resampling,
        previous_selection: Option<Selection>,
        previous_document: Option<Document>,
    ) -> io::Result<()> {
        let pixels = self.preview_floating(floating, transform, method)?;
        let selection = self.transformed_mask(transform)?;
        if let Some(previous_document) = previous_document {
            // The canvas was expanded during preview; commit expansion, pixels,
            // and selection together as one history entry (Rule C4).
            self.restoring = None;
            let selected = self.selected;
            let mut next_pixels: Pixels = pixels.into();
            self.document
                .swap_layer_pixels(selected, &mut next_pixels)?;
            let next_document = mem::replace(&mut self.document, previous_document);
            self.selection = previous_selection;
            self.finish_stroke();
            let other_layer = self.selected;
            let other_selection = mem::replace(&mut self.selection, selection);
            let other = mem::replace(&mut self.document, next_document);
            self.selected = selected;
            self.mark_full_refresh();
            self.record(Edit::Document {
                label: "paste",
                other,
                other_layer,
                other_selection,
            });
            return Ok(());
        }
        let restoring = self
            .restores(floating, transform)
            .map(|restoring| (restoring.cut, restoring.same_layer));
        self.restoring = None;
        let merged = restoring
            .filter(|&(_, same_layer)| !same_layer)
            .and_then(|(cut, _)| Some((cut, soft_cut::source(&self.document, cut)?)));
        self.selection = previous_selection;
        let Some((cut, source)) = merged else {
            // Into the layer cut from, which then is no longer as the cut left
            // it, so no other paste restores it.
            return self.commit_buffer(pixels, Some(selection), "paste");
        };
        self.finish_stroke();
        self.edge_missed = false;
        let edge = self.edge_change(source, floating, 0)?;
        let paste = Edit::PastedMerge {
            layer: self.selected,
            other: pixels.into(),
            blend: BlendMode::Merge,
            selection: Some(selection),
        };
        self.apply_and_record(Edit::Restored {
            paste: Box::new(paste),
            edge,
            cut,
        })
    }

    pub fn apply_transform(
        &mut self,
        transform: Affine,
        method: Resampling,
        use_selection: bool,
        clone_source: bool,
    ) -> io::Result<()> {
        if transform.is_identity() && !clone_source {
            return Ok(());
        }
        let pixels = self.transform_pixels(transform, method, use_selection, clone_source)?;
        let selection = if use_selection {
            Some(self.transformed_mask(transform)?)
        } else {
            None
        };
        self.commit_buffer(
            pixels,
            selection,
            if use_selection {
                "transform-pixels"
            } else {
                "layer-rotate-zoom"
            },
        )
    }

    pub fn undo(&mut self) -> io::Result<bool> {
        self.finish_stroke();
        let Some(mut entry) = self.undo.pop_back() else {
            return Ok(false);
        };
        if let Err(error) = entry.edit.apply(self, false) {
            self.undo.push_back(entry);
            return Err(error);
        }
        self.layer_changes.note(&entry.edit);
        self.undo_bytes -= entry.bytes;
        entry.bytes = entry.edit.approx_bytes() + entry.mask_bytes;
        self.revision = entry.before;
        self.redo.push(entry);
        Ok(true)
    }

    pub fn redo(&mut self) -> io::Result<bool> {
        self.finish_stroke();
        let Some(mut entry) = self.redo.pop() else {
            return Ok(false);
        };
        if let Err(error) = entry.edit.apply(self, true) {
            self.redo.push(entry);
            return Err(error);
        }
        self.layer_changes.note(&entry.edit);
        entry.bytes = entry.edit.approx_bytes() + entry.mask_bytes;
        self.undo_bytes += entry.bytes;
        self.revision = entry.after;
        self.undo.push_back(entry);
        Ok(true)
    }

    pub fn jump_to_state(&mut self, target_undo_len: usize) -> io::Result<bool> {
        let mut changed = false;
        while self.undo.len() > target_undo_len {
            if !self.undo()? {
                break;
            }
            changed = true;
        }
        while self.undo.len() < target_undo_len {
            if !self.redo()? {
                break;
            }
            changed = true;
        }
        Ok(changed)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn begin_stroke(&mut self, color: Pixel, size: u32) {
        self.begin_stroke_with_aa(color, size, AaMode::default());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn begin_stroke_with_aa(&mut self, color: Pixel, size: u32, aa_mode: AaMode) {
        let spec = StrokeSpec::Paint {
            primary: color,
            secondary: Pixel::default(),
            pattern: FillPattern::Solid,
            blend: StrokeBlend::Normal,
            hardness: 100,
            spacing: 15,
            is_eraser: color == Pixel::default(),
        };
        self.begin_stroke_with(spec, size, aa_mode);
    }

    pub fn begin_stroke_with(&mut self, spec: StrokeSpec, size: u32, aa_mode: AaMode) {
        self.finish_stroke();
        self.stroke = Some(Stroke {
            layer: self.selected,
            tiles: HashMap::new(),
            spec,
            size: size.max(1),
            aa_mode,
            carry: 0.0,
            last: None,
        });
    }

    /// Makes the selected layer's pixels its own, copying them if shared, so
    /// that running out of memory is reported before a stroke begins.
    pub fn prepare_stroke(&mut self) -> io::Result<()> {
        self.document.make_layer_writable(self.selected)
    }

    pub fn draw_to(&mut self, point: Option<Point>) -> bool {
        let Some(stroke) = self.stroke.as_mut() else {
            return false;
        };
        let previous = mem::replace(&mut stroke.last, point);
        let Some(point) = point else { return false };
        if previous == Some(point) {
            return false;
        }
        let mut changed = false;
        let mut dirty_bounds: Option<Bounds> = None;
        // A layer that shares its pixels is copied before anything is painted,
        // so that writing a pixel below cannot fail.
        if self.document.make_layer_writable(stroke.layer).is_err() {
            return false;
        }
        let dimensions = self.document.dimensions();
        let hardness = stroke.spec.hardness();
        let spacing = stroke.spec.spacing();
        let stroke_size = stroke.size;
        let selection = self.selection.as_ref();
        let document = &mut self.document;

        let apply_sample = |doc: &mut Document,
                            st: &mut Stroke,
                            dirty: &mut Option<Bounds>,
                            ch: &mut bool,
                            pt @ (x, y): Point,
                            next_mask: u16,
                            next_alpha: u8| {
            let sel_cov = match selection {
                Some(selection) => {
                    let cov = selection.coverage_u8(pt);
                    if cov == 0 {
                        return;
                    }
                    cov
                }
                None => 255,
            };
            let Some(current) = doc.pixel(st.layer, x, y) else {
                return;
            };
            let entry = st.get(pt).unwrap_or((current, 0, 0, sel_cov));
            let combined_mask = entry.1 | next_mask;
            let mask_alpha = if combined_mask != 0 {
                stroke_raster::mask16_to_u8(combined_mask)
            } else {
                0
            };
            let combined_alpha = entry.2.max(next_alpha).max(mask_alpha);
            if combined_mask == entry.1 && combined_alpha == entry.2 {
                return;
            }
            // The source as it was before the stroke: the stroke keeps the
            // original of every pixel it has painted.
            let source = st.spec.source_of(pt, dimensions).and_then(|source| {
                st.get(source)
                    .map(|original| original.0)
                    .or_else(|| doc.pixel(st.layer, source.0, source.1))
            });
            let next = st
                .spec
                .apply_pixel(pt, entry.0, combined_alpha, entry.3, source);
            if next != entry.0 || combined_alpha != entry.2 || combined_mask != entry.1 {
                st.insert(pt, entry.0, combined_mask, combined_alpha, entry.3);
            }
            if next != current {
                doc.set_pixel(st.layer, x, y, next).expect("existing pixel");
                *dirty = Some(match *dirty {
                    Some((min, max)) => {
                        ((min.0.min(x), min.1.min(y)), (max.0.max(x), max.1.max(y)))
                    }
                    None => (pt, pt),
                });
                *ch = true;
            }
        };

        if stroke.aa_mode == AaMode::Ssaa4x4 && hardness >= 100 && spacing <= 15 {
            stroke_raster::capsule(
                previous.unwrap_or(point),
                point,
                stroke_size,
                dimensions,
                |pt, mask| {
                    apply_sample(
                        document,
                        stroke,
                        &mut dirty_bounds,
                        &mut changed,
                        pt,
                        mask,
                        0,
                    );
                },
            );
        } else if stroke.aa_mode == AaMode::Analytical && spacing <= 15 {
            stroke_raster::capsule_analytical(
                previous.unwrap_or(point),
                point,
                stroke_size,
                hardness,
                dimensions,
                |pt, alpha| {
                    apply_sample(
                        document,
                        stroke,
                        &mut dirty_bounds,
                        &mut changed,
                        pt,
                        0,
                        alpha,
                    );
                },
            );
        } else {
            let is_first = previous.is_none();
            let mut carry = stroke.carry;
            stroke_raster::segment_dabs(
                previous.unwrap_or(point),
                point,
                &mut carry,
                stroke_size,
                hardness,
                spacing,
                dimensions,
                is_first,
                stroke.aa_mode,
                |pt, alpha| {
                    apply_sample(
                        document,
                        stroke,
                        &mut dirty_bounds,
                        &mut changed,
                        pt,
                        0,
                        alpha,
                    );
                },
            );
            stroke.carry = carry;
        }
        if changed {
            self.layer_changes.layers.insert(stroke.layer);
        }
        if let Some((min, max)) = dirty_bounds {
            self.mark_dirty_point(min);
            self.mark_dirty_point(max);
        }
        changed
    }

    pub fn finish_stroke(&mut self) {
        let Some(stroke) = self.stroke.take() else {
            return;
        };
        let label = stroke.spec.label();
        let layer = stroke.layer;
        let width = self.document.dimensions().0;
        let Some(painted) = self.document.layer_pixels(layer) else {
            return;
        };
        let changes = stroke.into_changes(painted, width);
        self.record_applied(label, layer, changes);
    }

    /// Records changes that the layer already shows.
    fn record_applied(&mut self, label: &'static str, layer: usize, changes: Vec<PixelChange>) {
        let size = self.document.dimensions();
        let Some(rect) = bounds_of(changes.iter().map(|change| change.0)) else {
            return;
        };
        let storage = Storage::for_change(changes.len(), rect, size);
        let area = match storage {
            Storage::Sparse => {
                self.record(Edit::Raster {
                    label,
                    layer,
                    pixels: changes,
                    selection: None,
                });
                return;
            }
            Storage::Rect => rect,
            Storage::Layer => ((0, 0), (size.0 - 1, size.1 - 1)),
        };
        // The history keeps what the area held before.
        let pixels = self
            .document
            .layer_pixels(layer)
            .ok_or_else(|| failed(MISSING_ACTIVE_LAYER));
        let other = pixels.and_then(|pixels| copy_rect(pixels, size.0, area));
        let mut other = match other {
            Ok(other) => other,
            // The sparse form needs no further memory.
            Err(_) => {
                self.record(Edit::Raster {
                    label,
                    layer,
                    pixels: changes,
                    selection: None,
                });
                return;
            }
        };
        let width = bounds_size(area).0;
        for ((x, y), before, _) in changes {
            other[((y - area.0.1) * width + (x - area.0.0)) as usize] = before;
        }
        self.record(match storage {
            Storage::Rect => Edit::RasterRect {
                label,
                layer,
                rect,
                other,
                selection: None,
            },
            _ => Edit::LayerPixels {
                label,
                layer,
                other: other.into(),
                selection: None,
            },
        });
    }

    fn record(&mut self, edit: Edit) {
        let before = self.revision;
        if edit.touches_pixels() {
            self.revision = self.next_revision;
            self.next_revision += 1;
        }
        self.layer_changes.note(&edit);
        // Each entry accounts for the mask it introduced: the one it replaced
        // was introduced, and counted, by an earlier entry.
        let new_mask = match (edit.replaced_selection(), &self.selection) {
            (Some(replaced), Some(current))
                if !replaced.is_some_and(|replaced| current.shares_mask(replaced)) =>
            {
                current.mask_bytes()
            }
            _ => 0,
        };
        let bytes = edit.approx_bytes() + new_mask;
        self.undo_bytes += bytes;
        self.undo.push_back(HistoryEntry {
            edit,
            before,
            after: self.revision,
            mask_bytes: new_mask,
            bytes,
        });
        self.redo.clear();
    }
}

fn blit_onto_blank(
    src: &[Pixel],
    src_size: Point,
    dst_size: Point,
    origin: Point,
) -> io::Result<Vec<Pixel>> {
    let len = usize::try_from(u64::from(dst_size.0) * u64::from(dst_size.1))
        .map_err(|error| io::Error::new(io::ErrorKind::OutOfMemory, error))?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use openpaintr_core::BlendMode;

    fn fill_exact(editor: &mut Editor, seed: Point, color: Pixel) -> io::Result<bool> {
        fill_exact_with_aa(editor, seed, color, AaMode::default())
    }

    fn fill_exact_with_aa(
        editor: &mut Editor,
        seed: Point,
        color: Pixel,
        aa_mode: AaMode,
    ) -> io::Result<bool> {
        editor.bucket_fill(
            seed,
            color,
            Pixel::default(),
            FillPattern::Solid,
            StrokeBlend::Overwrite,
            0,
            AlphaMatchMode::Premultiplied,
            true,
            false,
            aa_mode,
        )
    }

    fn assert_pixels_within(
        actual: &[Pixel],
        expected: &[Pixel],
        width: usize,
        tol: u8,
        label: &str,
    ) {
        for (i, (&actual, &expected)) in actual.iter().zip(expected).enumerate() {
            assert!(
                actual
                    .0
                    .iter()
                    .zip(expected.0)
                    .all(|(&a, b)| a.abs_diff(b) <= tol),
                "{label} pixel {},{}: actual {actual:?} vs expected {expected:?}",
                i % width,
                i / width
            );
        }
    }

    fn assert_pdn_roundtrip_layer0(doc: &Document, expected: &[Pixel]) -> io::Result<()> {
        let mut bytes = Vec::new();
        doc.write_pdn(&mut bytes)?;
        assert_eq!(
            Document::read_pdn(bytes.as_slice())?
                .layer_pixels(0)
                .unwrap(),
            expected
        );
        Ok(())
    }

    /// Pins the undo contents of a merge, whose blending architecture plan
    /// item 2.1 rewrites.
    /// Memory a mask needs, from its coverage alone: a 64 x 64 tile for every
    /// block that is neither empty nor full.
    fn mixed_tile_bytes(selection: &Selection, size: Point) -> usize {
        let mut tiles = 0;
        for top in (0..size.1).step_by(64) {
            for left in (0..size.0).step_by(64) {
                let (mut empty, mut full) = (true, true);
                for y in top..(top + 64).min(size.1) {
                    for x in left..(left + 64).min(size.0) {
                        let coverage = selection.coverage_u8((x, y));
                        empty &= coverage == 0;
                        full &= coverage == 255;
                    }
                }
                tiles += usize::from(!empty && !full);
            }
        }
        tiles * 4096
    }

    #[test]
    fn history_accounts_for_selection_masks() -> io::Result<()> {
        let size = (2048, 1536);
        let mut editor = Editor::new(Document::new(size.0, size.1)?);
        let mut expected = 0;
        for step in 0..8_u32 {
            let selection = Selection::lasso_with_aa(
                size,
                &[
                    (step * 40, 20),
                    (2000, 100 + step * 90),
                    (1500 - step * 100, 1500),
                    (50, 900),
                ],
                AaMode::Ssaa4x4,
            )?
            .feather_with_aa(size, (step * 7) as u8, AaMode::Ssaa4x4)?;
            expected += mixed_tile_bytes(&selection, size);
            editor.set_selection(Some(selection), "selection");
        }
        // Entries that keep the selection add nothing.
        editor.add_layer()?;
        editor.set_selection(None, "deselect");
        let layer = (size.0 * size.1) as usize * 4;
        let reported = editor.undo_bytes();
        assert!(reported > expected / 2 && expected > 1_000_000);
        // The added layer's entry holds no pixels while it is applied.
        assert!(
            reported.abs_diff(expected) * 10 <= expected,
            "reported {reported}, measured {expected}, layer {layer}"
        );
        Ok(())
    }

    #[test]
    fn history_stores_only_what_a_change_needs() -> io::Result<()> {
        let size = (2560_u32, 1440_u32);
        let mut editor = Editor::new(Document::new(size.0, size.1)?);
        let blank = editor.document.layer_pixels(0).expect("layer").to_vec();

        // A change to every pixel keeps one copy of the layer.
        let gradient: Vec<Pixel> = (0..size.0 * size.1)
            .map(|i| Pixel([(i % 251) as u8, (i / size.0) as u8, 90, 255]))
            .collect();
        editor.commit_layer_preview(gradient.clone(), "gradient")?;
        assert!(editor.last_undo_entry_bytes().expect("entry") <= 14_800_000);
        assert!(editor.undo()?);
        assert_eq!(editor.document.layer_pixels(0).expect("layer"), blank);
        assert!(editor.redo()?);
        assert_eq!(editor.document.layer_pixels(0).expect("layer"), gradient);

        // A bucket fill of a small square keeps only the square.
        let mut editor = Editor::new(Document::new(size.0, size.1)?);
        let black = Pixel([0, 0, 0, 255]);
        for y in 700..720 {
            for x in 1200..1220 {
                editor.document.set_pixel(0, x, y, black)?;
            }
        }
        let before = editor.document.layer_pixels(0).expect("layer").to_vec();
        assert!(fill_exact(
            &mut editor,
            (1210, 710),
            Pixel([200, 0, 0, 255])
        )?);
        assert!(editor.last_undo_entry_bytes().expect("entry") <= 4096);
        let after = editor.document.layer_pixels(0).expect("layer").to_vec();
        assert_ne!(after, before);
        assert!(editor.undo()?);
        assert_eq!(editor.document.layer_pixels(0).expect("layer"), before);
        assert!(editor.redo()?);
        assert_eq!(editor.document.layer_pixels(0).expect("layer"), after);

        // A sparse change keeps its pixels, not the area around them.
        let mut sparse = after.clone();
        for index in [0, sparse.len() - 1] {
            sparse[index] = black;
        }
        editor.commit_layer_preview(sparse, "gradient")?;
        assert!(editor.last_undo_entry_bytes().expect("entry") <= 128);
        Ok(())
    }

    #[test]
    fn storage_follows_the_density_and_size_of_a_change() {
        let canvas = (100, 100);
        let rect = ((10, 10), (29, 29));
        // A quarter of the box is the threshold between sparse and dense.
        assert_eq!(Storage::for_change(99, rect, canvas), Storage::Sparse);
        assert_eq!(Storage::for_change(100, rect, canvas), Storage::Rect);
        let most = ((0, 0), (99, 89));
        assert_eq!(Storage::for_change(9000, most, canvas), Storage::Layer);
        let less = ((0, 0), (99, 88));
        assert_eq!(Storage::for_change(8900, less, canvas), Storage::Rect);
        assert_eq!(Storage::for_change(10, most, canvas), Storage::Sparse);
    }

    #[test]
    fn merge_undo_and_redo_restore_both_layers_byte_for_byte() -> io::Result<()> {
        for (visible, opacity) in [(true, 255), (true, 101), (false, 77)] {
            let mut editor = Editor::new(Document::new(19, 11)?);
            editor.add_layer()?;
            for (layer, step) in [(0, 37_u32), (1, 91)] {
                let pixels: Vec<Pixel> = (0..19 * 11_u32)
                    .map(|i| Pixel((i * step).wrapping_mul(2_654_435_761).to_le_bytes()))
                    .collect();
                editor
                    .document
                    .swap_layer_pixels(layer, &mut pixels.into())?;
            }
            editor
                .document
                .set_layer_properties(0, LayerProps { visible, opacity })?;
            editor.document.set_layer_blend_mode(1, BlendMode::ALL[7])?;
            editor.document.set_layer_properties(
                1,
                LayerProps {
                    visible: true,
                    opacity: 180,
                },
            )?;
            let layers = |editor: &Editor| -> io::Result<Vec<LayerData>> {
                (0..editor.document.layer_count())
                    .map(|layer| editor.document.clone_layer_data(layer))
                    .collect()
            };
            let before = layers(&editor)?;
            let composite = editor.document.composite()?;

            editor.merge_layer_down(1)?;
            let merged = layers(&editor)?;
            assert_eq!(merged.len(), 1);
            // Two 19 x 11 layers of four bytes per pixel, plus the entry.
            assert_eq!(editor.last_undo_entry_bytes(), Some(19 * 11 * 4 * 2 + 128));
            for _ in 0..2 {
                assert!(editor.undo()?);
                assert_eq!(layers(&editor)?, before);
                assert_eq!(editor.document.composite()?, composite);
                assert!(editor.redo()?);
                assert_eq!(layers(&editor)?, merged);
            }
        }
        Ok(())
    }

    #[test]
    fn bucket_fills_only_the_active_layer_and_preserves_selection_coverage() -> io::Result<()> {
        let red = Pixel([243, 70, 40, 255]);
        let blue = Pixel([20, 90, 180, 177]);
        let mut editor = Editor::new(Document::new(9, 9)?);
        editor.document.fill_layer(0, red)?;
        editor.add_layer()?;
        assert!(fill_exact(&mut editor, (4, 4), blue)?);
        assert!(!fill_exact(&mut editor, (4, 4), blue)?);
        assert_eq!(editor.document.pixel(0, 4, 4), Some(red));
        assert_eq!(editor.document.pixel(1, 0, 0), Some(blue));
        assert!(editor.undo()?);
        let selection = Selection::new(Shape::Ellipse, (2, 2), (6, 6));
        editor.set_selection(Some(selection.clone()), "Elipse");

        assert!(fill_exact(&mut editor, (4, 4), blue)?);
        assert_eq!(editor.document.pixel(1, 4, 4), Some(blue));
        assert_eq!(editor.document.pixel(1, 0, 0), Some(Pixel::default()));
        let edge = editor.document.pixel(1, 2, 2).unwrap();
        assert!((1..blue.0[3]).contains(&edge.0[3]));
        assert!(editor.undo()?);
        assert_eq!(editor.selection, Some(selection));
        assert_eq!(editor.document.pixel(1, 4, 4), Some(Pixel::default()));
        assert!(editor.redo()?);
        assert_eq!(editor.document.pixel(1, 2, 2), Some(edge));
        Ok(())
    }

    #[test]
    fn bucket_replaces_background_in_an_antialiased_border_and_keeps_both_sides_separate()
    -> io::Result<()> {
        let green = Pixel([50, 220, 75, 255]);
        let orange = Pixel([255, 130, 16, 255]);
        let blue = Pixel([10, 40, 240, 255]);
        let stroke_over = |bg: Pixel, mode: AaMode| -> io::Result<Editor> {
            let mut ed = Editor::new(Document::new(12, 8)?);
            ed.document.fill_layer(0, bg)?;
            ed.begin_stroke_with_aa(orange, 4, mode);
            ed.draw_to(Some((4, 0)));
            ed.draw_to(Some((8, 7)));
            ed.finish_stroke();
            Ok(ed)
        };
        for mode in AaMode::ALL {
            let mut editor = stroke_over(green, mode)?;
            // Compare against the same geometry rendered directly over blue.
            let on_blue = stroke_over(blue, mode)?;
            let before = editor.document.layer_pixels(0).unwrap().to_vec();

            assert!(fill_exact_with_aa(&mut editor, (0, 3), blue, mode)?);
            assert_eq!(editor.document.pixel(0, 0, 3), Some(blue));
            assert_eq!(editor.document.pixel(0, 11, 3), Some(green));
            assert_eq!(editor.document.pixel(0, 5, 3), Some(orange));
            let mut mixed = 0;
            let mut expected = before.clone();
            for y in 0..8 {
                let mut before_solid_line = true;
                for x in 0..12 {
                    let i = y * 12 + x;
                    if before[i] == orange {
                        before_solid_line = false;
                    }
                    if before_solid_line {
                        expected[i] = on_blue.document.pixel(0, x as u32, y as u32).unwrap();
                        mixed += usize::from(expected[i] != blue);
                    }
                }
            }
            assert!(mixed > 0);
            let tol = if mode == AaMode::Ssaa4x4 { 0 } else { 2 };
            assert_pixels_within(
                editor.document.layer_pixels(0).unwrap(),
                &expected,
                12,
                tol,
                &format!("mode {mode:?}"),
            );
            assert!(editor.undo()?);
            assert_eq!(editor.document.layer_pixels(0).unwrap(), before);
            assert!(editor.redo()?);
            assert_pixels_within(
                editor.document.layer_pixels(0).unwrap(),
                &expected,
                12,
                tol,
                &format!("mode {mode:?} redo"),
            );
        }
        Ok(())
    }

    #[test]
    fn bucket_respects_color_barriers_and_never_jumps_to_a_diagonal_neighbor() -> io::Result<()> {
        let white = Pixel([255, 255, 255, 255]);
        let black = Pixel([0, 0, 0, 255]);
        let color = Pixel([103, 75, 195, 255]);
        let mut editor = Editor::new(Document::new(7, 5)?);
        editor.document.fill_layer(0, white)?;
        for y in 0..5 {
            editor.document.set_pixel(0, 3, y, black)?;
        }
        assert!(fill_exact(&mut editor, (1, 2), color)?);
        for y in 0..5 {
            for x in 0..7 {
                let expected = match x {
                    0..=2 => color,
                    3 => black,
                    _ => white,
                };
                assert_eq!(editor.document.pixel(0, x, y), Some(expected));
            }
        }
        assert!(editor.undo()?);
        assert_eq!(editor.document.pixel(0, 1, 2), Some(white));
        assert!(editor.redo()?);
        assert_eq!(editor.document.pixel(0, 5, 2), Some(white));

        let mut editor = Editor::new(Document::new(2, 2)?);
        editor.document.fill_layer(0, black)?;
        editor.document.set_pixel(0, 0, 0, white)?;
        editor.document.set_pixel(0, 1, 1, white)?;
        assert!(fill_exact(&mut editor, (0, 0), color)?);
        assert_eq!(editor.document.pixel(0, 1, 1), Some(white));
        Ok(())
    }

    #[test]
    fn irregular_copy_paste_and_mask_and_pixel_transforms_are_independent() -> io::Result<()> {
        let mut source = Editor::new(Document::new(8, 8)?);
        let red = Pixel([244, 12, 23, 255]);
        source.document.fill_layer(0, red)?;
        let lasso = Selection::lasso((8, 8), &[(1, 1), (6, 1), (1, 6)])?;
        source.set_selection(Some(lasso.clone()), "Laço");
        let source_image = source.copy_image(true)?;
        assert!(source_image.pixels.contains(&red));
        assert!(source_image.pixels.contains(&Pixel::default()));

        let mut destination = Editor::new(Document::new(8, 8)?);
        destination.paste_into_new_layer(source_image)?;
        assert_eq!(destination.document.pixel(1, 2, 2), Some(red));
        assert_eq!(destination.document.pixel(1, 4, 4), Some(Pixel::default()));
        assert!(destination.undo()?);
        assert_eq!(destination.document.layer_count(), 1);
        assert!(destination.redo()?);
        destination.set_selection(Some(lasso.clone()), "Laço");
        destination.mark_saved();
        let mut transform = Affine::centered((8, 8));
        transform.shift = (2.0, 0.0);
        destination.transform_mask(transform)?;
        assert!(!destination.has_unsaved_edits());
        assert!(destination.selection.as_ref().unwrap().contains((4, 2)));
        assert_eq!(destination.document.pixel(1, 2, 2), Some(red));
        assert!(destination.undo()?);
        assert_eq!(destination.selection, Some(lasso));
        destination.apply_transform(transform, Resampling::Nearest, true, false)?;
        assert_eq!(destination.document.pixel(1, 2, 2), Some(Pixel::default()));
        assert_eq!(destination.document.pixel(1, 4, 2), Some(red));
        assert!(destination.has_unsaved_edits());
        assert!(destination.undo()?);
        assert_eq!(destination.document.pixel(1, 2, 2), Some(red));
        assert!(!destination.has_unsaved_edits());
        Ok(())
    }

    #[test]
    fn selection_clips_paint_and_undo_preserves_the_saved_revision() -> io::Result<()> {
        let mut editor = Editor::new(Document::new(8, 8)?);
        let selected = Selection::new(Shape::Rectangle, (5, 5), (2, 2));
        let color = Pixel([200, 40, 70, 255]);
        editor.set_selection(Some(selected.clone()), "Seleção retangular");
        assert!(!editor.has_unsaved_edits());

        editor.begin_stroke(color, 1);
        editor.draw_to(Some((0, 3)));
        editor.draw_to(Some((7, 3)));
        editor.finish_stroke();
        assert_eq!(editor.document.pixel(0, 1, 3), Some(Pixel::default()));
        assert_eq!(editor.document.pixel(0, 2, 3), Some(color));
        assert_eq!(editor.document.pixel(0, 5, 3), Some(color));
        assert_eq!(editor.document.pixel(0, 6, 3), Some(Pixel::default()));
        assert!(editor.has_unsaved_edits());

        assert!(editor.undo()?);
        assert_eq!(editor.selection, Some(selected));
        assert!(!editor.has_unsaved_edits());
        assert!(editor.undo()?);
        assert_eq!(editor.selection, None);
        assert!(!editor.has_unsaved_edits());
        assert!(editor.redo()?);
        assert!(editor.redo()?);
        assert_eq!(editor.document.pixel(0, 2, 3), Some(color));
        Ok(())
    }

    #[test]
    fn inverted_ellipse_fill_and_delete_touch_only_the_selected_side() -> io::Result<()> {
        let mut editor = Editor::new(Document::new(5, 5)?);
        let color = Pixel([30, 90, 160, 255]);
        editor.set_selection(
            Some(Selection::new(Shape::Ellipse, (0, 0), (4, 4))),
            "Elipse",
        );
        editor.invert_selection();
        assert!(editor.fill_selection(color, "Preencher seleção")?);
        let edge = editor.document.pixel(0, 0, 0).unwrap();
        assert_eq!(&edge.0[..3], &color.0[..3]);
        assert!((1..255).contains(&edge.0[3]));
        assert_eq!(editor.document.pixel(0, 2, 2), Some(Pixel::default()));
        assert!(editor.fill_selection(Pixel::default(), "Apagar seleção")?);
        let erased = editor.document.pixel(0, 0, 0).unwrap();
        assert!(erased.0[3] < edge.0[3]);
        assert!(editor.undo()?);
        assert_eq!(editor.document.pixel(0, 0, 0), Some(edge));
        Ok(())
    }

    #[test]
    fn saved_revision_survives_undo_and_redo_but_not_a_new_branch() -> io::Result<()> {
        let mut editor = Editor::new(Document::new(2, 2)?);
        assert!(!editor.has_unsaved_edits());
        editor.add_layer()?;
        assert!(editor.has_unsaved_edits());
        editor.mark_saved();
        assert!(!editor.has_unsaved_edits());
        assert!(editor.undo()?);
        assert!(editor.has_unsaved_edits());
        assert!(editor.redo()?);
        assert!(!editor.has_unsaved_edits());
        assert!(editor.undo()?);
        editor.add_layer()?;
        assert!(editor.has_unsaved_edits());
        Ok(())
    }

    #[test]
    fn history_restores_pixels_and_layer_order() -> io::Result<()> {
        let mut editor = Editor::new(Document::new(10, 10)?);
        let red = Pixel([255, 0, 0, 255]);
        editor.add_layer()?;
        editor.begin_stroke(red, 1);
        editor.draw_to(Some((1, 2)));
        editor.draw_to(Some((7, 2)));
        editor.finish_stroke();
        editor.set_properties(
            1,
            LayerProps {
                visible: false,
                opacity: 128,
            },
        )?;
        editor.record_properties(
            1,
            LayerProps {
                visible: true,
                opacity: 255,
            },
        );

        assert_eq!(editor.history().count(), 3);
        assert_eq!(editor.document.pixel(1, 4, 2), Some(red));
        assert!(editor.undo()?);
        assert_eq!(
            editor.document.layer_properties(1),
            Some(LayerProps {
                visible: true,
                opacity: 255
            })
        );
        assert!(editor.undo()?);
        assert_eq!(editor.document.pixel(1, 4, 2), Some(Pixel::default()));
        assert!(editor.undo()?);
        assert_eq!(editor.document.layer_count(), 1);
        assert!(editor.redo()?);
        assert!(editor.redo()?);
        assert!(editor.redo()?);
        assert_eq!(editor.document.pixel(1, 4, 2), Some(red));
        assert_eq!(
            editor.document.layer_properties(1),
            Some(LayerProps {
                visible: false,
                opacity: 128
            })
        );
        Ok(())
    }

    #[test]
    fn layer_structural_history_and_jump_to_state_are_reversible() -> io::Result<()> {
        let mut editor = Editor::new(Document::new(4, 4)?);
        editor.document.fill_layer(0, Pixel([10, 20, 30, 255]))?;
        editor.add_layer()?;
        editor.document.fill_layer(1, Pixel([200, 50, 50, 128]))?;
        editor.duplicate_layer(0)?;
        assert_eq!(editor.document.layer_count(), 3);
        assert_eq!(editor.selected, 1);

        editor.move_layer(1, 2, "Mover camada para o topo")?;
        assert_eq!(editor.document.layer_name(2), Some("Background (copy)"));

        let before = editor.document.layer_meta(2).unwrap();
        let mut next = before.clone();
        next.name = "Renomeada".into();
        next.blend = BlendMode::Multiply;
        editor.set_layer_meta(2, next)?;
        editor.record_layer_meta(2, before, "Propriedades da camada");

        editor.merge_layer_down(2)?;
        assert_eq!(editor.document.layer_count(), 2);

        let total_states = editor.undo_len();
        assert!(editor.jump_to_state(0)?);
        assert_eq!(editor.document.layer_count(), 1);
        assert!(editor.jump_to_state(total_states)?);
        assert_eq!(editor.document.layer_count(), 2);
        editor.delete_layer(1)?;
        assert_eq!(editor.document.layer_count(), 1);
        assert!(editor.undo()?);
        assert_eq!(editor.document.layer_count(), 2);
        Ok(())
    }

    #[test]
    fn diagonal_stroke_saves_partial_alpha_and_retracing_keeps_coverage() -> io::Result<()> {
        for mode in AaMode::ALL {
            let mut editor = Editor::new(Document::new(12, 12)?);
            let color = Pixel([103, 75, 195, 255]);
            editor.begin_stroke_with_aa(color, 5, mode);
            editor.draw_to(Some((2, 2)));
            editor.draw_to(Some((9, 9)));
            let pixels = editor.document.layer_pixels(0).unwrap().to_vec();
            assert!(pixels.iter().any(|pixel| (1..255).contains(&pixel.0[3])));
            assert_eq!(editor.document.pixel(0, 5, 5), Some(color));
            assert!(!editor.draw_to(Some((2, 2))));
            editor.finish_stroke();
            assert!(editor.undo()?);
            assert_eq!(editor.document.pixel(0, 5, 5), Some(Pixel::default()));
            assert!(editor.redo()?);
            assert_eq!(editor.document.layer_pixels(0).unwrap(), pixels);
            assert_pdn_roundtrip_layer0(&editor.document, &pixels)?;
        }
        Ok(())
    }

    #[test]
    fn diagonal_1px_stroke_uses_aa_and_selection_normalization_works() -> io::Result<()> {
        for mode in AaMode::ALL {
            let mut editor = Editor::new(Document::new(12, 12)?);
            let color = Pixel([40, 120, 220, 255]);
            editor.begin_stroke_with_aa(color, 1, mode);
            editor.draw_to(Some((1, 1)));
            editor.draw_to(Some((8, 8)));
            editor.finish_stroke();
            let pixels = editor.document.layer_pixels(0).unwrap().to_vec();
            assert!(pixels.iter().any(|p| (1..255).contains(&p.0[3])));
            assert_pdn_roundtrip_layer0(&editor.document, &pixels)?;

            editor.select_all();
            editor.invert_selection();
            assert_eq!(editor.selection, None);
            editor.invert_selection();
            assert!(editor.selection.is_some());
            assert!(editor.undo_bytes() > 0);
        }
        Ok(())
    }

    #[test]
    fn erasing_preserves_undo_and_replaces_the_redo_branch() -> io::Result<()> {
        let mut editor = Editor::new(Document::new(2, 2)?);
        let blue = Pixel([0, 0, 255, 255]);
        editor.begin_stroke(blue, 1);
        editor.draw_to(Some((0, 0)));
        editor.draw_to(Some((1, 0)));
        editor.finish_stroke();
        let original = editor.document.pixel(0, 0, 0).unwrap();
        let neighbor = editor.document.pixel(0, 1, 0).unwrap();
        editor.add_layer()?;
        assert!(editor.undo()?);
        assert!(editor.can_redo());

        editor.begin_stroke(Pixel::default(), 1);
        editor.draw_to(Some((0, 0)));
        editor.finish_stroke();
        assert!(!editor.can_redo());
        let erased = editor.document.pixel(0, 0, 0).unwrap();
        assert_eq!(&erased.0[..3], &blue.0[..3]);
        assert!((1..original.0[3]).contains(&erased.0[3]));
        assert_eq!(editor.document.pixel(0, 1, 0), Some(neighbor));
        assert!(editor.undo()?);
        assert_eq!(editor.document.pixel(0, 0, 0), Some(original));
        Ok(())
    }

    #[test]
    fn paste_into_new_layer_expanding_resizes_and_undoes_in_one_step() -> io::Result<()> {
        let mut editor = Editor::new(Document::new(8, 6)?);
        let red = Pixel([220, 20, 20, 255]);
        let green = Pixel([20, 200, 40, 255]);
        editor.document.set_pixel(0, 1, 1, red)?;

        let pasted = Image {
            size: (14, 10),
            pixels: vec![green; 14 * 10],
            origin: (0, 0),
        };
        let merged = editor.paste_cut_into_new_layer_expanding(pasted, None, true)?;
        assert!(!merged);
        assert_eq!(editor.document.dimensions(), (14, 10));
        assert_eq!(editor.document.layer_count(), 2);
        assert_eq!(editor.selected, 1);
        assert_eq!(editor.document.pixel(0, 1, 1), Some(red));
        assert_eq!(editor.document.pixel(1, 13, 9), Some(green));

        assert!(editor.undo()?);
        assert_eq!(editor.document.dimensions(), (8, 6));
        assert_eq!(editor.document.layer_count(), 1);
        assert_eq!(editor.document.pixel(0, 1, 1), Some(red));
        Ok(())
    }
}
