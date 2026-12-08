//! The host that runs every entry, whatever its provider: it validates the
//! parameters, runs the reduction, renders tiles of a fixed grid, applies them
//! through the selection's coverage, and commits one history entry.

use std::{
    io,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use openpaintr_core::{CancelToken, Document, Pixel, for_each_row_with, try_vec_filled};

use super::{
    registry::{Operation, OperationId},
    schema::ParamBag,
};
use crate::{
    editor::Editor,
    engine_messages::{
        INVALID_OPERATION, INVALID_PREVIEW_SIZE, MISSING_ACTIVE_LAYER, failed, invalid_input,
    },
    selection::{Bounds, Point, Selection},
};

/// Side of the square tiles. Tiles sit on a fixed grid from the canvas origin,
/// so a preview redraws the same tiles that a commit computes.
pub const TILE: u32 = 256;

/// The widest halo an operation may ask for, so that a tile's input stays
/// bounded whatever the provider says.
pub const MAX_HALO: u32 = 1024;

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderPlan {
    /// Pixels read beyond each side of a tile.
    pub halo: u32,
    pub border: BorderMode,
}

/// The source pixels of one tile: its output area and a halo around it.
pub struct TileView<'a> {
    /// Top-left canvas pixel of the output area.
    pub origin: Point,
    /// Width and height of the output area.
    pub size: Point,
    pub halo: u32,
    /// `(size.0 + 2 * halo) × (size.1 + 2 * halo)` pixels, row by row.
    pub pixels: &'a [Pixel],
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
        (None, _) | (_, None) => None,
        (Some(reduction), Some(area)) => {
            let mut partials = Vec::new();
            let mut input = Vec::new();
            let mut coverage = Vec::new();
            for (origin, size) in tiles(area) {
                cancel.check()?;
                read_tile(source, ctx.size, origin, size, plan, &mut input)?;
                let view = TileView {
                    origin,
                    size,
                    halo: plan.halo,
                    pixels: &input,
                };
                coverage.clear();
                if let Some(selection) = selection {
                    for y in origin.1..origin.1 + size.1 {
                        coverage.extend(
                            (origin.0..origin.0 + size.0).map(|x| selection.coverage_u8((x, y))),
                        );
                    }
                }
                let coverage = selection.map(|_| coverage.as_slice());
                partials.push(reduction.reduce_tile(&ctx, &params, &view, coverage, cancel)?);
            }
            cancel.check()?;
            Some(reduction.finish(&ctx, &params, partials, cancel)?)
        }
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
        let width = self.ctx.size.0 as usize;
        let abort = AtomicBool::new(false);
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
                    let outcome = cancel.check().and_then(|()| {
                        self.render_tile(
                            source, selection, origin, size, input, result, rows, top, cancel,
                        )
                    });
                    if let Err(error) = outcome {
                        abort.store(true, Ordering::Relaxed);
                        failure
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .get_or_insert(error);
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
        read_tile(source, self.ctx.size, origin, size, self.plan, input)?;
        let view = TileView {
            origin,
            size,
            halo: self.plan.halo,
            pixels: input,
        };
        result.clear();
        result.resize(size.0 as usize * size.1 as usize, Pixel::default());
        self.operation.render_tile(
            &self.ctx,
            &self.params,
            self.reduction.as_deref(),
            &view,
            result,
            cancel,
        )?;
        let width = self.ctx.size.0 as usize;
        let tile_width = size.0 as usize;
        for y in 0..size.1 {
            let start = (origin.1 + y - top) as usize * width + origin.0 as usize;
            let row = &mut rows[start..start + tile_width];
            let adjusted = &result[y as usize * tile_width..][..tile_width];
            let Some(selection) = selection else {
                row.copy_from_slice(adjusted);
                continue;
            };
            let source_start = (origin.1 + y) as usize * width + origin.0 as usize;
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
        Ok(())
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
    let mut out = try_vec_filled(source.len(), Pixel::default())?;
    out.copy_from_slice(source);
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
    let (after, validated) = apply_with_params(
        operation,
        ctx,
        params,
        source,
        editor.selection.as_ref(),
        cancel,
    )?;
    let label =
        crate::editor::HistoryLabel::operation(descriptor.label_key.as_ref(), descriptor.kind);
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
    input.clear();
    input
        .try_reserve((width * height) as usize)
        .map_err(|_| openpaintr_core::out_of_memory())?;
    let left = i64::from(origin.0) - halo;
    let top = i64::from(origin.1) - halo;
    if left >= 0
        && top >= 0
        && left + width <= i64::from(canvas.0)
        && top + height <= i64::from(canvas.1)
    {
        for y in top..top + height {
            let start = y as usize * canvas.0 as usize + left as usize;
            input.extend_from_slice(&source[start..start + width as usize]);
        }
        return Ok(());
    }
    for y in 0..height {
        let cy = i64::from(origin.1) + y - halo;
        for x in 0..width {
            let cx = i64::from(origin.0) + x - halo;
            let pixel = match (
                edge(cx, canvas.0, plan.border),
                edge(cy, canvas.1, plan.border),
            ) {
                (Some(sx), Some(sy)) => source[sy as usize * canvas.0 as usize + sx as usize],
                _ => Pixel::default(),
            };
            input.push(pixel);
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
}
