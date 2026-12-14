use std::{collections::HashMap, io, mem};

use openpaintr_core::{Pixel, mul_u8};

use super::{Editor, PixelChange};
use crate::{
    render_settings::AaMode,
    selection::{Bounds, Point},
    stroke_raster,
    tolerance::{self, AlphaMatchMode, FillPattern, StrokeBlend},
};

const TILE_SHIFT: u32 = 6;
const TILE_SIDE: usize = 64;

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
                    stroke_raster::erase_u8(before, eff)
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
                .expect("fixed tile size"),
            touched: Vec::new(),
        }
    }

    fn slot(point: Point) -> usize {
        (point.1 as usize & (TILE_SIDE - 1)) * TILE_SIDE + (point.0 as usize & (TILE_SIDE - 1))
    }
}

pub(super) struct Stroke {
    layer: usize,
    tiles: HashMap<(u16, u16), StrokeTile>,
    spec: StrokeSpec,
    size: u32,
    aa_mode: AaMode,
    carry: f64,
    last: Option<Point>,
}

impl Stroke {
    pub(super) fn is_empty(&self) -> bool {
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

impl Editor {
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
        let dimensions = self.document.dimensions();
        let width = dimensions.0 as usize;
        let hardness = stroke.spec.hardness();
        let spacing = stroke.spec.spacing();
        let stroke_size = stroke.size;
        let layer = stroke.layer;
        let selection = self.selection.as_ref();

        let apply_sample = |pixels: &mut [Pixel],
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
            if x >= dimensions.0 || y >= dimensions.1 {
                return;
            }
            let idx = y as usize * width + x as usize;
            let current = pixels[idx];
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
                st.get(source).map(|original| original.0).or_else(|| {
                    (source.0 < dimensions.0 && source.1 < dimensions.1)
                        .then(|| pixels[source.1 as usize * width + source.0 as usize])
                })
            });
            let next = st
                .spec
                .apply_pixel(pt, entry.0, combined_alpha, entry.3, source);
            st.insert(pt, entry.0, combined_mask, combined_alpha, entry.3);
            if next != current {
                pixels[idx] = next;
                *dirty = Some(match *dirty {
                    Some((min, max)) => {
                        ((min.0.min(x), min.1.min(y)), (max.0.max(x), max.1.max(y)))
                    }
                    None => (pt, pt),
                });
                *ch = true;
            }
        };

        // Acquire the mutable pixel slice once so the hot loop avoids
        // per-pixel atomic revision increments and Arc::make_mut checks.
        let edit_result = self.document.edit_layer_pixels(layer, |pixels| {
            if stroke.aa_mode == AaMode::Ssaa4x4 && hardness >= 100 && spacing <= 15 {
                stroke_raster::capsule(
                    previous.unwrap_or(point),
                    point,
                    stroke_size,
                    dimensions,
                    |pt, mask| {
                        apply_sample(pixels, stroke, &mut dirty_bounds, &mut changed, pt, mask, 0);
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
                            pixels,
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
                            pixels,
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
            changed
        });
        if edit_result.is_err() {
            return false;
        }
        if changed {
            self.layer_changes.layers.insert(layer);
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
}
