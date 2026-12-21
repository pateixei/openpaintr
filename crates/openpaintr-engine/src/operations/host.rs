//! The host that runs every entry, whatever its provider: it validates the
//! parameters, runs the reduction, renders tiles of a fixed grid, applies them
//! through the selection's coverage, and commits one history entry.

use std::{
    io,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use openpaintr_core::{
    CancelToken, Document, Pixel, for_each_item_with, for_each_row_with, try_vec_with_capacity,
};

use super::{
    registry::{Operation, OperationId},
    schema::ParamBag,
};
use crate::{
    editor::Editor,
    engine_messages::{
        CARRY_TOO_LARGE, INVALID_OPERATION, INVALID_PREVIEW_SIZE, MISSING_ACTIVE_LAYER,
        REDUCTION_TOO_LARGE, SOURCE_TOO_LARGE, failed, invalid_input,
    },
    selection::{Bounds, Point, Selection},
};

/// Side of the square tiles. Tiles sit on a fixed grid from the canvas origin,
/// so a preview redraws the same tiles that a commit computes.
pub const TILE: u32 = 256;

/// The widest halo an operation may ask for, so that a tile's input stays
/// bounded whatever the provider says.
pub const MAX_HALO: u32 = 1024;

/// Maximum pixels across all declared source regions of one tile or strip call.
pub const MAX_SOURCE_PX: u64 = 4_194_304;

/// Maximum number of declared source rectangles per tile or strip call.
pub const MAX_SOURCE_RECTS: usize = 4096;

/// Maximum carry bytes passed from one ordered strip to the next.
pub const MAX_CARRY_BYTES: usize = 64 * 1024 * 1024;

/// Maximum bytes returned by a single `reduce_tile` call.
pub const MAX_PARTIAL_BYTES: usize = 4 * 1024 * 1024;

/// Maximum aggregate bytes kept across all tile partials before `finish`.
pub const MAX_TOTAL_PARTIALS_BYTES: usize = 64 * 1024 * 1024;

/// Maximum bytes returned by `Reduction::finish`.
pub const MAX_REDUCTION_BYTES: usize = 16 * 1024 * 1024;

/// What an operation knows of the document.
#[derive(Clone, Debug, PartialEq)]
pub struct OperationContext {
    pub size: Point,
    pub dpi_x: f64,
    pub dpi_y: f64,
    pub primary: Pixel,
    pub secondary: Pixel,
    /// The selection's bounds, or `None` without a selection.
    pub selection_bounds: Option<Bounds>,
    pub seed: u64,
}

impl OperationContext {
    pub fn for_editor(editor: &Editor, primary: Pixel, secondary: Pixel, seed: u64) -> Self {
        let size = editor.document.dimensions();
        let (dpi_x, dpi_y) = editor.document.resolution_dpi();
        Self {
            size,
            dpi_x,
            dpi_y,
            primary,
            secondary,
            selection_bounds: editor
                .selection
                .as_ref()
                .and_then(|selection| selection.bounds(size)),
            seed,
        }
    }

    /// The area an operation changes: the selection's bounds within the canvas,
    /// or the whole canvas. `None` when the selection lies outside it.
    pub fn area(&self) -> Option<Bounds> {
        if self.size.0 == 0 || self.size.1 == 0 {
            return None;
        }
        let canvas = ((0, 0), (self.size.0 - 1, self.size.1 - 1));
        match self.selection_bounds {
            Some(bounds) => intersect(bounds, canvas),
            None => Some(canvas),
        }
    }
}

/// How pixels beyond the canvas edge are read into a tile's halo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BorderMode {
    #[default]
    Clamp,
    Mirror,
    Wrap,
    Transparent,
}

/// How tiles or strips are scheduled across the output area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Schedule {
    #[default]
    ParallelTiles,
    OrderedStrips,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderPlan {
    /// Pixels read beyond each side of a tile.
    pub halo: u32,
    pub border: BorderMode,
    pub schedule: Schedule,
}

/// A rectangle in document coordinates declared by an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceRect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// Source pixels for one declared [`SourceRect`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceBlock {
    pub rect: SourceRect,
    pub pixels: Vec<Pixel>,
}

/// The source pixels of one tile: its output area, its halo, and any declared source blocks.
pub struct TileView<'a> {
    /// Top-left canvas pixel of the output area.
    pub origin: Point,
    /// Width and height of the output area.
    pub size: Point,
    pub halo: u32,
    /// `(size.0 + 2 * halo) × (size.1 + 2 * halo)` pixels, row by row.
    pub pixels: &'a [Pixel],
    /// Declared source blocks outside the halo, in declaration order.
    pub sources: &'a [SourceBlock],
}

impl TileView<'_> {
    pub fn input_width(&self) -> u32 {
        self.size.0 + 2 * self.halo
    }

    /// The source pixel at `(x, y)` from the output area's corner; the halo is
    /// at negative coordinates and past the size.
    pub fn at(&self, x: i64, y: i64) -> Pixel {
        let halo = i64::from(self.halo);
        let index = (y + halo) * i64::from(self.input_width()) + x + halo;
        self.pixels[index as usize]
    }
}

/// The parameters and reduction of a run, ready to render any tile.
pub struct Prepared<'a> {
    pub operation: &'a dyn Operation,
    pub ctx: OperationContext,
    pub params: ParamBag,
    pub plan: RenderPlan,
    pub reduction: Option<Vec<u8>>,
}

/// What Repeat applies again.
#[derive(Clone, Debug, PartialEq)]
pub struct LastOperation {
    pub id: OperationId,
    pub params: ParamBag,
    pub seed: u64,
}

impl LastOperation {
    /// Applies this recorded operation again to `editor` using its stored
    /// parameters and seed.
    pub fn apply(
        &self,
        editor: &mut Editor,
        operation: &dyn Operation,
        (primary, secondary): (Pixel, Pixel),
        cancel: &CancelToken,
    ) -> io::Result<Option<LastOperation>> {
        apply_to_editor(
            editor,
            operation,
            (primary, secondary, self.seed),
            &self.params,
            cancel,
        )
    }
}

/// Validates `params` and runs the reduction over the source.
pub fn prepare<'a>(
    operation: &'a dyn Operation,
    ctx: OperationContext,
    params: &ParamBag,
    source: &[Pixel],
    selection: Option<&Selection>,
    cancel: &CancelToken,
) -> io::Result<Prepared<'a>> {
    check_size(ctx.size, source.len())?;
    let params = operation.validate(&ctx, params, cancel)?;
    let plan = operation.plan(&ctx, &params, cancel)?;
    if plan.halo > MAX_HALO {
        return Err(invalid_input(INVALID_OPERATION));
    }
    let reduction = match (operation.reduction(), ctx.area()) {
        (Some(reduction), Some(area)) => {
            let tile_list: Vec<_> = tiles(area).collect();
            let mut slots: Vec<Option<Vec<u8>>> = vec![None; tile_list.len()];
            let abort = AtomicBool::new(false);
            let run_cancel = cancel.child();
            let total_partials = AtomicUsize::new(0);
            let failure = Mutex::new(None);
            for_each_item_with(
                &mut slots,
                || (Vec::new(), Vec::new()),
                |(input, coverage), index, slot| {
                    if abort.load(Ordering::Relaxed) {
                        return;
                    }
                    let (origin, size) = tile_list[index];
                    let outcome = run_cancel.check().and_then(|()| {
                        read_tile(source, ctx.size, origin, size, plan, input)?;
                        let view = TileView {
                            origin,
                            size,
                            halo: plan.halo,
                            pixels: input,
                            sources: &[],
                        };
                        coverage.clear();
                        if let Some(selection) = selection {
                            for y in origin.1..origin.1 + size.1 {
                                coverage.extend(
                                    (origin.0..origin.0 + size.0)
                                        .map(|x| selection.coverage_u8((x, y))),
                                );
                            }
                        }
                        let coverage = selection.map(|_| coverage.as_slice());
                        let partial =
                            reduction.reduce_tile(&ctx, &params, &view, coverage, &run_cancel)?;
                        if partial.len() > MAX_PARTIAL_BYTES {
                            return Err(invalid_input(REDUCTION_TOO_LARGE));
                        }
                        let reserved = total_partials.try_update(
                            Ordering::Relaxed,
                            Ordering::Relaxed,
                            |used| {
                                used.checked_add(partial.len())
                                    .filter(|&sum| sum <= MAX_TOTAL_PARTIALS_BYTES)
                            },
                        );
                        if reserved.is_err() {
                            return Err(invalid_input(REDUCTION_TOO_LARGE));
                        }
                        Ok(partial)
                    });
                    match outcome {
                        Ok(partial) => *slot = Some(partial),
                        Err(error) => {
                            // Record the root-cause failure before cancelling siblings so
                            // sibling cancellation errors cannot mask the original error.
                            failure
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .get_or_insert(error);
                            abort.store(true, Ordering::Relaxed);
                            run_cancel.cancel();
                        }
                    }
                },
            );
            if let Some(error) = failure.into_inner().unwrap_or_else(PoisonError::into_inner) {
                return Err(error);
            }
            cancel.check()?;
            let partials: Vec<Vec<u8>> = slots.into_iter().flatten().collect();
            let finished = reduction.finish(&ctx, &params, partials, cancel)?;
            if finished.len() > MAX_REDUCTION_BYTES {
                return Err(invalid_input(REDUCTION_TOO_LARGE));
            }
            Some(finished)
        }
        (None, Some(_)) => operation.precompute(&ctx, &params)?,
        (_, None) => None,
    };
    Ok(Prepared {
        operation,
        ctx,
        params,
        plan,
        reduction,
    })
}

