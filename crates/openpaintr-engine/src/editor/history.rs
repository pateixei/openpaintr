use std::{fmt, io, mem};

use openpaintr_core::{
    BlendMode, Document, LayerData, LayerMeta, LayerProps, Metadata, Pixel, Pixels,
    try_vec_with_capacity,
};

use super::{Editor, PixelChange, SelectionSwap, Storage, bounds_of, difference, paint};
use crate::{
    engine_messages::{INVALID_PREVIEW_SIZE, MISSING_ACTIVE_LAYER, failed, invalid_input},
    operations::OperationKind,
    selection::{Bounds, Point, Selection, bounds_size},
};

/// Owned label, optional operation kind, and optional operation id recorded
/// when a history entry is created, so its text and icon no longer depend on
/// the live operation registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryLabel {
    pub label: String,
    pub kind: Option<OperationKind>,
    pub operation: Option<String>,
}

impl HistoryLabel {
    /// A history label for a built-in editor action.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            kind: None,
            operation: None,
        }
    }

    /// A history label for an adjustment or effect from the operation
    /// registry, recording its kind when the entry is created.
    pub fn operation(label: impl Into<String>, kind: OperationKind) -> Self {
        Self {
            label: label.into(),
            kind: Some(kind),
            operation: None,
        }
    }

    /// A history label for a specific operation entry, preserving its
    /// operation identifier so plugin catalogs can translate `label`.
    pub fn for_operation(
        operation: impl Into<String>,
        label: impl Into<String>,
        kind: OperationKind,
    ) -> Self {
        Self {
            label: label.into(),
            kind: Some(kind),
            operation: Some(operation.into()),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.label
    }
}

impl From<&str> for HistoryLabel {
    fn from(label: &str) -> Self {
        Self::new(label)
    }
}

impl From<String> for HistoryLabel {
    fn from(label: String) -> Self {
        Self::new(label)
    }
}

impl AsRef<str> for HistoryLabel {
    fn as_ref(&self) -> &str {
        &self.label
    }
}

impl fmt::Display for HistoryLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

