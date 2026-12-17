use std::io;

use openpaintr_core::{Document, LayerMeta, LayerProps, try_vec_with_capacity};

use super::{
    Editor, blit_onto_blank,
    history::{Edit, HistoryLabel},
};
use crate::geometry;

impl Editor {
    pub fn set_layer_meta(&mut self, layer: usize, meta: LayerMeta) -> io::Result<()> {
        self.finish_stroke();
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

    pub fn record_layer_meta(
        &mut self,
        layer: usize,
        before: LayerMeta,
        label: impl Into<HistoryLabel>,
    ) {
        self.finish_stroke();
        let Some(after) = self.document.layer_meta(layer) else {
            return;
        };
        if before != after {
            self.record(
                label,
                Edit::LayerMetadata {
                    layer,
                    before,
                    after,
                },
            );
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
        self.record(
            "delete-layer",
            Edit::LayerRemoved {
                index,
                data: Some(removed),
                prev_selected,
            },
        );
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
        self.record(
            "merge-layer-down",
            Edit::LayerMergedDown {
                top_index: index,
                top: Some(top),
                bottom_before: Some(bottom_before),
                prev_selected,
            },
        );
        Ok(())
    }

    pub fn move_layer(
        &mut self,
        from: usize,
        to: usize,
        label: impl Into<HistoryLabel>,
    ) -> io::Result<()> {
        if from == to {
            return Ok(());
        }
        self.finish_stroke();
        let prev_selected = self.selected;
        self.document.move_layer(from, to)?;
        self.selected = to;
        self.mark_full_refresh();
        self.record(
            label,
            Edit::LayerMoved {
                from,
                to,
                prev_selected,
            },
        );
        Ok(())
    }

    /// Adds the layers of `imported`, converted to the color profile of this
    /// document. Returns whether any color was converted.
    pub fn import_document_layers(&mut self, mut imported: Document) -> io::Result<bool> {
        self.finish_stroke();
        let converted = imported.adopt_profile(&self.document.metadata().color_profile)?;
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
            return Ok(converted);
        }

        let mut next = if target_size == cur {
            self.document.snapshot()?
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
        self.replace_geometry(next, target_layer, "import-layer")?;
        Ok(converted)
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
        self.finish_stroke();
        self.document.set_layer_properties(layer, properties)?;
        self.mark_full_refresh();
        Ok(())
    }

    pub fn record_properties(&mut self, layer: usize, before: LayerProps) {
        self.finish_stroke();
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

    pub fn orthogonal_layer(&mut self, operation: geometry::Orthogonal) -> io::Result<()> {
        let size = self.document.dimensions();
        let source = self.active_pixels()?;
        let mut pixels = try_vec_with_capacity(source.len())?;
        let (w, h) = (i64::from(size.0), i64::from(size.1));
        let side = w.min(h);
        let x0 = (w - side) / 2;
        let y0 = (h - side) / 2;
        let a = x0 - y0;
        let b = x0 + y0 + side - 1;
        for y in 0..size.1 {
            for x in 0..size.0 {
                let (sx, sy) = match operation {
                    geometry::Orthogonal::Clockwise => (i64::from(y) + a, b - i64::from(x)),
                    geometry::Orthogonal::Counterclockwise => (b - i64::from(y), i64::from(x) - a),
                    _ => {
                        let (sx, sy) = operation.source(size, (x, y));
                        (i64::from(sx), i64::from(sy))
                    }
                };
                pixels.push(geometry::pixel(source, size, sx, sy));
            }
        }
        self.commit_buffer(pixels, None, operation.label_key())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openpaintr_core::{Document, Pixel};

    #[test]
    fn orthogonal_layer_rotates_non_square_canvas_without_underflow() -> io::Result<()> {
        for (w, h, op) in [
            (4, 2, geometry::Orthogonal::Clockwise),
            (4, 2, geometry::Orthogonal::Counterclockwise),
            (2, 4, geometry::Orthogonal::Clockwise),
            (2, 4, geometry::Orthogonal::Counterclockwise),
            (3, 2, geometry::Orthogonal::Clockwise),
            (3, 2, geometry::Orthogonal::Counterclockwise),
            (2, 3, geometry::Orthogonal::Clockwise),
            (2, 3, geometry::Orthogonal::Counterclockwise),
        ] {
            let mut doc = Document::new(w, h)?;
            let side = w.min(h);
            let x0 = (w - side) / 2;
            let y0 = (h - side) / 2;
            let mut expected_block = Vec::with_capacity((side * side) as usize);
            for dy in 0..side {
                for dx in 0..side {
                    let px = Pixel([(dx * 60 + 10) as u8, (dy * 60 + 20) as u8, 42, 255]);
                    doc.set_pixel(0, x0 + dx, y0 + dy, px)?;
                    expected_block.push(px);
                }
            }
            let read_block = |editor: &Editor| {
                let mut block = Vec::with_capacity((side * side) as usize);
                for dy in 0..side {
                    for dx in 0..side {
                        block.push(
                            editor
                                .document
                                .pixel(0, x0 + dx, y0 + dy)
                                .expect("in-bounds pixel"),
                        );
                    }
                }
                block
            };

            let mut editor = Editor::new(doc);
            let inverse = match op {
                geometry::Orthogonal::Clockwise => geometry::Orthogonal::Counterclockwise,
                geometry::Orthogonal::Counterclockwise => geometry::Orthogonal::Clockwise,
                other => other,
            };
            editor.orthogonal_layer(op)?;
            assert_eq!(editor.document.dimensions(), (w, h));
            editor.orthogonal_layer(inverse)?;
            assert_eq!(
                read_block(&editor),
                expected_block,
                "{op:?} followed by {inverse:?} must be identity on centered block for {w}x{h}"
            );

            for _ in 0..4 {
                editor.orthogonal_layer(op)?;
            }
            assert_eq!(
                read_block(&editor),
                expected_block,
                "four {op:?} rotations must restore centered block for {w}x{h}"
            );
        }
        Ok(())
    }
}
