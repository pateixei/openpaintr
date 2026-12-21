use std::{
    io, mem,
    sync::atomic::{AtomicBool, Ordering},
};

use openpaintr_core::{BlendMode, Pixel, for_each_row, try_vec_filled, try_vec_with_capacity};

use super::{
    Editor, Join, Storage, blit_onto_blank, canvas_fitting,
    history::{EdgeChange, Edit, HistoryLabel, Restoring},
    over, summed,
};
use crate::{
    bucket_edges,
    engine_messages::{EMPTY_SELECTION, MISSING_ACTIVE_LAYER, failed},
    floating::Image,
    geometry::{self, Affine, Area, Resampling},
    paint,
    render_settings::AaMode,
    selection::{Bounds, Point, Selection, Shape, bounds_size},
    soft_cut, stroke_raster,
    tolerance::{self, AlphaMatchMode, FillPattern, StrokeBlend},
};

impl Editor {
    pub fn set_selection(
        &mut self,
        selection: Option<Selection>,
        label: impl Into<HistoryLabel>,
    ) -> bool {
        self.finish_stroke();
        let size = self.document.dimensions();
        let selection = selection.filter(|s| s.bounds(size).is_some());
        if self.selection != selection {
            let before = mem::replace(&mut self.selection, selection.clone());
            self.record(
                label,
                Edit::Selection {
                    before,
                    after: selection,
                },
            );
            return true;
        }
        false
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

    pub fn fill_selection(
        &mut self,
        color: Pixel,
        label: impl Into<HistoryLabel>,
    ) -> io::Result<bool> {
        self.edit_selection(Some(color), label)
    }

    pub fn erase_selection(&mut self, label: impl Into<HistoryLabel>) -> io::Result<bool> {
        self.edit_selection(None, label)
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

    fn edit_selection(
        &mut self,
        color: Option<Pixel>,
        label: impl Into<HistoryLabel>,
    ) -> io::Result<bool> {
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
        let layer = self.selected;
        let source = self
            .document
            .layer_pixels(layer)
            .ok_or_else(|| failed(MISSING_ACTIVE_LAYER))?;
        let (box_w, box_h) = bounds_size((min, max));
        let whole_layer =
            u64::from(box_w) * u64::from(box_h) * 10 >= u64::from(size.0) * u64::from(size.1) * 9;
        let (buf_min, buf_size) = if whole_layer {
            ((0, 0), size)
        } else {
            (min, (box_w, box_h))
        };
        let mut buffer = if whole_layer {
            let mut full = try_vec_with_capacity(source.len())?;
            full.extend_from_slice(source);
            full
        } else {
            paint::crop(source, size, (min, max))?
        };
        let mut changed = 0_usize;
        let mut tight: Option<Bounds> = None;
        let canvas_w = size.0 as usize;
        let buf_w = buf_size.0 as usize;
        for y in min.1..=max.1 {
            let buf_row = (y - buf_min.1) as usize * buf_w + (min.0 - buf_min.0) as usize;
            let row = &mut buffer[buf_row..buf_row + box_w as usize];
            for (dx, slot) in row.iter_mut().enumerate() {
                let x = min.0 + dx as u32;
                let coverage = selection.coverage_u8((x, y));
                if coverage == 0 {
                    continue;
                }
                let previous = *slot;
                let after = match color {
                    Some(color) if coverage == 255 => color,
                    Some(color) => stroke_raster::apply_u8(color, previous, coverage),
                    None => stroke_raster::erase_u8(previous, coverage),
                };
                if after != previous {
                    *slot = after;
                    changed += 1;
                    tight = Some(match tight {
                        Some((tmin, tmax)) => (
                            (tmin.0.min(x), tmin.1.min(y)),
                            (tmax.0.max(x), tmax.1.max(y)),
                        ),
                        None => ((x, y), (x, y)),
                    });
                }
            }
        }
        let Some(rect) = tight else {
            return Ok(false);
        };
        let edit = match Storage::for_change(changed, rect, size) {
            Storage::Sparse => {
                let mut pixels = try_vec_with_capacity(changed)?;
                for y in rect.0.1..=rect.1.1 {
                    let src_row = y as usize * canvas_w;
                    let buf_row = (y - buf_min.1) as usize * buf_w;
                    for x in rect.0.0..=rect.1.0 {
                        let previous = source[src_row + x as usize];
                        let after = buffer[buf_row + (x - buf_min.0) as usize];
                        if previous != after {
                            pixels.push(((x, y), previous, after));
                        }
                    }
                }
                Edit::Raster {
                    layer,
                    pixels,
                    selection: None,
                }
            }
            Storage::Rect => {
                let other = if rect
                    == (
                        buf_min,
                        (buf_min.0 + buf_size.0 - 1, buf_min.1 + buf_size.1 - 1),
                    ) {
                    buffer
                } else {
                    let sub_min = (rect.0.0 - buf_min.0, rect.0.1 - buf_min.1);
                    let sub_max = (rect.1.0 - buf_min.0, rect.1.1 - buf_min.1);
                    paint::crop(&buffer, buf_size, (sub_min, sub_max))?
                };
                Edit::RasterRect {
                    layer,
                    rect,
                    other,
                    selection: None,
                }
            }
            Storage::Layer => Edit::LayerPixels {
                layer,
                other: buffer.into(),
                selection: None,
            },
        };
        self.apply_and_record(label, edit)?;
        Ok(true)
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
            self.edit_selection(None, "cut")
        } else {
            let size = self.document.dimensions();
            let pixels = try_vec_filled(size.0 as usize * size.1 as usize, Pixel::default())?;
            self.commit_layer_preview(pixels, "cut")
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
        let target = canvas_fitting(cur, image.size);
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

    /// Expands the canvas, anchored top-left, until an image of `size` fits,
    /// as one history entry; returns whether it grew.
    pub fn expand_canvas_to_fit(&mut self, size: Point) -> io::Result<bool> {
        let cur = self.document.dimensions();
        let target = canvas_fitting(cur, size);
        if target == cur {
            return Ok(false);
        }
        let next = geometry::canvas_size(&self.document, target, (0, 0))?;
        self.replace_geometry(next, self.selected, "canvas-size")?;
        Ok(true)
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

    pub fn clear_restoring(&mut self) {
        self.restoring = None;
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
            return self.apply_and_record(
                "paste-new-layer",
                Edit::Restored {
                    paste: Box::new(Edit::LayerInserted {
                        index,
                        data: Some(piece),
                        prev_selected: self.selected,
                        prev_selection: None,
                    }),
                    edge,
                    cut,
                },
            );
        }
        let prev_selected = self.selected;
        let prev_selection = self.selection.take();
        self.record_inserted_layer("paste-new-layer", index, prev_selected, prev_selection);
        Ok(())
    }

    pub fn transform_mask(&mut self, transform: Affine) -> io::Result<()> {
        if transform.is_identity() {
            return Ok(());
        }
        if let Some(selection) = self.transformed_mask(transform)? {
            self.set_selection(Some(selection), "transform-selection");
        }
        Ok(())
    }

    fn transformed_mask(&self, transform: Affine) -> io::Result<Option<Selection>> {
        if transform.is_identity() {
            return Ok(self.selection.clone());
        }
        let size = self.document.dimensions();
        let supersample = matches!(
            self.selection.as_ref().map(|s| s.aa_mode),
            Some(AaMode::Ssaa4x4)
        ) || transform.scale.0.abs() < 0.75
            || transform.scale.1.abs() < 0.75;
        self.selection
            .as_ref()
            .map(|selection| {
                let Some(area_bounds) = selection.coverage_area(size) else {
                    return Selection::empty_with_aa(size, selection.aa_mode);
                };
                let inverse = transform.prepared();
                let content = Area::new(area_bounds.0, bounds_size(area_bounds));
                let reach = inverse.destination(content, size);
                if reach.x.is_empty() || reach.y.is_empty() {
                    return Selection::empty_with_aa(size, selection.aa_mode);
                }
                let cov_at = |ix: i64, iy: i64| -> u8 {
                    if ix < 0 || iy < 0 || ix >= i64::from(size.0) || iy >= i64::from(size.1) {
                        0
                    } else {
                        selection.coverage_u8((ix as u32, iy as u32))
                    }
                };
                let dest_bounds = (
                    (reach.x.start, reach.y.start),
                    (reach.x.end - 1, reach.y.end - 1),
                );
                Selection::from_coverage_in_bounds_with_aa(
                    size,
                    dest_bounds,
                    selection.aa_mode,
                    |(x, y)| {
                        if supersample {
                            let mut sum = 0_u32;
                            for oy in stroke_raster::SSAA_OFFSETS_UNIT {
                                for ox in stroke_raster::SSAA_OFFSETS_UNIT {
                                    let (sx, sy) =
                                        inverse.inverse((f64::from(x) + ox, f64::from(y) + oy));
                                    if sx.is_finite() && sy.is_finite() {
                                        sum +=
                                            u32::from(cov_at(sx.floor() as i64, sy.floor() as i64));
                                    }
                                }
                            }
                            stroke_raster::avg16_u8(sum)
                        } else {
                            let (sx, sy) =
                                inverse.inverse((f64::from(x) + 0.5, f64::from(y) + 0.5));
                            if !sx.is_finite() || !sy.is_finite() {
                                return 0;
                            }
                            let (sx, sy) = (sx - 0.5, sy - 0.5);
                            let (left, top) = (sx.floor() as i64, sy.floor() as i64);
                            let (dx, dy) = (sx - left as f64, sy - top as f64);
                            let w00 = (1.0 - dx) * (1.0 - dy);
                            let w10 = dx * (1.0 - dy);
                            let w01 = (1.0 - dx) * dy;
                            let w11 = dx * dy;
                            let blended = f64::from(cov_at(left, top)) * w00
                                + f64::from(cov_at(left.saturating_add(1), top)) * w10
                                + f64::from(cov_at(left, top.saturating_add(1))) * w01
                                + f64::from(cov_at(left.saturating_add(1), top.saturating_add(1)))
                                    * w11;
                            stroke_raster::coverage_to_u8(blended / 255.0)
                        }
                    },
                )
            })
            .transpose()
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

    pub fn commit_floating(
        &mut self,
        floating: &Image,
        transform: Affine,
        method: Resampling,
    ) -> io::Result<()> {
        let pixels = self.preview_floating(floating, transform, method)?;
        let selection = self.transformed_mask(transform)?;
        let restoring = self
            .restores(floating, transform)
            .map(|restoring| (restoring.cut, restoring.same_layer));
        self.restoring = None;
        let merged = restoring
            .filter(|&(_, same_layer)| !same_layer)
            .and_then(|(cut, _)| Some((cut, soft_cut::source(&self.document, cut)?)));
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
        self.apply_and_record(
            "paste",
            Edit::Restored {
                paste: Box::new(paste),
                edge,
                cut,
            },
        )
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
}