impl Prepared<'_> {
    /// Renders every tile of `area` that the operation changes into `out`, a
    /// whole layer that starts as a copy of `source`.
    pub fn render(
        &self,
        source: &[Pixel],
        selection: Option<&Selection>,
        area: Bounds,
        out: &mut [Pixel],
        cancel: &CancelToken,
    ) -> io::Result<()> {
        check_size(self.ctx.size, source.len())?;
        check_size(self.ctx.size, out.len())?;
        let Some(area) = self.ctx.area().and_then(|own| intersect(area, own)) else {
            return Ok(());
        };
        if self.plan.schedule == Schedule::OrderedStrips {
            // Each strip depends on every strip above it, so strips always
            // cover the operation's whole area, whatever part was asked for.
            let Some(own) = self.ctx.area() else {
                return Ok(());
            };
            return self.render_strips(source, selection, own, out, cancel);
        }
        let width = self.ctx.size.0 as usize;
        let abort = AtomicBool::new(false);
        let run_cancel = cancel.child();
        let failure = Mutex::new(None);
        for_each_row_with(
            out,
            width * TILE as usize,
            || (Vec::new(), Vec::new()),
            |(input, result), band, rows| {
                if abort.load(Ordering::Relaxed) {
                    return;
                }
                let top = band as u32 * TILE;
                let band_area = (
                    (area.0.0, area.0.1.max(top)),
                    (area.1.0, area.1.1.min(top + TILE - 1)),
                );
                if band_area.0.1 > band_area.1.1 {
                    return;
                }
                for (origin, size) in tiles(band_area) {
                    if abort.load(Ordering::Relaxed) {
                        return;
                    }
                    let outcome = run_cancel.check().and_then(|()| {
                        self.render_tile(
                            source,
                            selection,
                            origin,
                            size,
                            input,
                            result,
                            rows,
                            top,
                            &run_cancel,
                        )
                    });
                    if let Err(error) = outcome {
                        // Record the root-cause failure before cancelling siblings so
                        // sibling cancellation errors cannot mask the original error.
                        failure
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .get_or_insert(error);
                        abort.store(true, Ordering::Relaxed);
                        run_cancel.cancel();
                        return;
                    }
                }
            },
        );
        match failure.into_inner().unwrap_or_else(PoisonError::into_inner) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn render_strips(
        &self,
        source: &[Pixel],
        selection: Option<&Selection>,
        area: Bounds,
        out: &mut [Pixel],
        cancel: &CancelToken,
    ) -> io::Result<()> {
        let width = self.ctx.size.0 as usize;
        let mut input = Vec::new();
        let mut result = Vec::new();
        let mut carry: Option<Vec<u8>> = None;
        // Strips of `TILE` rows from the top of the area, so that the result
        // does not depend on where the area sits on the canvas grid.
        for y0 in (area.0.1..=area.1.1).step_by(TILE as usize) {
            cancel.check()?;
            let y1 = area.1.1.min(y0 + TILE - 1);
            let origin = (area.0.0, y0);
            let size = (area.1.0 - area.0.0 + 1, y1 - y0 + 1);
            read_tile(source, self.ctx.size, origin, size, self.plan, &mut input)?;
            let sources = match self.read_source_regions(source, origin, size, cancel)? {
                Regions::Ready(sources) => sources,
                Regions::OverBudget => return Err(invalid_input(SOURCE_TOO_LARGE)),
            };
            let view = TileView {
                origin,
                size,
                halo: self.plan.halo,
                pixels: &input,
                sources: &sources,
            };
            let out_len = size.0 as usize * size.1 as usize;
            result.clear();
            result
                .try_reserve(out_len)
                .map_err(|_| openpaintr_core::out_of_memory())?;
            result.resize(out_len, Pixel::default());
            let next_carry = self.operation.render_strip(
                &self.ctx,
                &self.params,
                self.reduction.as_deref(),
                &view,
                carry.as_deref(),
                &mut result,
                cancel,
            )?;
            if next_carry.len() > MAX_CARRY_BYTES {
                return Err(invalid_input(CARRY_TOO_LARGE));
            }
            carry = Some(next_carry);
            composite_tile(source, width, selection, origin, size, &result, out, 0);
        }
        Ok(())
    }

    fn read_source_regions(
        &self,
        source: &[Pixel],
        origin: Point,
        size: Point,
        cancel: &CancelToken,
    ) -> io::Result<Regions> {
        let rects = self.operation.source_regions(
            &self.ctx,
            &self.params,
            origin,
            size,
            self.plan.halo,
            cancel,
        )?;
        if rects.is_empty() {
            return Ok(Regions::Ready(Vec::new()));
        }
        if !within_source_budget(&rects) {
            return Ok(Regions::OverBudget);
        }
        let mut blocks = Vec::new();
        blocks
            .try_reserve(rects.len())
            .map_err(|_| openpaintr_core::out_of_memory())?;
        for rect in rects {
            let mut pixels = Vec::new();
            read_rect(
                source,
                self.ctx.size,
                i64::from(rect.x),
                i64::from(rect.y),
                i64::from(rect.w),
                i64::from(rect.h),
                self.plan.border,
                &mut pixels,
            )?;
            blocks.push(SourceBlock { rect, pixels });
        }
        Ok(Regions::Ready(blocks))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tile(
        &self,
        source: &[Pixel],
        selection: Option<&Selection>,
        origin: Point,
        size: Point,
        input: &mut Vec<Pixel>,
        result: &mut Vec<Pixel>,
        rows: &mut [Pixel],
        top: u32,
        cancel: &CancelToken,
    ) -> io::Result<()> {
        let sources = match self.read_source_regions(source, origin, size, cancel)? {
            Regions::Ready(sources) => sources,
            Regions::OverBudget => {
                if size.0 <= 1 && size.1 <= 1 {
                    return Err(invalid_input(SOURCE_TOO_LARGE));
                }
                let left_w = size.0 / 2;
                let right_w = size.0 - left_w;
                let top_h = size.1 / 2;
                let bottom_h = size.1 - top_h;
                let quarters = [
                    (origin, (left_w, top_h)),
                    ((origin.0 + left_w, origin.1), (right_w, top_h)),
                    ((origin.0, origin.1 + top_h), (left_w, bottom_h)),
                    ((origin.0 + left_w, origin.1 + top_h), (right_w, bottom_h)),
                ];
                for (sub_origin, sub_size) in quarters {
                    if sub_size.0 == 0 || sub_size.1 == 0 {
                        continue;
                    }
                    cancel.check()?;
                    self.render_tile(
                        source, selection, sub_origin, sub_size, input, result, rows, top, cancel,
                    )?;
                }
                return Ok(());
            }
        };
        read_tile(source, self.ctx.size, origin, size, self.plan, input)?;
        let view = TileView {
            origin,
            size,
            halo: self.plan.halo,
            pixels: input,
            sources: &sources,
        };
        let out_len = size.0 as usize * size.1 as usize;
        result.clear();
        result
            .try_reserve(out_len)
            .map_err(|_| openpaintr_core::out_of_memory())?;
        result.resize(out_len, Pixel::default());
        self.operation.render_tile(
            &self.ctx,
            &self.params,
            self.reduction.as_deref(),
            &view,
            result,
            cancel,
        )?;
        let width = self.ctx.size.0 as usize;
        composite_tile(source, width, selection, origin, size, result, rows, top);
        Ok(())
    }
}

enum Regions {
    Ready(Vec<SourceBlock>),
    OverBudget,
}

fn within_source_budget(rects: &[SourceRect]) -> bool {
    if rects.len() > MAX_SOURCE_RECTS {
        return false;
    }
    let mut total_px = 0_u64;
    for rect in rects {
        let area = u64::from(rect.w) * u64::from(rect.h);
        let Some(next) = total_px.checked_add(area) else {
            return false;
        };
        if next > MAX_SOURCE_PX {
            return false;
        }
        total_px = next;
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn composite_tile(
    source: &[Pixel],
    canvas_width: usize,
    selection: Option<&Selection>,
    origin: Point,
    size: Point,
    result: &[Pixel],
    rows: &mut [Pixel],
    top: u32,
) {
    let tile_width = size.0 as usize;
    for y in 0..size.1 {
        let start = (origin.1 + y - top) as usize * canvas_width + origin.0 as usize;
        let row = &mut rows[start..start + tile_width];
        let adjusted = &result[y as usize * tile_width..][..tile_width];
        let Some(selection) = selection else {
            row.copy_from_slice(adjusted);
            continue;
        };
        let source_start = (origin.1 + y) as usize * canvas_width + origin.0 as usize;
        let original = &source[source_start..source_start + tile_width];
        for (x, pixel) in row.iter_mut().enumerate() {
            // Full coverage keeps the result exactly, including the color of
            // transparent pixels; partial coverage interpolates.
            *pixel = match selection.coverage_u8((origin.0 + x as u32, origin.1 + y)) {
                0 => continue,
                255 => adjusted[x],
                coverage => interpolate(original[x], adjusted[x], coverage),
            };
        }
    }
}

/// The whole layer after applying `operation` to `source`.
pub fn apply(
    operation: &dyn Operation,
    ctx: OperationContext,
    params: &ParamBag,
    source: &[Pixel],
    selection: Option<&Selection>,
    cancel: &CancelToken,
) -> io::Result<Vec<Pixel>> {
    apply_with_params(operation, ctx, params, source, selection, cancel).map(|(out, _)| out)
}

fn apply_with_params(
    operation: &dyn Operation,
    ctx: OperationContext,
    params: &ParamBag,
    source: &[Pixel],
    selection: Option<&Selection>,
    cancel: &CancelToken,
) -> io::Result<(Vec<Pixel>, ParamBag)> {
    let prepared = prepare(operation, ctx, params, source, selection, cancel)?;
    let mut out = try_vec_with_capacity(source.len())?;
    out.extend_from_slice(source);
    if let Some(area) = prepared.ctx.area() {
        prepared.render(source, selection, area, &mut out, cancel)?;
    }
    Ok((out, prepared.params))
}

/// Applies `operation` to the editor's active layer and selection as one
/// history entry, and returns what Repeat needs, or `None` when nothing changed.
pub fn apply_to_editor(
    editor: &mut Editor,
    operation: &dyn Operation,
    (primary, secondary, seed): (Pixel, Pixel, u64),
    params: &ParamBag,
    cancel: &CancelToken,
) -> io::Result<Option<LastOperation>> {
    let ctx = OperationContext::for_editor(editor, primary, secondary, seed);
    let descriptor = operation.descriptor();
    let source = editor.active_pixels()?;
    let prepared = prepare(
        operation,
        ctx,
        params,
        source,
        editor.selection.as_ref(),
        cancel,
    )?;
    let Some(area) = prepared.ctx.area() else {
        return Ok(None);
    };
    let mut after = try_vec_with_capacity(source.len())?;
    after.extend_from_slice(source);
    prepared.render(source, editor.selection.as_ref(), area, &mut after, cancel)?;
    let validated = prepared.params;
    let label = crate::editor::HistoryLabel::for_operation(
        descriptor.id.as_str(),
        descriptor.label_key.as_ref(),
        descriptor.kind,
    );
    let changed = editor.commit_layer_preview(after, label)?;
    Ok(
        (changed && descriptor.supports_repeat).then(|| LastOperation {
            id: descriptor.id.clone(),
            params: validated,
            seed,
        }),
    )
}

/// Applies `operation` to one layer of `document`, or to every layer, without
/// a selection, through the same host as the interface: the command line's
/// way of running an entry.
pub fn apply_to_document(
    operation: &dyn Operation,
    document: &mut Document,
    layer: Option<usize>,
    (primary, secondary, seed): (Pixel, Pixel, u64),
    params: &ParamBag,
    cancel: &CancelToken,
) -> io::Result<()> {
    let size = document.dimensions();
    let (dpi_x, dpi_y) = document.resolution_dpi();
    let count = document.layer_count();
    let layers = match layer {
        Some(layer) if layer >= count => {
            // The core's own error for a layer that does not exist.
            return document.layer_pixels_mut(layer).map(|_| ());
        }
        Some(layer) => layer..=layer,
        None => 0..=count.saturating_sub(1),
    };
    for index in layers {
        let ctx = OperationContext {
            size,
            dpi_x,
            dpi_y,
            primary,
            secondary,
            selection_bounds: None,
            seed,
        };
        let source = document
            .layer_pixels(index)
            .ok_or_else(|| failed(MISSING_ACTIVE_LAYER))?;
        let after = apply(operation, ctx, params, source, None, cancel)?;
        document.swap_layer_pixels(index, &mut after.into())?;
    }
    Ok(())
}

/// `original` moved toward `adjusted` by `coverage` out of 255, with
/// premultiplied alpha. Results are truncated, as Paint.NET 5.2 blends an
/// adjustment at the edge of a selection.
fn interpolate(original: Pixel, adjusted: Pixel, coverage: u8) -> Pixel {
    let new = u32::from(coverage);
    let old_alpha = u32::from(original.0[3]) * (255 - new);
    let new_alpha = u32::from(adjusted.0[3]) * new;
    let total = old_alpha + new_alpha;
    // Less than one level of alpha is none.
    if total < 255 {
        return Pixel::default();
    }
    let channel = |i: usize| {
        let sum = u32::from(original.0[i]) * old_alpha + u32::from(adjusted.0[i]) * new_alpha;
        (sum / total) as u8
    };
    Pixel([channel(0), channel(1), channel(2), (total / 255) as u8])
}

fn check_size(size: Point, len: usize) -> io::Result<()> {
    if size.0 == 0 || size.1 == 0 || len != size.0 as usize * size.1 as usize {
        return Err(invalid_input(INVALID_PREVIEW_SIZE));
    }
    Ok(())
}

fn intersect(a: Bounds, b: Bounds) -> Option<Bounds> {
    let min = (a.0.0.max(b.0.0), a.0.1.max(b.0.1));
    let max = (a.1.0.min(b.1.0), a.1.1.min(b.1.1));
    (min.0 <= max.0 && min.1 <= max.1).then_some((min, max))
}

/// The parts of `area` in each grid tile, row by row, as origin and size.
fn tiles((min, max): Bounds) -> impl Iterator<Item = (Point, Point)> {
    let columns = (min.0 / TILE)..=(max.0 / TILE);
    ((min.1 / TILE)..=(max.1 / TILE)).flat_map(move |row| {
        columns.clone().map(move |column| {
            let x0 = (column * TILE).max(min.0);
            let y0 = (row * TILE).max(min.1);
            let x1 = (column * TILE + TILE - 1).min(max.0);
            let y1 = (row * TILE + TILE - 1).min(max.1);
            ((x0, y0), (x1 - x0 + 1, y1 - y0 + 1))
        })
    })
}

/// Fills `input` with the tile and its halo, extending the canvas edge as the
/// plan says.
fn read_tile(
    source: &[Pixel],
    canvas: Point,
    origin: Point,
    size: Point,
    plan: RenderPlan,
    input: &mut Vec<Pixel>,
) -> io::Result<()> {
    let halo = i64::from(plan.halo);
    let width = i64::from(size.0) + 2 * halo;
    let height = i64::from(size.1) + 2 * halo;
    let left = i64::from(origin.0) - halo;
    let top = i64::from(origin.1) - halo;
    read_rect(source, canvas, left, top, width, height, plan.border, input)
}

#[allow(clippy::too_many_arguments)]
fn read_rect(
    source: &[Pixel],
    canvas: Point,
    left: i64,
    top: i64,
    width: i64,
    height: i64,
    border: BorderMode,
    out: &mut Vec<Pixel>,
) -> io::Result<()> {
    out.clear();
    if width <= 0 || height <= 0 {
        return Ok(());
    }
    let count = usize::try_from(width * height).map_err(|_| openpaintr_core::out_of_memory())?;
    out.try_reserve(count)
        .map_err(|_| openpaintr_core::out_of_memory())?;
    if left >= 0
        && top >= 0
        && left + width <= i64::from(canvas.0)
        && top + height <= i64::from(canvas.1)
    {
        for y in top..top + height {
            let start = y as usize * canvas.0 as usize + left as usize;
            out.extend_from_slice(&source[start..start + width as usize]);
        }
        return Ok(());
    }
    for y in 0..height {
        let cy = top + y;
        for x in 0..width {
            let cx = left + x;
            let pixel = match (edge(cx, canvas.0, border), edge(cy, canvas.1, border)) {
                (Some(sx), Some(sy)) => source[sy as usize * canvas.0 as usize + sx as usize],
                _ => Pixel::default(),
            };
            out.push(pixel);
        }
    }
    Ok(())
}

/// The canvas coordinate read for `at`, or `None` for a transparent border.
fn edge(at: i64, len: u32, border: BorderMode) -> Option<i64> {
    let len = i64::from(len);
    if (0..len).contains(&at) {
        return Some(at);
    }
    match border {
        BorderMode::Clamp => Some(at.clamp(0, len - 1)),
        BorderMode::Wrap => Some(at.rem_euclid(len)),
        BorderMode::Mirror => {
            let period = 2 * len;
            let folded = at.rem_euclid(period);
            Some(if folded < len {
                folded
            } else {
                period - 1 - folded
            })
        }
        BorderMode::Transparent => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use openpaintr_core::Document;

    use super::*;
    use crate::{
        operations::{
            registry::{
                DefaultShortcuts, DialogKind, OperationDescriptor, OperationKind, Reduction,
            },
            schema::UiSchema,
        },
        selection::Shape,
    };

    fn ctx(size: Point) -> OperationContext {
        OperationContext {
            size,
            dpi_x: 96.0,
            dpi_y: 96.0,
            primary: Pixel([0, 0, 0, 255]),
            secondary: Pixel([255, 255, 255, 255]),
            selection_bounds: None,
            seed: 0,
        }
    }

    fn gradient(size: Point) -> Vec<Pixel> {
        (0..size.1)
            .flat_map(|y| (0..size.0).map(move |x| Pixel([x as u8, y as u8, (x ^ y) as u8, 200])))
            .collect()
    }

    /// Writes the mean of each pixel's horizontal neighbors, read through the
    /// halo, and counts how many tiles the reduction saw.
    struct Neighbors {
        descriptor: OperationDescriptor,
        schema: UiSchema,
        border: BorderMode,
    }

    impl Neighbors {
        fn new(border: BorderMode) -> Self {
            Self {
                descriptor: OperationDescriptor {
                    id: OperationId::native("test.neighbors"),
                    label_key: "test".into(),
                    kind: OperationKind::Effect,
                    category_key: None,
                    shortcut_action: None,
                    shortcuts: DefaultShortcuts::default(),
                    dialog: DialogKind::None,
                    supports_repeat: true,
                    order: 0,
                },
                schema: UiSchema::default(),
                border,
            }
        }
    }

    impl Reduction for Neighbors {
        fn reduce_tile(
            &self,
            _: &OperationContext,
            _: &ParamBag,
            src: &TileView<'_>,
            _: Option<&[u8]>,
            _: &CancelToken,
        ) -> io::Result<Vec<u8>> {
            Ok(vec![u8::from(src.size.0 > 0)])
        }

        fn finish(
            &self,
            _: &OperationContext,
            _: &ParamBag,
            partials: Vec<Vec<u8>>,
            _: &CancelToken,
        ) -> io::Result<Vec<u8>> {
            Ok(vec![partials.len() as u8])
        }
    }

    impl Operation for Neighbors {
        fn descriptor(&self) -> &OperationDescriptor {
            &self.descriptor
        }

        fn schema(&self) -> &UiSchema {
            &self.schema
        }

        fn plan(
            &self,
            _: &OperationContext,
            _: &ParamBag,
            _: &CancelToken,
        ) -> io::Result<RenderPlan> {
            Ok(RenderPlan {
                halo: 1,
                border: self.border,
                schedule: Schedule::ParallelTiles,
            })
        }

        fn reduction(&self) -> Option<&dyn Reduction> {
            Some(self)
        }

        fn render_tile(
            &self,
            _: &OperationContext,
            _: &ParamBag,
            reduction: Option<&[u8]>,
            src: &TileView<'_>,
            out: &mut [Pixel],
            _: &CancelToken,
        ) -> io::Result<()> {
            let tiles = reduction.map_or(0, |bytes| bytes[0]);
            for y in 0..src.size.1 {
                for x in 0..src.size.0 {
                    let (x, y) = (i64::from(x), i64::from(y));
                    let left = src.at(x - 1, y).0[0];
                    let right = src.at(x + 1, y).0[0];
                    out[(y * i64::from(src.size.0) + x) as usize] = Pixel([
                        ((u16::from(left) + u16::from(right)) / 2) as u8,
                        tiles,
                        0,
                        255,
                    ]);
                }
            }
            Ok(())
        }
    }

    fn expected_neighbors(
        source: &[Pixel],
        size: Point,
        border: BorderMode,
        tiles: u8,
    ) -> Vec<Pixel> {
        let mut out = Vec::new();
        for y in 0..size.1 {
            for x in 0..size.0 {
                let read = |at: i64| {
                    edge(at, size.0, border)
                        .map_or(0, |sx| source[(y * size.0) as usize + sx as usize].0[0])
                };
                let mean =
                    (u16::from(read(i64::from(x) - 1)) + u16::from(read(i64::from(x) + 1))) / 2;
                out.push(Pixel([mean as u8, tiles, 0, 255]));
            }
        }
        out
    }

    #[test]
    fn tiles_cover_the_area_once_on_a_fixed_grid() {
        let area = ((10, 250), (600, 520));
        let mut count = 0_u64;
        for ((x, y), (w, h)) in tiles(area) {
            assert!(x == 10 || x % TILE == 0);
            assert!(y == 250 || y % TILE == 0);
            assert!(x + w <= 601 && y + h <= 521);
            count += u64::from(w) * u64::from(h);
        }
        assert_eq!(count, 591 * 271);
        assert_eq!(tiles(area).count(), 3 * 3);
    }

    #[test]
    fn halos_follow_every_border_mode_across_tile_edges() -> io::Result<()> {
        let size = (300, 3);
        let source = gradient(size);
        for border in [
            BorderMode::Clamp,
            BorderMode::Mirror,
            BorderMode::Wrap,
            BorderMode::Transparent,
        ] {
            let operation = Neighbors::new(border);
            let out = apply(
                &operation,
                ctx(size),
                &ParamBag::new(),
                &source,
                None,
                &CancelToken::default(),
            )?;
            assert_eq!(
                out,
                expected_neighbors(&source, size, border, 2),
                "{border:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn interpolation_truncates_and_weighs_color_by_alpha() {
        let black = Pixel([0, 0, 0, 255]);
        // 100 x 100 / 255 = 39.2, 200 x 100 / 255 = 78.4, and 128 x 100 / 255
        // = 50.2, all truncated; 255 x 128 / 255 is exact.
        assert_eq!(
            interpolate(black, Pixel([100, 200, 128, 255]), 100),
            Pixel([39, 78, 50, 255])
        );
        assert_eq!(
            interpolate(black, Pixel([255, 255, 255, 255]), 128),
            Pixel([128, 128, 128, 255])
        );
        // A transparent original gives no color.
        let clear = Pixel([9, 9, 9, 0]);
        assert_eq!(
            interpolate(clear, Pixel([255, 255, 255, 255]), 128),
            Pixel([255, 255, 255, 128])
        );
        assert_eq!(
            interpolate(clear, Pixel([1, 1, 1, 1]), 100),
            Pixel::default()
        );
    }

    #[test]
    fn partial_selection_coverage_interpolates_and_truncates() -> io::Result<()> {
        let size = (40, 30);
        let source = gradient(size);
        let selection = Selection::new(Shape::Ellipse, (5, 4), (30, 25));
        let operation = Neighbors::new(BorderMode::Clamp);
        let mut context = ctx(size);
        context.selection_bounds = selection.bounds(size);
        let out = apply(
            &operation,
            context,
            &ParamBag::new(),
            &source,
            Some(&selection),
            &CancelToken::default(),
        )?;
        let full = expected_neighbors(&source, size, BorderMode::Clamp, 1);
        let mut partial = 0;
        for y in 0..size.1 {
            for x in 0..size.0 {
                let index = (y * size.0 + x) as usize;
                let coverage = selection.coverage_u8((x, y));
                let expected = interpolate(source[index], full[index], coverage);
                assert_eq!(
                    out[index],
                    if coverage == 0 {
                        source[index]
                    } else {
                        expected
                    }
                );
                partial += usize::from(!matches!(coverage, 0 | 255));
            }
        }
        assert!(partial > 0, "the ellipse has an antialiased edge");
        Ok(())
    }

    #[test]
    fn results_do_not_depend_on_threads_and_cancel_stops_the_run() -> io::Result<()> {
        let size = (700, 600);
        let source = gradient(size);
        let operation = Neighbors::new(BorderMode::Mirror);
        let out = apply(
            &operation,
            ctx(size),
            &ParamBag::new(),
            &source,
            None,
            &CancelToken::default(),
        )?;
        assert_eq!(
            out,
            expected_neighbors(&source, size, BorderMode::Mirror, 9)
        );
        let cancel = CancelToken::default();
        cancel.cancel();
        assert!(
            apply(
                &operation,
                ctx(size),
                &ParamBag::new(),
                &source,
                None,
                &cancel
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn a_rendered_area_changes_only_its_tiles() -> io::Result<()> {
        let size = (600, 300);
        let source = gradient(size);
        let operation = Neighbors::new(BorderMode::Clamp);
        let cancel = CancelToken::default();
        let prepared = prepare(
            &operation,
            ctx(size),
            &ParamBag::new(),
            &source,
            None,
            &cancel,
        )?;
        let mut out = source.clone();
        prepared.render(&source, None, ((300, 10), (310, 20)), &mut out, &cancel)?;
        for (index, (after, before)) in out.iter().zip(&source).enumerate() {
            let (x, y) = (index as u32 % size.0, index as u32 / size.0);
            if !(300..=310).contains(&x) || !(10..=20).contains(&y) {
                assert_eq!(after, before);
            }
        }
        Ok(())
    }

    #[test]
    fn applying_to_an_editor_records_one_history_entry() -> io::Result<()> {
        let mut editor = Editor::new(Document::new(4, 3)?);
        let operation: Arc<dyn Operation> = Arc::new(Neighbors::new(BorderMode::Clamp));
        let last = apply_to_editor(
            &mut editor,
            operation.as_ref(),
            (Pixel::default(), Pixel::default(), 0),
            &ParamBag::new(),
            &CancelToken::default(),
        )?;
        assert_eq!(
            last.as_ref().map(|last| (&last.id, last.seed)),
            Some((&OperationId::native("test.neighbors"), 0))
        );
        assert_eq!(editor.history().collect::<Vec<_>>(), ["test"]);
        Ok(())
    }

    /// Writes a fixed pixel, and cancels the run from its first tile.
    struct Constant {
        descriptor: OperationDescriptor,
        schema: UiSchema,
        pixel: Pixel,
        halo: u32,
        cancel: Option<Arc<CancelToken>>,
    }

    impl Constant {
        fn new(pixel: Pixel) -> Self {
            let mut descriptor = Neighbors::new(BorderMode::Clamp).descriptor;
            descriptor.id = OperationId::native("test.constant");
            Self {
                descriptor,
                schema: UiSchema::default(),
                pixel,
                halo: 0,
                cancel: None,
            }
        }
    }

    impl Operation for Constant {
        fn descriptor(&self) -> &OperationDescriptor {
            &self.descriptor
        }

        fn schema(&self) -> &UiSchema {
            &self.schema
        }

        fn plan(
            &self,
            _: &OperationContext,
            _: &ParamBag,
            _: &CancelToken,
        ) -> io::Result<RenderPlan> {
            Ok(RenderPlan {
                halo: self.halo,
                border: BorderMode::Clamp,
                schedule: Schedule::ParallelTiles,
            })
        }

        fn render_tile(
            &self,
            _: &OperationContext,
            _: &ParamBag,
            _: Option<&[u8]>,
            _: &TileView<'_>,
            out: &mut [Pixel],
            _: &CancelToken,
        ) -> io::Result<()> {
            if let Some(cancel) = &self.cancel {
                cancel.cancel();
            }
            out.fill(self.pixel);
            Ok(())
        }
    }

    #[test]
    fn a_selection_past_the_canvas_changes_only_pixels_inside_both() -> io::Result<()> {
        let size = (10, 4);
        let source = gradient(size);
        let selection = Selection::new(Shape::Rectangle, (8, 0), (12, 1));
        let mut context = ctx(size);
        context.selection_bounds = selection.bounds(size);
        let black = Pixel([0, 0, 0, 255]);
        let out = apply(
            &Constant::new(black),
            context,
            &ParamBag::new(),
            &source,
            Some(&selection),
            &CancelToken::default(),
        )?;
        for (index, (after, before)) in out.iter().zip(&source).enumerate() {
            let (x, y) = (index as u32 % size.0, index as u32 / size.0);
            let inside = x >= 8 && y <= 1;
            assert_eq!(*after, if inside { black } else { *before }, "({x}, {y})");
        }
        Ok(())
    }

    #[test]
    fn full_selection_coverage_keeps_the_color_of_transparent_results() -> io::Result<()> {
        let size = (6, 6);
        let source = gradient(size);
        let selection = Selection::new(Shape::Rectangle, (1, 1), (4, 4));
        let mut context = ctx(size);
        context.selection_bounds = selection.bounds(size);
        let clear = Pixel([12, 34, 56, 0]);
        let out = apply(
            &Constant::new(clear),
            context,
            &ParamBag::new(),
            &source,
            Some(&selection),
            &CancelToken::default(),
        )?;
        assert_eq!(out[2 * 6 + 2], clear);
        assert_eq!(out[0], source[0]);
        Ok(())
    }

    #[test]
    fn cancelling_while_tiles_render_stops_with_an_error() {
        let size = (1024, 300);
        let source = gradient(size);
        let cancel = Arc::new(CancelToken::default());
        let mut operation = Constant::new(Pixel([1, 2, 3, 255]));
        operation.cancel = Some(cancel.clone());
        let result = apply(
            &operation,
            ctx(size),
            &ParamBag::new(),
            &source,
            None,
            &cancel,
        );
        assert!(result.is_err());
    }

    #[test]
    fn halos_wider_than_the_limit_are_refused() {
        let size = (8, 8);
        let mut operation = Constant::new(Pixel::default());
        operation.halo = MAX_HALO + 1;
        let result = apply(
            &operation,
            ctx(size),
            &ParamBag::new(),
            &gradient(size),
            None,
            &CancelToken::default(),
        );
        assert_eq!(
            result.map(|_| ()).map_err(|error| error.kind()),
            Err(io::ErrorKind::InvalidInput)
        );
    }

    #[test]
    fn documents_apply_to_one_layer_or_every_layer() -> io::Result<()> {
        let mut document = Document::new(5, 4)?;
        let top = document.add_layer("Top")?;
        let white = Pixel([255, 255, 255, 255]);
        let operation = Constant::new(white);
        let colors = (Pixel::default(), Pixel::default(), 0);
        let cancel = CancelToken::default();
        apply_to_document(
            &operation,
            &mut document,
            Some(top),
            colors,
            &ParamBag::new(),
            &cancel,
        )?;
        assert!(
            document
                .layer_pixels(top)
                .unwrap()
                .iter()
                .all(|&pixel| pixel == white)
        );
        assert!(
            document
                .layer_pixels(0)
                .unwrap()
                .iter()
                .all(|&pixel| pixel != white)
        );
        apply_to_document(
            &operation,
            &mut document,
            None,
            colors,
            &ParamBag::new(),
            &cancel,
        )?;
        assert!(
            document
                .layer_pixels(0)
                .unwrap()
                .iter()
                .all(|&pixel| pixel == white)
        );
        for layer in [2, usize::MAX] {
            let params = ParamBag::new();
            let missing = apply_to_document(
                &operation,
                &mut document,
                Some(layer),
                colors,
                &params,
                &cancel,
            );
            assert!(missing.is_err(), "layer {layer}");
        }
        Ok(())
    }

    #[test]
    fn context_carries_document_resolution_dpi() -> io::Result<()> {
        let mut document =
            Document::from_pixels(4, 3, vec![Pixel::default(); 12], Some((300.0, 150.0)))?;
        let editor = Editor::new(document.snapshot()?);
        let ctx = OperationContext::for_editor(&editor, Pixel::default(), Pixel::default(), 0);
        assert_eq!((ctx.dpi_x, ctx.dpi_y), (300.0, 150.0));

        struct DpiCapture {
            descriptor: OperationDescriptor,
            schema: UiSchema,
            seen: Mutex<Option<(f64, f64)>>,
        }

        impl Operation for DpiCapture {
            fn descriptor(&self) -> &OperationDescriptor {
                &self.descriptor
            }

            fn schema(&self) -> &UiSchema {
                &self.schema
            }

            fn render_tile(
                &self,
                ctx: &OperationContext,
                _: &ParamBag,
                _: Option<&[u8]>,
                src: &TileView<'_>,
                out: &mut [Pixel],
                _: &CancelToken,
            ) -> io::Result<()> {
                *self.seen.lock().unwrap() = Some((ctx.dpi_x, ctx.dpi_y));
                out.copy_from_slice(src.pixels);
                Ok(())
            }
        }

        let op = DpiCapture {
            descriptor: Constant::new(Pixel::default()).descriptor,
            schema: UiSchema::default(),
            seen: Mutex::new(None),
        };
        apply_to_document(
            &op,
            &mut document,
            None,
            (Pixel::default(), Pixel::default(), 0),
            &ParamBag::new(),
            &CancelToken::default(),
        )?;
        assert_eq!(*op.seen.lock().unwrap(), Some((300.0, 150.0)));
        Ok(())
    }

    #[test]
    fn repeat_through_last_operation_reuses_the_stored_seed() -> io::Result<()> {
        struct Seeded {
            descriptor: OperationDescriptor,
            schema: UiSchema,
        }

        impl Operation for Seeded {
            fn descriptor(&self) -> &OperationDescriptor {
                &self.descriptor
            }

            fn schema(&self) -> &UiSchema {
                &self.schema
            }

            fn render_tile(
                &self,
                ctx: &OperationContext,
                _: &ParamBag,
                _: Option<&[u8]>,
                _: &TileView<'_>,
                out: &mut [Pixel],
                _: &CancelToken,
            ) -> io::Result<()> {
                let pixel = Pixel([
                    (ctx.seed & 0xff) as u8,
                    ((ctx.seed >> 8) & 0xff) as u8,
                    ((ctx.seed >> 16) & 0xff) as u8,
                    255,
                ]);
                out.fill(pixel);
                Ok(())
            }
        }

        let mut descriptor = Constant::new(Pixel::default()).descriptor;
        descriptor.id = OperationId::new("org.example.seeded");
        let operation: Arc<dyn Operation> = Arc::new(Seeded {
            descriptor,
            schema: UiSchema::default(),
        });

        let mut document = Document::new(4, 3)?;
        let second = document.add_layer("Second")?;
        let mut editor = Editor::new(document);
        let seed = 0x12_34_56;
        let cancel = CancelToken::default();

        let last = apply_to_editor(
            &mut editor,
            operation.as_ref(),
            (Pixel::default(), Pixel::default(), seed),
            &ParamBag::new(),
            &cancel,
        )?
        .expect("seeded operation records LastOperation");
        assert_eq!(last.seed, seed);
        let first_pixels = editor.active_pixels()?.to_vec();

        let zero_out = apply(
            operation.as_ref(),
            ctx((4, 3)),
            &ParamBag::new(),
            &[Pixel::default(); 12],
            None,
            &cancel,
        )?;
        assert_ne!(first_pixels, zero_out);

        editor.selected = second;
        let repeated = last.apply(
            &mut editor,
            operation.as_ref(),
            (Pixel::default(), Pixel::default()),
            &cancel,
        )?;
        assert_eq!(repeated, Some(last));
        assert_eq!(editor.active_pixels()?, first_pixels.as_slice());
        Ok(())
    }

    fn test_descriptor(id: &'static str) -> OperationDescriptor {
        OperationDescriptor {
            id: OperationId::native(id),
            label_key: "test".into(),
            kind: OperationKind::Effect,
            category_key: Some("test".into()),
            shortcut_action: None,
            shortcuts: DefaultShortcuts::default(),
            dialog: DialogKind::None,
            supports_repeat: true,
            order: 0,
        }
    }

    fn diagnostic_key(error: &io::Error) -> Option<&'static str> {
        error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<openpaintr_core::Diagnostic>())
            .map(openpaintr_core::Diagnostic::key)
    }

    #[test]
    fn declared_source_regions_read_far_pixels_with_border_modes() -> io::Result<()> {
        struct FarMirror {
            descriptor: OperationDescriptor,
            schema: UiSchema,
            border: BorderMode,
            shift_x: i32,
        }

        impl Operation for FarMirror {
            fn descriptor(&self) -> &OperationDescriptor {
                &self.descriptor
            }

            fn schema(&self) -> &UiSchema {
                &self.schema
            }

            fn plan(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: &CancelToken,
            ) -> io::Result<RenderPlan> {
                Ok(RenderPlan {
                    halo: 0,
                    border: self.border,
                    schedule: Schedule::ParallelTiles,
                })
            }

            fn source_regions(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                origin: Point,
                size: Point,
                _: u32,
                _: &CancelToken,
            ) -> io::Result<Vec<SourceRect>> {
                Ok(vec![SourceRect {
                    x: origin.0 as i32 + self.shift_x,
                    y: origin.1 as i32,
                    w: size.0,
                    h: size.1,
                }])
            }

            fn render_tile(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: Option<&[u8]>,
                src: &TileView<'_>,
                out: &mut [Pixel],
                _: &CancelToken,
            ) -> io::Result<()> {
                assert_eq!(src.sources.len(), 1);
                out.copy_from_slice(&src.sources[0].pixels);
                Ok(())
            }
        }

        let size = (2400, 300);
        let source = gradient(size);
        // Shift > MAX_HALO (1024) pixels away, including outside canvas on the right.
        let shift_x = 1200;
        for border in [
            BorderMode::Clamp,
            BorderMode::Mirror,
            BorderMode::Wrap,
            BorderMode::Transparent,
        ] {
            let op = FarMirror {
                descriptor: test_descriptor("test.far"),
                schema: UiSchema::default(),
                border,
                shift_x,
            };
            let first = apply(
                &op,
                ctx(size),
                &ParamBag::new(),
                &source,
                None,
                &CancelToken::default(),
            )?;
            let second = apply(
                &op,
                ctx(size),
                &ParamBag::new(),
                &source,
                None,
                &CancelToken::default(),
            )?;
            assert_eq!(first, second);

            for y in 0..size.1 {
                for x in 0..size.0 {
                    let sx = edge(i64::from(x) + i64::from(shift_x), size.0, border);
                    let expected = sx.map_or(Pixel::default(), |sx| {
                        source[y as usize * size.0 as usize + sx as usize]
                    });
                    assert_eq!(
                        first[y as usize * size.0 as usize + x as usize],
                        expected,
                        "{border:?} at ({x}, {y})"
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn over_budget_source_regions_split_tiles_and_fail_at_single_pixel() -> io::Result<()> {
        use std::sync::atomic::AtomicU32;

        struct Splittable {
            descriptor: OperationDescriptor,
            schema: UiSchema,
            max_tile_side: u32,
            max_rendered_side: AtomicU32,
        }

        impl Operation for Splittable {
            fn descriptor(&self) -> &OperationDescriptor {
                &self.descriptor
            }

            fn schema(&self) -> &UiSchema {
                &self.schema
            }

            fn source_regions(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                origin: Point,
                size: Point,
                _: u32,
                _: &CancelToken,
            ) -> io::Result<Vec<SourceRect>> {
                if size.0 > self.max_tile_side || size.1 > self.max_tile_side {
                    // Request more than MAX_SOURCE_PX so the host must split.
                    return Ok(vec![SourceRect {
                        x: 0,
                        y: 0,
                        w: 2048,
                        h: 2049,
                    }]);
                }
                Ok(vec![SourceRect {
                    x: origin.0 as i32,
                    y: origin.1 as i32,
                    w: size.0,
                    h: size.1,
                }])
            }

            fn render_tile(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: Option<&[u8]>,
                src: &TileView<'_>,
                out: &mut [Pixel],
                _: &CancelToken,
            ) -> io::Result<()> {
                let side = src.size.0.max(src.size.1);
                self.max_rendered_side.fetch_max(side, Ordering::Relaxed);
                for (dst, s) in out.iter_mut().zip(&src.sources[0].pixels) {
                    *dst = Pixel([s.0[0] ^ 0x5a, s.0[1], s.0[2], s.0[3]]);
                }
                Ok(())
            }
        }

        let op = Splittable {
            descriptor: test_descriptor("test.split"),
            schema: UiSchema::default(),
            max_tile_side: 64,
            max_rendered_side: AtomicU32::new(0),
        };
        let big_size = (200, 150);
        let big_source = gradient(big_size);
        let selection = Selection::new(Shape::Ellipse, (10, 10), (190, 140));
        let mut big_ctx = ctx(big_size);
        big_ctx.selection_bounds = selection.bounds(big_size);
        let big_out = apply(
            &op,
            big_ctx,
            &ParamBag::new(),
            &big_source,
            Some(&selection),
            &CancelToken::default(),
        )?;
        assert!(op.max_rendered_side.load(Ordering::Relaxed) <= 64);

        // On a small picture (<= 64×64) no splitting occurs; pixels match per-pixel.
        let small_size = (64, 64);
        let small_source = gradient(small_size);
        let small_out = apply(
            &op,
            ctx(small_size),
            &ParamBag::new(),
            &small_source,
            None,
            &CancelToken::default(),
        )?;
        for y in 0..small_size.1 {
            for x in 0..small_size.0 {
                let small_px = small_out[y as usize * small_size.0 as usize + x as usize];
                let expected = Pixel([
                    small_source[y as usize * small_size.0 as usize + x as usize].0[0] ^ 0x5a,
                    small_source[y as usize * small_size.0 as usize + x as usize].0[1],
                    small_source[y as usize * small_size.0 as usize + x as usize].0[2],
                    small_source[y as usize * small_size.0 as usize + x as usize].0[3],
                ]);
                assert_eq!(small_px, expected);
            }
        }
        // Inside the full-coverage center of big_out, pixels match the unsplit formula.
        for y in 40..110 {
            for x in 40..160 {
                assert_eq!(selection.coverage_u8((x, y)), 255);
                let idx = y as usize * big_size.0 as usize + x as usize;
                let s = big_source[idx];
                assert_eq!(big_out[idx], Pixel([s.0[0] ^ 0x5a, s.0[1], s.0[2], s.0[3]]));
            }
        }

        // An operation whose 1×1 piece is still over budget fails with SOURCE_TOO_LARGE.
        let always_over = Splittable {
            descriptor: test_descriptor("test.over"),
            schema: UiSchema::default(),
            max_tile_side: 0,
            max_rendered_side: AtomicU32::new(0),
        };
        let err = apply(
            &always_over,
            ctx((10, 10)),
            &ParamBag::new(),
            &gradient((10, 10)),
            None,
            &CancelToken::default(),
        )
        .expect_err("1x1 over budget must fail");
        assert_eq!(diagnostic_key(&err), Some("operation-source-too-large"));
        Ok(())
    }

    #[test]
    fn ordered_strips_pass_carry_top_to_bottom_and_enforce_carry_limit() -> io::Result<()> {
        struct StripAdder {
            descriptor: OperationDescriptor,
            schema: UiSchema,
            carry_len: usize,
        }

        impl Operation for StripAdder {
            fn descriptor(&self) -> &OperationDescriptor {
                &self.descriptor
            }

            fn schema(&self) -> &UiSchema {
                &self.schema
            }

            fn plan(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: &CancelToken,
            ) -> io::Result<RenderPlan> {
                Ok(RenderPlan {
                    halo: 0,
                    border: BorderMode::Clamp,
                    schedule: Schedule::OrderedStrips,
                })
            }

            fn render_tile(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: Option<&[u8]>,
                _: &TileView<'_>,
                _: &mut [Pixel],
                _: &CancelToken,
            ) -> io::Result<()> {
                unreachable!("ordered strips call render_strip")
            }

            fn render_strip(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: Option<&[u8]>,
                src: &TileView<'_>,
                carry: Option<&[u8]>,
                out: &mut [Pixel],
                _: &CancelToken,
            ) -> io::Result<Vec<u8>> {
                let step = carry.and_then(|bytes| bytes.first().copied()).unwrap_or(0);
                for (dst, s) in out.iter_mut().zip(src.pixels) {
                    *dst = Pixel([s.0[0].wrapping_add(step), s.0[1], s.0[2], s.0[3]]);
                }
                let mut next = vec![0u8; self.carry_len];
                if !next.is_empty() {
                    next[0] = step.wrapping_add(1);
                }
                Ok(next)
            }
        }

        let size = (100, 600);
        let source = gradient(size);
        let op = StripAdder {
            descriptor: test_descriptor("test.strips"),
            schema: UiSchema::default(),
            carry_len: 1,
        };
        let out = apply(
            &op,
            ctx(size),
            &ParamBag::new(),
            &source,
            None,
            &CancelToken::default(),
        )?;
        for y in 0..size.1 {
            let expected_step = (y / TILE) as u8; // 0, 1, 2
            for x in 0..size.0 {
                let idx = y as usize * size.0 as usize + x as usize;
                assert_eq!(
                    out[idx].0[0],
                    source[idx].0[0].wrapping_add(expected_step),
                    "strip at y={y}"
                );
            }
        }

        let too_large_carry = StripAdder {
            descriptor: test_descriptor("test.strips-over"),
            schema: UiSchema::default(),
            carry_len: MAX_CARRY_BYTES + 1,
        };
        let err = apply(
            &too_large_carry,
            ctx((16, 16)),
            &ParamBag::new(),
            &gradient((16, 16)),
            None,
            &CancelToken::default(),
        )
        .expect_err("carry over MAX_CARRY_BYTES must fail");
        assert_eq!(diagnostic_key(&err), Some("operation-carry-too-large"));
        Ok(())
    }

    #[test]
    fn cancelling_during_ordered_strips_stops_before_next_strip() {
        use std::sync::atomic::AtomicUsize;

        struct CancelAfterFirstStrip {
            descriptor: OperationDescriptor,
            schema: UiSchema,
            strips_run: AtomicUsize,
        }

        impl Operation for CancelAfterFirstStrip {
            fn descriptor(&self) -> &OperationDescriptor {
                &self.descriptor
            }

            fn schema(&self) -> &UiSchema {
                &self.schema
            }

            fn plan(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: &CancelToken,
            ) -> io::Result<RenderPlan> {
                Ok(RenderPlan {
                    halo: 0,
                    border: BorderMode::Clamp,
                    schedule: Schedule::OrderedStrips,
                })
            }

            fn render_tile(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: Option<&[u8]>,
                _: &TileView<'_>,
                _: &mut [Pixel],
                _: &CancelToken,
            ) -> io::Result<()> {
                unreachable!("ordered strips call render_strip")
            }

            fn render_strip(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: Option<&[u8]>,
                src: &TileView<'_>,
                _: Option<&[u8]>,
                out: &mut [Pixel],
                cancel: &CancelToken,
            ) -> io::Result<Vec<u8>> {
                self.strips_run.fetch_add(1, Ordering::SeqCst);
                out.copy_from_slice(src.pixels);
                cancel.cancel();
                Ok(Vec::new())
            }
        }

        let size = (100, 600);
        let source = gradient(size);
        let op = CancelAfterFirstStrip {
            descriptor: test_descriptor("test.strips-cancel"),
            schema: UiSchema::default(),
            strips_run: AtomicUsize::new(0),
        };
        let err = apply(
            &op,
            ctx(size),
            &ParamBag::new(),
            &source,
            None,
            &CancelToken::default(),
        )
        .expect_err("cancel during strip 0 must stop before strip 1");
        assert_eq!(diagnostic_key(&err), Some("error.cancelled"));
        assert_eq!(op.strips_run.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn reduction_caps_reject_oversized_partial_total_and_finish() {
        struct BigReduction {
            descriptor: OperationDescriptor,
            schema: UiSchema,
            partial_len: usize,
            finish_len: usize,
        }

        impl Operation for BigReduction {
            fn descriptor(&self) -> &OperationDescriptor {
                &self.descriptor
            }

            fn schema(&self) -> &UiSchema {
                &self.schema
            }

            fn reduction(&self) -> Option<&dyn Reduction> {
                Some(self)
            }

            fn render_tile(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: Option<&[u8]>,
                src: &TileView<'_>,
                out: &mut [Pixel],
                _: &CancelToken,
            ) -> io::Result<()> {
                out.copy_from_slice(src.pixels);
                Ok(())
            }
        }

        impl Reduction for BigReduction {
            fn reduce_tile(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: &TileView<'_>,
                _: Option<&[u8]>,
                _: &CancelToken,
            ) -> io::Result<Vec<u8>> {
                Ok(vec![0_u8; self.partial_len])
            }

            fn finish(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: Vec<Vec<u8>>,
                _: &CancelToken,
            ) -> io::Result<Vec<u8>> {
                Ok(vec![0_u8; self.finish_len])
            }
        }

        // 1. Single partial exceeding MAX_PARTIAL_BYTES.
        let op_partial = BigReduction {
            descriptor: test_descriptor("test.big-partial"),
            schema: UiSchema::default(),
            partial_len: MAX_PARTIAL_BYTES + 1,
            finish_len: 0,
        };
        let err = prepare(
            &op_partial,
            ctx((4, 4)),
            &ParamBag::new(),
            &[Pixel::default(); 16],
            None,
            &CancelToken::new(),
        )
        .err()
        .expect("oversized partial must fail");
        assert_eq!(diagnostic_key(&err), Some("operation-reduction-too-large"));

        // 2. Total partials across 17 tiles (17 × 4 MiB = 68 MiB > 64 MiB MAX_TOTAL_PARTIALS_BYTES).
        let op_total = BigReduction {
            descriptor: test_descriptor("test.big-total"),
            schema: UiSchema::default(),
            partial_len: MAX_PARTIAL_BYTES,
            finish_len: 0,
        };
        let total_size = (TILE * 17, 1);
        let err = prepare(
            &op_total,
            ctx(total_size),
            &ParamBag::new(),
            &vec![Pixel::default(); (total_size.0 * total_size.1) as usize],
            None,
            &CancelToken::new(),
        )
        .err()
        .expect("aggregate partials exceeding budget must fail");
        assert_eq!(diagnostic_key(&err), Some("operation-reduction-too-large"));

        // 3. Finished reduction exceeding MAX_REDUCTION_BYTES.
        let op_finish = BigReduction {
            descriptor: test_descriptor("test.big-finish"),
            schema: UiSchema::default(),
            partial_len: 16,
            finish_len: MAX_REDUCTION_BYTES + 1,
        };
        let err = prepare(
            &op_finish,
            ctx((4, 4)),
            &ParamBag::new(),
            &[Pixel::default(); 16],
            None,
            &CancelToken::new(),
        )
        .err()
        .expect("oversized finished reduction must fail");
        assert_eq!(diagnostic_key(&err), Some("operation-reduction-too-large"));
    }

    #[test]
    fn failing_parallel_tile_cancels_sibling_without_cancelling_caller() {
        struct FailOneCancelSibling {
            descriptor: OperationDescriptor,
            schema: UiSchema,
            sibling_entered: AtomicBool,
            sibling_saw_cancel: AtomicBool,
        }

        impl Operation for FailOneCancelSibling {
            fn descriptor(&self) -> &OperationDescriptor {
                &self.descriptor
            }

            fn schema(&self) -> &UiSchema {
                &self.schema
            }

            fn render_tile(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: Option<&[u8]>,
                src: &TileView<'_>,
                out: &mut [Pixel],
                cancel: &CancelToken,
            ) -> io::Result<()> {
                if src.origin.1 == 0 {
                    // Wait briefly for a parallel sibling to enter, never deadlocking on 1-core hosts.
                    let wait = std::time::Instant::now() + std::time::Duration::from_millis(50);
                    while !self.sibling_entered.load(Ordering::Acquire)
                        && std::time::Instant::now() < wait
                    {
                        std::thread::yield_now();
                    }
                    return Err(io::Error::other("tile 0 failed"));
                }
                self.sibling_entered.store(true, Ordering::Release);
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                while !cancel.is_cancelled() && std::time::Instant::now() < deadline {
                    std::thread::yield_now();
                }
                if cancel.is_cancelled() {
                    self.sibling_saw_cancel.store(true, Ordering::Release);
                    cancel.check()?;
                }
                out.copy_from_slice(src.pixels);
                Ok(())
            }
        }

        // 256 × 512 = 131,072 pixels (> MIN_PARALLEL_LEN = 32,768), spanning 2 bands.
        let size = (TILE, TILE * 2);
        let source = vec![Pixel::default(); (size.0 * size.1) as usize];
        let op = FailOneCancelSibling {
            descriptor: test_descriptor("test.sibling-cancel"),
            schema: UiSchema::default(),
            sibling_entered: AtomicBool::new(false),
            sibling_saw_cancel: AtomicBool::new(false),
        };
        let caller_cancel = CancelToken::new();
        let err = apply(
            &op,
            ctx(size),
            &ParamBag::new(),
            &source,
            None,
            &caller_cancel,
        )
        .expect_err("tile 0 failure must fail apply");
        assert_eq!(err.to_string(), "tile 0 failed");
        assert!(
            !caller_cancel.is_cancelled(),
            "internal sibling abort must not cancel caller's CancelToken"
        );
        if op.sibling_entered.load(Ordering::Acquire) {
            assert!(
                op.sibling_saw_cancel.load(Ordering::Acquire),
                "sibling tile running in parallel must observe cancellation promptly"
            );
        }
    }

    #[test]
    fn failing_parallel_reduction_cancels_sibling_without_cancelling_caller() {
        struct FailReductionSibling {
            descriptor: OperationDescriptor,
            schema: UiSchema,
            sibling_entered: AtomicBool,
            sibling_saw_cancel: AtomicBool,
        }

        impl Operation for FailReductionSibling {
            fn descriptor(&self) -> &OperationDescriptor {
                &self.descriptor
            }

            fn schema(&self) -> &UiSchema {
                &self.schema
            }

            fn reduction(&self) -> Option<&dyn Reduction> {
                Some(self)
            }

            fn render_tile(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: Option<&[u8]>,
                src: &TileView<'_>,
                out: &mut [Pixel],
                _: &CancelToken,
            ) -> io::Result<()> {
                out.copy_from_slice(src.pixels);
                Ok(())
            }
        }

        impl Reduction for FailReductionSibling {
            fn reduce_tile(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                src: &TileView<'_>,
                _: Option<&[u8]>,
                cancel: &CancelToken,
            ) -> io::Result<Vec<u8>> {
                if src.origin.0 == 0 && src.origin.1 == 0 {
                    let wait = std::time::Instant::now() + std::time::Duration::from_millis(50);
                    while !self.sibling_entered.load(Ordering::Acquire)
                        && std::time::Instant::now() < wait
                    {
                        std::thread::yield_now();
                    }
                    return Err(io::Error::other("reduce tile 0 failed"));
                }
                self.sibling_entered.store(true, Ordering::Release);
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                while !cancel.is_cancelled() && std::time::Instant::now() < deadline {
                    std::thread::yield_now();
                }
                if cancel.is_cancelled() {
                    self.sibling_saw_cancel.store(true, Ordering::Release);
                    cancel.check()?;
                }
                Ok(Vec::new())
            }

            fn finish(
                &self,
                _: &OperationContext,
                _: &ParamBag,
                _: Vec<Vec<u8>>,
                _: &CancelToken,
            ) -> io::Result<Vec<u8>> {
                Ok(Vec::new())
            }
        }

        let size = (TILE * 2, TILE);
        let source = vec![Pixel::default(); (size.0 * size.1) as usize];
        let op = FailReductionSibling {
            descriptor: test_descriptor("test.reduce-sibling-cancel"),
            schema: UiSchema::default(),
            sibling_entered: AtomicBool::new(false),
            sibling_saw_cancel: AtomicBool::new(false),
        };
        let caller_cancel = CancelToken::new();
        let err = prepare(
            &op,
            ctx(size),
            &ParamBag::new(),
            &source,
            None,
            &caller_cancel,
        )
        .err()
        .expect("reduce tile 0 failure must fail prepare");
        assert_eq!(err.to_string(), "reduce tile 0 failed");
        assert!(
            !caller_cancel.is_cancelled(),
            "internal reduction sibling abort must not cancel caller's CancelToken"
        );
        if op.sibling_entered.load(Ordering::Acquire) {
            assert!(
                op.sibling_saw_cancel.load(Ordering::Acquire),
                "sibling reduction tile must observe cancellation promptly"
            );
        }
    }
}
