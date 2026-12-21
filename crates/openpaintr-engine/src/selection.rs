use super::engine_messages::{INVALID_MASK_SIZE, invalid_input};
use super::render_settings::AaMode;
use std::{collections::VecDeque, io, sync::Arc};

use gfx::path::Path as GfxPath;
use gfx::raster::Raster;
use gfx::tmask::{TM_ADD, TM_INTERSECT, TM_REPLACE, TM_SUB, TM_XOR, TMask};
use openpaintr_core::math;
use openpaintr_core::{Pixel, for_each_row, try_vec_filled};

pub type Point = (u32, u32);
pub type Bounds = (Point, Point);

pub fn bounds_size((min, max): Bounds) -> Point {
    (max.0 - min.0 + 1, max.1 - min.1 + 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Rectangle,
    Ellipse,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Combine {
    #[default]
    Replace,
    Add,
    Subtract,
    Intersect,
    Xor,
}

impl Combine {
    pub const ALL: [Self; 5] = [
        Self::Replace,
        Self::Add,
        Self::Subtract,
        Self::Intersect,
        Self::Xor,
    ];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::Add => "add",
            Self::Subtract => "subtract",
            Self::Intersect => "intersect",
            Self::Xor => "XOR",
        }
    }

    fn tmask_op(self) -> u32 {
        match self {
            Self::Replace => TM_REPLACE,
            Self::Add => TM_ADD,
            Self::Subtract => TM_SUB,
            Self::Intersect => TM_INTERSECT,
            Self::Xor => TM_XOR,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Region {
    Shape(Shape, Bounds),
    Mask(Arc<Mask>),
}

#[derive(Clone)]
pub struct Mask {
    inner: TMask,
}

impl PartialEq for Mask {
    fn eq(&self, other: &Self) -> bool {
        if self.inner.w != other.inner.w || self.inner.h != other.inner.h {
            return false;
        }
        for y in 0..self.inner.h as i32 {
            for x in 0..self.inner.w as i32 {
                if self.inner.get(x, y) != other.inner.get(x, y) {
                    return false;
                }
            }
        }
        true
    }
}

impl Eq for Mask {}

impl std::fmt::Debug for Mask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mask")
            .field("w", &self.inner.w)
            .field("h", &self.inner.h)
            .finish()
    }
}

impl Mask {
    /// A finished mask, holding memory only for tiles that are neither empty
    /// nor full.
    fn into_region(mut self) -> Region {
        let before = self.inner.count_tiles().0;
        self.inner.optimize();
        if self.inner.count_tiles().0 < before {
            // Freed tiles stay in the mask's pool; a copy leaves them behind.
            self.inner = self.inner.clone();
        }
        Region::Mask(Arc::new(self))
    }

    /// Memory held by the tiles and the table of tiles.
    fn heap_bytes(&self) -> usize {
        const TILE_BYTES: usize = 64 * 64;
        const SLOT_BYTES: usize = 8;
        let slots = self.inner.tiles_x() as usize * self.inner.tiles_y() as usize;
        self.inner.count_tiles().0 as usize * TILE_BYTES + slots * SLOT_BYTES
    }

    fn empty(size: Point) -> io::Result<Self> {
        let inner = TMask::new(size.0, size.1).ok_or_else(|| invalid_input(INVALID_MASK_SIZE))?;
        Ok(Self { inner })
    }

    fn get(&self, (x, y): Point) -> u8 {
        self.inner.get(x as i32, y as i32)
    }

    fn contains(&self, point: Point) -> bool {
        self.get(point) >= 128
    }

    fn set(&mut self, (x, y): Point, value: u8) {
        if let Some(row) = self.inner.row_w(x as i32, y as i32)
            && !row.is_empty()
        {
            row[0] = value;
        }
    }

    fn bounds(&self, inverted: bool) -> Option<Bounds> {
        let bbox = if inverted {
            self.inverted_bbox()
        } else {
            self.inner.bbox()
        };
        bbox.map(|[x0, y0, x1, y1]| ((x0 as u32, y0 as u32), ((x1 - 1) as u32, (y1 - 1) as u32)))
    }

    /// Bounding box `[x0, y0, x1, y1)` (exclusive) of pixels where `255 - v != 0`
    /// (`v < 255`), scanned directly over tile spans without cloning the mask.
    fn inverted_bbox(&self) -> Option<[i32; 4]> {
        let w = self.inner.w as i32;
        let h = self.inner.h as i32;
        if w == 0 || h == 0 {
            return None;
        }
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = -1_i32;
        let mut max_y = -1_i32;
        for y in 0..h {
            let mut x = 0;
            while x < w {
                let (span, n) = self.inner.span(x, y, w - x);
                if n <= 0 {
                    break;
                }
                match span {
                    gfx::tmask::Span::Full => {}
                    gfx::tmask::Span::Empty => {
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x + n - 1);
                        max_y = max_y.max(y);
                    }
                    gfx::tmask::Span::Bytes(bytes) => {
                        if let Some(lo) = bytes.iter().position(|&b| b < 255) {
                            let hi = bytes.iter().rposition(|&b| b < 255).unwrap_or(lo);
                            min_x = min_x.min(x + lo as i32);
                            min_y = min_y.min(y);
                            max_x = max_x.max(x + hi as i32);
                            max_y = max_y.max(y);
                        }
                    }
                }
                x += n;
            }
        }
        (max_x >= 0).then_some([min_x, min_y, max_x + 1, max_y + 1])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub region: Region,
    pub inverted: bool,
    pub aa_mode: AaMode,
}

// Selections are read from worker threads.
const _: () = {
    const fn shared_between_threads<T: Send + Sync>() {}
    shared_between_threads::<Selection>();
};

impl Selection {
    pub fn new(shape: Shape, start: Point, end: Point) -> Self {
        Self::new_with_aa(shape, start, end, AaMode::default())
    }

    pub fn new_with_aa(shape: Shape, start: Point, end: Point, aa_mode: AaMode) -> Self {
        Self {
            region: Region::Shape(
                shape,
                (
                    (start.0.min(end.0), start.1.min(end.1)),
                    (start.0.max(end.0), start.1.max(end.1)),
                ),
            ),
            inverted: false,
            aa_mode,
        }
    }

    pub fn from_coverage(size: Point, coverage: impl FnMut(Point) -> u8) -> io::Result<Self> {
        Self::from_coverage_with_aa(size, AaMode::default(), coverage)
    }

    pub(crate) fn empty_with_aa(size: Point, aa_mode: AaMode) -> io::Result<Self> {
        Ok(Self {
            region: Mask::empty(size)?.into_region(),
            inverted: false,
            aa_mode,
        })
    }

    pub fn from_coverage_with_aa(
        size: Point,
        aa_mode: AaMode,
        coverage: impl FnMut(Point) -> u8,
    ) -> io::Result<Self> {
        if size.0 == 0 || size.1 == 0 {
            return Self::empty_with_aa(size, aa_mode);
        }
        Self::from_coverage_in_bounds_with_aa(
            size,
            ((0, 0), (size.0 - 1, size.1 - 1)),
            aa_mode,
            coverage,
        )
    }

    pub fn from_coverage_in_bounds_with_aa(
        size: Point,
        bounds: Bounds,
        aa_mode: AaMode,
        mut coverage: impl FnMut(Point) -> u8,
    ) -> io::Result<Self> {
        if size.0 == 0 || size.1 == 0 {
            return Self::empty_with_aa(size, aa_mode);
        }
        let max_x = size.0 - 1;
        let max_y = size.1 - 1;
        let min = (bounds.0.0.min(max_x), bounds.0.1.min(max_y));
        let max = (bounds.1.0.min(max_x), bounds.1.1.min(max_y));
        if min.0 > max.0 || min.1 > max.1 {
            return Self::empty_with_aa(size, aa_mode);
        }
        let mut mask = Mask::empty(size)?;
        let mut scratch = [0_u8; 64 * 64];
        for ty in (min.1 / 64)..=(max.1 / 64) {
            let y0 = ty * 64;
            let y_start = min.1.max(y0);
            let y_end = max.1.min(y0 + 63);
            for tx in (min.0 / 64)..=(max.0 / 64) {
                let x0 = tx * 64;
                let x_start = min.0.max(x0);
                let x_end = max.0.min(x0 + 63);
                let mut any_nonzero = false;
                for y in y_start..=y_end {
                    let ry = (y - y0) as usize;
                    for x in x_start..=x_end {
                        let value = coverage((x, y));
                        if value != 0 {
                            any_nonzero = true;
                        }
                        scratch[ry * 64 + (x - x0) as usize] = value;
                    }
                }
                if any_nonzero && let Some(tile) = mask.inner.tile_w(tx, ty) {
                    tile.copy_from_slice(&scratch);
                    scratch.fill(0);
                }
            }
        }
        Ok(Self {
            region: mask.into_region(),
            inverted: false,
            aa_mode,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn lasso(size: Point, path: &[Point]) -> io::Result<Self> {
        Self::lasso_with_aa(size, path, AaMode::default())
    }

    pub fn lasso_with_aa(size: Point, path: &[Point], aa_mode: AaMode) -> io::Result<Self> {
        if path.len() < 3 {
            let point = path.first().copied().unwrap_or_default();
            return Ok(Self::new_with_aa(Shape::Rectangle, point, point, aa_mode));
        }
        let mut mask = Mask::empty(size)?;
        let mut gfx_path = GfxPath::default();
        let pts: Vec<(f32, f32)> = path
            .iter()
            .map(|&(x, y)| (x as f32 + 0.5, y as f32 + 0.5))
            .collect();
        match aa_mode {
            AaMode::Analytical => {
                let mut ras = Raster::default();
                mask.inner.raster_polygon(
                    &mut gfx_path,
                    &mut ras,
                    &pts,
                    gfx::RULE_EVENODD,
                    TM_REPLACE,
                );
            }
            AaMode::Ssaa4x4 => {
                let scale = aa_mode.path_scale();
                super::vector_tools::trace_path(
                    &mut gfx_path,
                    pts.iter().map(|&(x, y)| (x * scale, y * scale)),
                    true,
                );
                let coverage = super::vector_tools::rasterize_path_ssaa(
                    &mut gfx_path,
                    gfx::RULE_EVENODD,
                    size,
                );
                for (pt, cov_mask) in coverage.pixels() {
                    let cov = super::stroke_raster::mask16_to_u8(cov_mask);
                    if cov > 0 {
                        mask.set(pt, cov);
                    }
                }
            }
        }
        Ok(Self {
            region: mask.into_region(),
            inverted: false,
            aa_mode,
        })
    }

    pub fn wand(
        size: Point,
        seed: Point,
        tolerance_pct: u8,
        alpha_mode: super::tolerance::AlphaMatchMode,
        contiguous: bool,
        sample: impl Fn(Point) -> Pixel + Sync,
    ) -> io::Result<Self> {
        Self::wand_with_aa(
            size,
            seed,
            tolerance_pct,
            alpha_mode,
            contiguous,
            AaMode::default(),
            sample,
        )
    }

    pub fn wand_with_aa(
        size: Point,
        seed: Point,
        tolerance_pct: u8,
        alpha_mode: super::tolerance::AlphaMatchMode,
        contiguous: bool,
        aa_mode: AaMode,
        sample: impl Fn(Point) -> Pixel + Sync,
    ) -> io::Result<Self> {
        let reference = sample(seed);
        let mut matches = |point| {
            super::tolerance::color_matches(reference, sample(point), tolerance_pct, alpha_mode)
        };
        if !contiguous {
            // Every pixel is compared on its own, so rows can run in parallel.
            let width = size.0 as usize;
            let mut found = try_vec_filled(width * size.1 as usize, 0_u8)?;
            for_each_row(&mut found, width, |y, row| {
                for (x, found) in (0..).zip(row) {
                    let color = sample((x, y as u32));
                    if super::tolerance::color_matches(reference, color, tolerance_pct, alpha_mode)
                    {
                        *found = 255;
                    }
                }
            });
            return Self::from_coverage_with_aa(size, aa_mode, |(x, y)| {
                found[y as usize * width + x as usize]
            });
        }
        let mask = Self::visit_connected(size, seed, &mut matches, |_| {})?;
        Ok(Self {
            region: mask.into_region(),
            inverted: false,
            aa_mode,
        })
    }

    // Neighbors share an edge. Physical boundaries include diagonal chains.
    pub(super) fn visit_connected(
        size: Point,
        seed: Point,
        mut matches: impl FnMut(Point) -> bool,
        mut visit: impl FnMut(Point),
    ) -> io::Result<Mask> {
        let mut mask = Mask::empty(size)?;
        if seed.0 >= size.0 || seed.1 >= size.1 || !matches(seed) {
            return Ok(mask);
        }
        let mut queue = VecDeque::from([seed]);
        mask.set(seed, 255);
        while let Some((x, y)) = queue.pop_front() {
            visit((x, y));
            for candidate in super::bucket_edges::NEIGHBORS
                .iter()
                .filter_map(|&delta| super::bucket_edges::offset((x, y), delta, size))
            {
                if !mask.contains(candidate) && matches(candidate) {
                    mask.set(candidate, 255);
                    queue
                        .try_reserve(1)
                        .map_err(|_| openpaintr_core::out_of_memory())?;
                    queue.push_back(candidate);
                }
            }
        }
        Ok(mask)
    }

    fn to_tmask(&self, size: Point) -> io::Result<TMask> {
        let mut tmask = match &self.region {
            Region::Mask(mask) => mask.inner.clone(),
            Region::Shape(Shape::Rectangle, (min, max)) => {
                let mut m = Mask::empty(size)?.inner;
                m.fill_rect(
                    min.0 as i32,
                    min.1 as i32,
                    max.0 as i32 + 1,
                    max.1 as i32 + 1,
                    255,
                );
                m
            }
            Region::Shape(Shape::Ellipse, (min, max)) => {
                let mut m = Mask::empty(size)?;
                for y in min.1..=max.1 {
                    for x in min.0..=max.0 {
                        let val = ellipse_coverage((x, y), *min, *max, self.aa_mode);
                        if val > 0 {
                            m.set((x, y), val);
                        }
                    }
                }
                let before = m.inner.count_tiles().0;
                m.inner.optimize();
                if m.inner.count_tiles().0 < before {
                    m.inner = m.inner.clone();
                }
                m.inner
            }
        };
        if self.inverted {
            tmask.invert();
        }
        Ok(tmask)
    }

    pub fn combine(self, previous: Option<&Self>, size: Point, mode: Combine) -> io::Result<Self> {
        if mode == Combine::Replace {
            return Ok(self);
        }
        let aa_mode = self.aa_mode;
        let mut dst = match previous {
            Some(prev) => prev.to_tmask(size)?,
            None => Mask::empty(size)?.inner,
        };
        let src = self.to_tmask(size)?;
        dst.combine(&src, mode.tmask_op());
        Ok(Self {
            region: Mask { inner: dst }.into_region(),
            inverted: false,
            aa_mode,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn feather(self, size: Point, percent: u8) -> io::Result<Self> {
        let aa_mode = self.aa_mode;
        self.feather_with_aa(size, percent, aa_mode)
    }

    pub fn feather_with_aa(self, size: Point, percent: u8, aa_mode: AaMode) -> io::Result<Self> {
        if percent == 0 {
            return Ok(self);
        }
        let Some((min, max)) = self.bounds(size) else {
            return Ok(self);
        };
        let shorter_side = (max.0 - min.0 + 1).min(max.1 - min.1 + 1);
        let radius = f64::from(shorter_side) * f64::from(percent.min(100)) / 200.0;
        let padding = radius.ceil() as u32;
        let origin = (min.0.saturating_sub(padding), min.1.saturating_sub(padding));
        let end = (
            max.0.saturating_add(padding).min(size.0 - 1),
            max.1.saturating_add(padding).min(size.1 - 1),
        );
        if min == (0, 0)
            && max == (size.0 - 1, size.1 - 1)
            && matches!(self.region, Region::Shape(Shape::Rectangle, _))
            && !self.inverted
        {
            return Ok(self);
        }
        let mut mask = Mask::empty(size)?;
        super::feather::expand(
            (end.0 - origin.0 + 1, end.1 - origin.1 + 1),
            radius,
            aa_mode,
            |(x, y)| self.coverage_u8((origin.0 + x, origin.1 + y)),
            |(x, y), coverage| mask.set((origin.0 + x, origin.1 + y), coverage),
        )?;
        Ok(Self {
            region: mask.into_region(),
            inverted: false,
            aa_mode,
        })
    }

    pub fn fit_to(&self, source: Point, destination: Point) -> io::Result<Self> {
        if source == destination {
            return Ok(self.clone());
        }
        if source.0 == 0 || source.1 == 0 || destination.0 == 0 || destination.1 == 0 {
            return Self::empty_with_aa(destination, self.aa_mode);
        }
        let overlap = (
            (0, 0),
            (
                source.0.min(destination.0) - 1,
                source.1.min(destination.1) - 1,
            ),
        );
        Self::from_coverage_in_bounds_with_aa(destination, overlap, self.aa_mode, |(x, y)| {
            self.coverage_u8((x, y))
        })
    }

    pub fn bounds(&self, size: Point) -> Option<Bounds> {
        if size.0 == 0 || size.1 == 0 {
            return None;
        }
        match &self.region {
            Region::Mask(mask) => mask.bounds(self.inverted),
            Region::Shape(shape, (min, max)) => {
                if !self.inverted {
                    if min.0 >= size.0 || min.1 >= size.1 {
                        return None;
                    }
                    return Some((*min, (max.0.min(size.0 - 1), max.1.min(size.1 - 1))));
                }
                if *shape == Shape::Rectangle {
                    if min.0 >= size.0 || min.1 >= size.1 {
                        return Some(((0, 0), (size.0 - 1, size.1 - 1)));
                    }
                    let clamped_max = (max.0.min(size.0 - 1), max.1.min(size.1 - 1));
                    if *min == (0, 0) && clamped_max == (size.0 - 1, size.1 - 1) {
                        return None;
                    }
                    let y0 = if min.0 == 0 && clamped_max.0 + 1 == size.0 && min.1 == 0 {
                        clamped_max.1 + 1
                    } else {
                        0
                    };
                    let y1 =
                        if min.0 == 0 && clamped_max.0 + 1 == size.0 && clamped_max.1 + 1 == size.1
                        {
                            min.1.saturating_sub(1)
                        } else {
                            size.1 - 1
                        };
                    let x0 = if min.1 == 0 && clamped_max.1 + 1 == size.1 && min.0 == 0 {
                        clamped_max.0 + 1
                    } else {
                        0
                    };
                    let x1 =
                        if min.1 == 0 && clamped_max.1 + 1 == size.1 && clamped_max.0 + 1 == size.0
                        {
                            min.0.saturating_sub(1)
                        } else {
                            size.0 - 1
                        };
                    if x0 > x1 || y0 > y1 {
                        return None;
                    }
                    return Some(((x0, y0), (x1, y1)));
                }
                if max.0 - min.0 >= 2 && max.1 - min.1 >= 2 {
                    return Some(((0, 0), (size.0 - 1, size.1 - 1)));
                }
                let mut result: Option<Bounds> = None;
                for y in 0..size.1 {
                    for x in 0..size.0 {
                        if self.coverage_u8((x, y)) > 0 {
                            result = Some(match result {
                                None => ((x, y), (x, y)),
                                Some((bmin, bmax)) => ((bmin.0.min(x), bmin.1), (bmax.0.max(x), y)),
                            });
                        }
                    }
                }
                result
            }
        }
    }

    /// Memory held by the selection's mask, if it has one.
    pub fn mask_bytes(&self) -> usize {
        match &self.region {
            Region::Mask(mask) => mask.heap_bytes(),
            Region::Shape(..) => 0,
        }
    }

    /// Whether both selections hold the same mask allocation.
    pub fn shares_mask(&self, other: &Self) -> bool {
        match (&self.region, &other.region) {
            (Region::Mask(mask), Region::Mask(other)) => Arc::ptr_eq(mask, other),
            _ => false,
        }
    }

    /// A rectangle holding every pixel with any coverage, possibly larger than
    /// needed, or `None` when there is none.
    pub fn coverage_area(&self, size: Point) -> Option<Bounds> {
        if size.0 == 0 || size.1 == 0 {
            return None;
        }
        let everything = ((0, 0), (size.0 - 1, size.1 - 1));
        if self.inverted {
            return Some(everything);
        }
        let (min, max) = match &self.region {
            Region::Mask(mask) => mask.bounds(false)?,
            Region::Shape(_, bounds) => *bounds,
        };
        // Antialiased edges may touch the neighboring pixels.
        Some((
            (min.0.saturating_sub(2), min.1.saturating_sub(2)),
            (
                max.0.saturating_add(2).min(everything.1.0),
                max.1.saturating_add(2).min(everything.1.1),
            ),
        ))
    }

    pub fn mask_pixel(&self, source: &[Pixel], size: Point, pt: Point) -> Pixel {
        let cov = self.coverage_u8(pt);
        if cov == 0 {
            Pixel::default()
        } else {
            super::geometry::pixel(source, size, i64::from(pt.0), i64::from(pt.1)).scale_alpha(cov)
        }
    }

    pub fn coverage_u8(&self, point: Point) -> u8 {
        let raw = match &self.region {
            Region::Mask(mask) => mask.get(point),
            Region::Shape(Shape::Rectangle, (min, max)) => {
                if (min.0..=max.0).contains(&point.0) && (min.1..=max.1).contains(&point.1) {
                    255
                } else {
                    0
                }
            }
            Region::Shape(Shape::Ellipse, (min, max)) => {
                ellipse_coverage(point, *min, *max, self.aa_mode)
            }
        };
        if self.inverted { 255 - raw } else { raw }
    }

    pub fn contains(&self, point: Point) -> bool {
        let inside = match &self.region {
            Region::Mask(mask) => mask.contains(point),
            Region::Shape(shape, (min, max)) => {
                (min.0..=max.0).contains(&point.0)
                    && (min.1..=max.1).contains(&point.1)
                    && match shape {
                        Shape::Rectangle => true,
                        Shape::Ellipse => ellipse_contains(point, *min, *max),
                    }
            }
        };
        inside != self.inverted
    }
}

fn ellipse_normalized((x, y): Point, min: Point, max: Point) -> Option<(f64, f64, f64, f64)> {
    if !(min.0..=max.0).contains(&x) || !(min.1..=max.1).contains(&y) {
        return None;
    }
    let width = f64::from(max.0 - min.0) + 1.0;
    let height = f64::from(max.1 - min.1) + 1.0;
    let nx = (2.0 * f64::from(x - min.0) + 1.0) / width - 1.0;
    let ny = (2.0 * f64::from(y - min.1) + 1.0) / height - 1.0;
    Some((width, height, nx, ny))
}

fn ellipse_contains(point: Point, min: Point, max: Point) -> bool {
    let Some((_, _, nx, ny)) = ellipse_normalized(point, min, max) else {
        return false;
    };
    nx * nx + ny * ny <= 1.0
}

fn ellipse_coverage(point: Point, min: Point, max: Point, aa_mode: AaMode) -> u8 {
    use super::stroke_raster::{coverage_to_u8, half_plane_coverage, samples, samples16_to_u8};

    let Some((width, height, nx, ny)) = ellipse_normalized(point, min, max) else {
        return 0;
    };
    let half = match aa_mode {
        AaMode::Analytical => 1.0,
        AaMode::Ssaa4x4 => 0.75,
    };
    let furthest = (nx.abs() + half / width).powi(2) + (ny.abs() + half / height).powi(2);
    let nearest =
        (nx.abs() - half / width).max(0.0).powi(2) + (ny.abs() - half / height).max(0.0).powi(2);
    if furthest <= 1.0 {
        255
    } else if nearest > 1.0 {
        0
    } else if aa_mode == AaMode::Analytical && width > 2.0 && height > 2.0 {
        let f = nx * nx + ny * ny - 1.0;
        let gx = 4.0 * nx / width;
        let gy = 4.0 * ny / height;
        let g_len = math::hypot(gx, gy);
        if g_len < 1e-12 {
            if f <= 0.0 { 255 } else { 0 }
        } else {
            coverage_to_u8(half_plane_coverage(gx / g_len, gy / g_len, -f / g_len))
        }
    } else {
        let count = samples(|sx, sy| {
            (nx + 2.0 * sx / width).powi(2) + (ny + 2.0 * sy / height).powi(2) <= 1.0
        })
        .count_ones();
        samples16_to_u8(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feather_scales_from_zero_to_half_the_shorter_side_and_clips_to_canvas() -> io::Result<()> {
        let size = (32, 16);
        let rectangle = Selection::new(Shape::Rectangle, (8, 0), (23, 7));
        assert_eq!(rectangle.clone().feather(size, 0)?, rectangle);

        let full = rectangle.clone().feather(size, 100)?;
        let half = rectangle.feather(size, 50)?;
        assert_eq!(full.bounds(size), Some(((4, 0), (27, 11))));
        assert_eq!(half.bounds(size), Some(((6, 0), (25, 9))));
        assert_eq!(full.coverage_u8((15, 7)), 255);
        for (y, expected) in [(8, 223), (9, 159), (10, 96), (11, 32), (12, 0)] {
            assert_eq!(full.coverage_u8((15, y)), expected);
        }
        assert!(full.coverage_u8((24, 8)) < full.coverage_u8((15, 8)));
        Ok(())
    }

    #[test]
    fn lasso_and_all_boolean_operations_share_the_same_pixel_mask() -> io::Result<()> {
        let size = (9, 8);
        let lasso = Selection::lasso(size, &[(1, 1), (6, 1), (1, 6)])?;
        assert!(lasso.contains((2, 2)));
        assert!(!lasso.contains((5, 5)));
        let rectangle = Selection::new(Shape::Rectangle, (2, 2), (7, 7));
        for mode in Combine::ALL {
            let mask = rectangle.clone().combine(Some(&lasso), size, mode)?;
            for y in 0..size.1 {
                for x in 0..size.0 {
                    let point = (x, y);
                    let a = lasso.contains(point);
                    let b = rectangle.contains(point);
                    let expected = match mode {
                        Combine::Replace => b,
                        Combine::Add => a || b,
                        Combine::Subtract => a && !b,
                        Combine::Intersect => a && b,
                        Combine::Xor => a != b,
                    };
                    assert_eq!(mask.contains(point), expected);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn wand_can_cross_matches_but_not_gaps_and_mask_paste_stays_in_bounds() -> io::Result<()> {
        let sample = |(x, _)| {
            [
                Pixel([10, 0, 0, 255]),
                Pixel([20, 0, 0, 255]),
                Pixel([80, 0, 0, 255]),
                Pixel([10, 0, 0, 255]),
            ][x as usize]
        };
        let contiguous = Selection::wand(
            (4, 1),
            (0, 0),
            10,
            super::super::tolerance::AlphaMatchMode::Premultiplied,
            true,
            sample,
        )?;
        let global = Selection::wand(
            (4, 1),
            (0, 0),
            10,
            super::super::tolerance::AlphaMatchMode::Premultiplied,
            false,
            sample,
        )?;
        assert!(contiguous.contains((1, 0)));
        assert!(!contiguous.contains((3, 0)));
        assert!(global.contains((3, 0)));
        assert!(!global.contains((2, 0)));
        let mut inverted = global;
        inverted.inverted = true;
        let pasted = inverted.fit_to((4, 1), (9, 1))?;
        assert_eq!(pasted.bounds((9, 1)), Some(((2, 0), (2, 0))));
        Ok(())
    }

    #[test]
    fn inverted_full_rectangle_has_empty_bounds_and_ellipse_aa_is_smooth() {
        let mut all = Selection::new(Shape::Rectangle, (0, 0), (7, 7));
        all.inverted = true;
        assert_eq!(all.bounds((8, 8)), None);

        for mode in AaMode::ALL {
            let ellipse = Selection::new_with_aa(Shape::Ellipse, (0, 0), (6, 6), mode);
            let mut covs = Vec::new();
            for y in 0..=6 {
                for x in 0..=6 {
                    covs.push(ellipse.coverage_u8((x, y)));
                }
            }
            assert!(covs.iter().any(|&v| (1..255).contains(&v)));

            let lasso = Selection::lasso_with_aa((10, 10), &[(1, 1), (8, 2), (2, 8)], mode)
                .expect("valid lasso");
            assert!(lasso.contains((2, 2)));
            let feathered = Selection::new_with_aa(Shape::Rectangle, (2, 2), (5, 5), mode)
                .feather_with_aa((10, 10), 100, mode)
                .expect("valid feather");
            assert!((1..255).contains(&feathered.coverage_u8((2, 6))));

            let feathered_ellipse = ellipse
                .clone()
                .feather_with_aa((16, 16), 1, mode)
                .expect("feather");
            let mut fringe_snapped = false;
            for y in 0..=6 {
                for x in 0..=6 {
                    let orig = ellipse.coverage_u8((x, y));
                    let fcov = feathered_ellipse.coverage_u8((x, y));
                    if (1..128).contains(&orig) && fcov == 255 {
                        fringe_snapped = true;
                    }
                }
            }
            assert!(
                !fringe_snapped,
                "1% feather snapped fringe pixel to 255 in {mode:?}"
            );
        }

        // Band (0.75/width, 1.0/width] evaluates analytical coverage instead of early-out snapping.
        let wide_ellipse =
            Selection::new_with_aa(Shape::Ellipse, (0, 0), (3, 19), AaMode::Analytical);
        let top_band = wide_ellipse.coverage_u8((0, 1));
        let inner_check = (1..255).contains(&wide_ellipse.coverage_u8((0, 2)));
        assert!(top_band > 0 || inner_check);
    }

    #[test]
    fn bounds_clamps_out_of_canvas_shapes_and_handles_zero_canvas() {
        let outside = Selection::new(Shape::Rectangle, (20, 20), (30, 30));
        assert_eq!(outside.bounds((10, 10)), None);
        assert_eq!(outside.bounds((0, 0)), None);

        let oversized = Selection::new(Shape::Rectangle, (0, 0), (20, 20));
        assert_eq!(oversized.bounds((10, 10)), Some(((0, 0), (9, 9))));

        let mut inverted_oversized = oversized;
        inverted_oversized.inverted = true;
        assert_eq!(inverted_oversized.bounds((10, 10)), None);

        let mut inverted_outside = outside;
        inverted_outside.inverted = true;
        assert_eq!(inverted_outside.bounds((10, 10)), Some(((0, 0), (9, 9))));

        // Inverted narrow 1x1 ellipse has partial AA coverage < 128 on (0, 0),
        // which bounds() must include rather than dropping via contains().
        let mut inverted_ellipse =
            Selection::new_with_aa(Shape::Ellipse, (0, 0), (0, 0), AaMode::Analytical);
        inverted_ellipse.inverted = true;
        assert!(inverted_ellipse.coverage_u8((0, 0)) > 0);
        assert_eq!(inverted_ellipse.bounds((1, 1)), Some(((0, 0), (0, 0))));
    }

    #[test]
    fn inverted_mask_bounds_matches_clone_invert_bbox() -> io::Result<()> {
        let sizes = [(1, 1), (16, 16), (130, 130)];
        for size in sizes {
            let mut masks = Vec::new();
            // Empty mask
            masks.push(Mask::empty(size)?);
            // Full mask
            let mut full = Mask::empty(size)?;
            full.inner.clear(255);
            masks.push(full);
            // Single pixel at corner
            let mut single = Mask::empty(size)?;
            single.set((0, 0), 255);
            masks.push(single);
            // Partial coverage (< 255) on a full mask
            let mut hole = Mask::empty(size)?;
            hole.inner.clear(255);
            hole.set((size.0 / 2, size.1 / 2), 128);
            masks.push(hole);
            // Tile boundary mask on larger canvas
            if size.0 >= 130 {
                let mut border = Mask::empty(size)?;
                border.inner.clear(255);
                border.set((63, 64), 0);
                border.set((64, 63), 254);
                border.set((129, 129), 10);
                masks.push(border);
            }

            for mask in masks {
                let mut reference = mask.inner.clone();
                reference.invert();
                assert_eq!(mask.inverted_bbox(), reference.bbox(), "size={size:?}");
            }
        }
        Ok(())
    }

    #[test]
    fn fit_to_and_wand_with_aa_preserve_aa_mode_and_coverage_area_handles_zero() -> io::Result<()> {
        let ellipse = Selection::new_with_aa(Shape::Ellipse, (1, 1), (6, 6), AaMode::Ssaa4x4);
        let fitted = ellipse.fit_to((8, 8), (12, 12))?;
        assert_eq!(fitted.aa_mode, AaMode::Ssaa4x4);
        assert_eq!(fitted.coverage_u8((3, 3)), ellipse.coverage_u8((3, 3)));
        assert_eq!(fitted.coverage_u8((10, 10)), 0);

        let red = Pixel([255, 0, 0, 255]);
        let green = Pixel([0, 255, 0, 255]);
        let pixels = [red, red, green, red];
        let sample = |(x, _y): Point| pixels[x as usize];

        for contiguous in [true, false] {
            let wand = Selection::wand_with_aa(
                (4, 1),
                (0, 0),
                0,
                super::super::tolerance::AlphaMatchMode::Premultiplied,
                contiguous,
                AaMode::Ssaa4x4,
                sample,
            )?;
            assert_eq!(wand.aa_mode, AaMode::Ssaa4x4);
            let kept = wand.feather_with_aa((4, 1), 0, AaMode::Analytical)?;
            assert_eq!(kept.aa_mode, AaMode::Ssaa4x4);
        }

        let rect = Selection::new(Shape::Rectangle, (0, 0), (3, 3));
        assert_eq!(rect.coverage_area((0, 4)), None);
        assert_eq!(rect.coverage_area((4, 0)), None);
        Ok(())
    }
}