pub(super) enum Edit {
    Raster {
        layer: usize,
        pixels: Vec<PixelChange>,
        selection: SelectionSwap,
    },
    /// Applying it exchanges `other` with that rectangle of the layer.
    RasterRect {
        layer: usize,
        rect: Bounds,
        other: Vec<Pixel>,
        selection: SelectionSwap,
    },
    Selection {
        before: Option<Selection>,
        after: Option<Selection>,
    },
    Document {
        other: Document,
        other_layer: usize,
        other_selection: Option<Selection>,
    },
    LayerPixels {
        layer: usize,
        other: Pixels,
        selection: SelectionSwap,
    },
    LayerInserted {
        index: usize,
        data: Option<LayerData>,
        prev_selected: usize,
        prev_selection: Option<Selection>,
    },
    LayerRemoved {
        index: usize,
        data: Option<LayerData>,
        prev_selected: usize,
    },
    LayerMoved {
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
        layer: usize,
        before: LayerMeta,
        after: LayerMeta,
    },
    /// A change of the document's color profile. Applying it exchanges the
    /// metadata, which holds the profile and the chunk that states it, and the
    /// pixels of each layer with those held here; `layers` is empty when only
    /// the profile changed.
    Profile {
        layers: Vec<Pixels>,
        metadata: Box<Metadata>,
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
pub(super) enum EdgeChange {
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
pub(super) struct Restoring {
    /// The state of the layer pasted into.
    pub(super) stamp: u64,
    /// The state of the layer cut from.
    pub(super) cut: u64,
    /// The states of all layers when the paste began: after any change, the
    /// conditions it was prepared under may no longer hold.
    pub(super) layers: Vec<u64>,
    pub(super) origin: Point,
    pub(super) size: Point,
    /// Into the layer cut from, whose pixels are summed; otherwise into an empty
    /// layer, which takes the Merge mode.
    pub(super) same_layer: bool,
}

impl Edit {
    fn approx_bytes(&self) -> usize {
        match self {
            Self::Raster { pixels, .. } => pixels.len() * mem::size_of::<PixelChange>() + 64,
            Self::RasterRect { other, .. } => other.len() * mem::size_of::<Pixel>() + 128,
            Self::Selection { .. } => 256,
            Self::Document { other, .. } => {
                let (w, h) = other.dimensions();
                (w as usize)
                    .saturating_mul(h as usize)
                    .saturating_mul(4)
                    .saturating_mul(other.layer_count())
                    .saturating_add(other.metadata().bytes())
                    .saturating_add(256)
            }
            Self::LayerPixels { other, .. } | Self::PastedMerge { other, .. } => {
                other.len() * mem::size_of::<Pixel>() + 128
            }
            Self::LayerInserted { data, .. } | Self::LayerRemoved { data, .. } => {
                data.as_ref().map_or(0, |d| d.pixels.len() * 4) + 128
            }
            Self::LayerMoved { .. } | Self::LayerMetadata { .. } => 128,
            Self::Profile { layers, metadata } => layers
                .iter()
                .map(|pixels| pixels.len() * mem::size_of::<Pixel>())
                .sum::<usize>()
                .saturating_add(metadata.bytes())
                .saturating_add(128),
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
            | Self::LayerMetadata { .. }
            | Self::Profile { .. } => None,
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
                    let needed = usize::from(matches!(paste.as_ref(), Self::LayerInserted { .. }))
                        + usize::from(matches!(edge, Some(EdgeChange::Added { .. })));
                    if needed > 0 {
                        editor.document.check_room_for_layers(needed)?;
                    }
                    paste.apply(editor, true)?;
                    match edge {
                        Some(EdgeChange::Added { index, data }) => {
                            let Some(candidate) = data.as_ref() else {
                                paste.apply(editor, false)?;
                                return Err(io::Error::from(io::ErrorKind::InvalidInput));
                            };
                            if let Err(error) =
                                editor.document.check_insert_layer_data(*index, candidate)
                            {
                                paste.apply(editor, false)?;
                                return Err(error);
                            }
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
                let (width, height) = editor.document.dimensions();
                if let Some(&((x, y), before, after)) = pixels
                    .iter()
                    .find(|((x, y), _, _)| *x >= width || *y >= height)
                {
                    editor
                        .document
                        .set_pixel(*layer, x, y, if redo { after } else { before })?;
                }
                let mut bounds: Option<Bounds> = None;
                if !pixels.is_empty() {
                    editor.document.edit_layer_pixels(*layer, |layer_pixels| {
                        for &((x, y), before, after) in pixels.iter() {
                            let idx = (u64::from(y) * u64::from(width) + u64::from(x)) as usize;
                            layer_pixels[idx] = if redo { after } else { before };
                            bounds = Some(match bounds {
                                Some((min, max)) => {
                                    ((min.0.min(x), min.1.min(y)), (max.0.max(x), max.1.max(y)))
                                }
                                None => ((x, y), (x, y)),
                            });
                        }
                        true
                    })?;
                }
                if let Some((min, max)) = bounds {
                    editor.mark_dirty_point(min);
                    editor.mark_dirty_point(max);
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
            Self::Profile { layers, metadata } => {
                for (index, other) in layers.iter_mut().enumerate() {
                    document.swap_layer_pixels(index, other)?;
                }
                let mut current = document.metadata().clone();
                mem::swap(&mut current, metadata);
                document.set_metadata(current)?;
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

pub(super) struct HistoryEntry {
    pub(super) label: HistoryLabel,
    pub(super) edit: Edit,
    before: u64,
    after: u64,
    bytes: usize,
    mask_bytes: usize,
}

impl Editor {
    pub fn history(&self) -> impl DoubleEndedIterator<Item = &str> + ExactSizeIterator {
        self.undo.iter().map(|entry| entry.label.as_str())
    }

    pub fn redo_history(&self) -> impl DoubleEndedIterator<Item = &str> + ExactSizeIterator {
        self.redo.iter().map(|entry| entry.label.as_str())
    }

    pub fn history_entries(
        &self,
    ) -> impl DoubleEndedIterator<Item = &HistoryLabel> + ExactSizeIterator {
        self.undo.iter().map(|entry| &entry.label)
    }

    pub fn redo_entries(
        &self,
    ) -> impl DoubleEndedIterator<Item = &HistoryLabel> + ExactSizeIterator {
        self.redo.iter().map(|entry| &entry.label)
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
        let redo_bytes: usize = self
            .redo
            .iter()
            .fold(0, |sum, entry| sum.saturating_add(entry.bytes));
        self.undo_bytes.saturating_add(redo_bytes)
    }

    /// Forgets the oldest entry, keeping at least one, and returns the bytes it
    /// accounted for.
    pub fn drop_oldest_entry(&mut self) -> Option<usize> {
        if self.undo.len() <= 1 {
            return None;
        }
        let dropped = self.undo.pop_front()?;
        self.undo_bytes = self.undo_bytes.saturating_sub(dropped.bytes);
        Some(dropped.bytes)
    }

    /// Forgets the oldest unreachable redo entry and returns the bytes it accounted for.
    pub fn drop_oldest_redo(&mut self) -> Option<usize> {
        self.redo.pop_front().map(|dropped| dropped.bytes)
    }

    /// Bytes accounted for the newest undo entry.
    #[cfg(any(test, feature = "test-support"))]
    pub fn last_undo_entry_bytes(&self) -> Option<usize> {
        self.undo.back().map(|entry| entry.bytes)
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub(super) fn record_inserted_layer(
        &mut self,
        label: impl Into<HistoryLabel>,
        index: usize,
        prev_selected: usize,
        prev_selection: Option<Selection>,
    ) {
        self.selected = index;
        self.mark_full_refresh();
        self.record(
            label,
            Edit::LayerInserted {
                index,
                data: None,
                prev_selected,
                prev_selection,
            },
        );
    }

    fn swap_selection(&mut self, swap: &mut SelectionSwap) {
        if let Some(other) = swap {
            mem::swap(&mut self.selection, other);
        }
    }

    /// Replaces the active layer's pixels, keeping in the history only what the
    /// change needs. Records an entry even if nothing differs.
    pub(super) fn commit_buffer(
        &mut self,
        after: Vec<Pixel>,
        selection: SelectionSwap,
        label: impl Into<HistoryLabel>,
    ) -> io::Result<()> {
        self.commit_buffer_inner(after, selection, label, false)
            .map(|_| ())
    }

    fn commit_buffer_inner(
        &mut self,
        after: Vec<Pixel>,
        selection: SelectionSwap,
        label: impl Into<HistoryLabel>,
        require_change: bool,
    ) -> io::Result<bool> {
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
        if require_change && changed == 0 {
            return Ok(false);
        }
        let storage = rect.map_or(Storage::Sparse, |rect| {
            Storage::for_change(changed, rect, size)
        });
        let edit = match (storage, rect) {
            (Storage::Rect, Some(rect)) => Edit::RasterRect {
                layer,
                rect,
                other: paint::crop(&after, size, rect)?,
                selection,
            },
            (Storage::Layer, _) => Edit::LayerPixels {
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
                    layer,
                    pixels,
                    selection,
                }
            }
        };
        self.apply_and_record(label, edit)?;
        Ok(true)
    }

    pub(super) fn apply_and_record(
        &mut self,
        label: impl Into<HistoryLabel>,
        mut edit: Edit,
    ) -> io::Result<()> {
        edit.apply(self, true)?;
        self.record(label, edit);
        Ok(())
    }

    pub fn commit_layer_preview(
        &mut self,
        after_pixels: Vec<Pixel>,
        label: impl Into<HistoryLabel>,
    ) -> io::Result<bool> {
        self.commit_buffer_inner(after_pixels, None, label, true)
    }

    /// Replaces the document with a prepared import while preserving the
    /// current selection. The worker prepares the new document; this method
    /// only installs it and records the corresponding undo entry.
    pub fn replace_document_preserving_selection(
        &mut self,
        document: Document,
        layer: usize,
        label: impl Into<HistoryLabel>,
    ) -> io::Result<()> {
        self.finish_stroke();
        let selection = self.selection.clone();
        let mut edit = Edit::Document {
            other: document,
            other_layer: layer,
            other_selection: selection,
        };
        edit.apply(self, true)?;
        self.record(label, edit);
        Ok(())
    }

    pub fn replace_geometry(
        &mut self,
        document: Document,
        layer: usize,
        label: impl Into<HistoryLabel>,
    ) -> io::Result<()> {
        self.finish_stroke();
        let mut edit = Edit::Document {
            other: document,
            other_layer: layer,
            other_selection: None,
        };
        edit.apply(self, true)?;
        self.record(label, edit);
        Ok(())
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
        self.restoring = None;
        self.layer_changes.note(&entry.edit);
        self.undo_bytes = self.undo_bytes.saturating_sub(entry.bytes);
        entry.bytes = entry.edit.approx_bytes().saturating_add(entry.mask_bytes);
        self.revision = entry.before;
        self.redo.push_back(entry);
        Ok(true)
    }

    pub fn redo(&mut self) -> io::Result<bool> {
        self.finish_stroke();
        let Some(mut entry) = self.redo.pop_back() else {
            return Ok(false);
        };
        if let Err(error) = entry.edit.apply(self, true) {
            self.redo.push_back(entry);
            return Err(error);
        }
        self.restoring = None;
        self.layer_changes.note(&entry.edit);
        entry.bytes = entry.edit.approx_bytes().saturating_add(entry.mask_bytes);
        self.undo_bytes = self.undo_bytes.saturating_add(entry.bytes);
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

    /// Records changes that the layer already shows.
    pub(super) fn record_applied(
        &mut self,
        label: impl Into<HistoryLabel>,
        layer: usize,
        changes: Vec<PixelChange>,
    ) {
        let size = self.document.dimensions();
        let Some(rect) = bounds_of(changes.iter().map(|change| change.0)) else {
            return;
        };
        let storage = Storage::for_change(changes.len(), rect, size);
        let area = match storage {
            Storage::Sparse => {
                self.record(
                    label,
                    Edit::Raster {
                        layer,
                        pixels: changes,
                        selection: None,
                    },
                );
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
        let other = pixels.and_then(|pixels| paint::crop(pixels, size, area));
        let mut other = match other {
            Ok(other) => other,
            // The sparse form needs no further memory.
            Err(_) => {
                self.record(
                    label,
                    Edit::Raster {
                        layer,
                        pixels: changes,
                        selection: None,
                    },
                );
                return;
            }
        };
        let width = bounds_size(area).0;
        for ((x, y), before, _) in changes {
            other[((y - area.0.1) * width + (x - area.0.0)) as usize] = before;
        }
        self.record(
            label,
            match storage {
                Storage::Rect => Edit::RasterRect {
                    layer,
                    rect,
                    other,
                    selection: None,
                },
                _ => Edit::LayerPixels {
                    layer,
                    other: other.into(),
                    selection: None,
                },
            },
        );
    }

    pub(super) fn record(&mut self, label: impl Into<HistoryLabel>, edit: Edit) {
        self.restoring = None;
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
        let bytes = edit.approx_bytes().saturating_add(new_mask);
        self.undo_bytes = self.undo_bytes.saturating_add(bytes);
        self.undo.push_back(HistoryEntry {
            label: label.into(),
            edit,
            before,
            after: self.revision,
            bytes,
            mask_bytes: new_mask,
        });
        self.redo.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_layer_preview_skips_history_when_pixels_are_unchanged() -> io::Result<()> {
        let mut editor = Editor::new(Document::new(4, 4)?);
        let same = editor.active_pixels()?.to_vec();
        assert!(!editor.commit_layer_preview(same, HistoryLabel::new("noop"))?);
        assert_eq!(editor.undo_len(), 0);

        let mut changed = editor.active_pixels()?.to_vec();
        changed[0] = Pixel([10, 20, 30, 255]);
        assert!(editor.commit_layer_preview(changed, HistoryLabel::new("paint"))?);
        assert_eq!(editor.undo_len(), 1);
        Ok(())
    }
}
