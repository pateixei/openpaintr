use std::io;

use openpaintr_core::math;
use openpaintr_core::{for_each_row, for_each_row_with};

use super::{render_settings::AaMode, selection::Point, stroke_raster};

/// Each row first finds its nearest covered pixel horizontally. For each column,
/// the lower envelope of the row-distance parabolas gives the nearest site.
pub fn expand(
    (width, height): Point,
    radius: f64,
    aa_mode: AaMode,
    coverage: impl Fn(Point) -> u8 + Sync,
    mut set: impl FnMut(Point, u8),
) -> io::Result<()> {
    let width = width as usize;
    let height = height as usize;
    let area = width
        .checked_mul(height)
        .ok_or(io::ErrorKind::OutOfMemory)?;
    const EMPTY: u32 = u32::MAX;
    let mut base_cov = openpaintr_core::try_vec_filled(area, 0_u8)?;
    for_each_row(&mut base_cov, width, |y, row| {
        for (x, cov) in row.iter_mut().enumerate() {
            *cov = coverage((x as u32, y as u32));
        }
    });
    let mut nearest = openpaintr_core::try_vec_filled(area, EMPTY)?;
    for_each_row(&mut nearest, width, |y, row| {
        let cov_row = &base_cov[y * width..(y + 1) * width];
        let mut site = EMPTY;
        for (x, nearest) in row.iter_mut().enumerate() {
            if cov_row[x] > 0 {
                site = x as u32;
            }
            *nearest = site;
        }
        let mut site = EMPTY;
        for (x, nearest) in row.iter_mut().enumerate().rev() {
            let x = x as u32;
            if *nearest == x {
                site = x;
            }
            if site != EMPTY && (*nearest == EMPTY || site - x < x - *nearest) {
                *nearest = site;
            }
        }
    });

    // Columns are independent too. Their results are gathered column by column
    // and handed to `set` afterwards, on this thread.
    let mut values = openpaintr_core::try_vec_filled(area, 0_u8)?;
    let scratch = || Vec::<(usize, f64)>::with_capacity(height);
    for_each_row_with(&mut values, height, scratch, |envelope, x, column| {
        envelope.clear();
        let horizontal = |y| nearest[y * width + x];
        let cost = |y| (f64::from(horizontal(y)) - x as f64).powi(2);
        for y in 0..height {
            if horizontal(y) == EMPTY {
                continue;
            }
            let mut start = f64::NEG_INFINITY;
            while let Some(&(previous, previous_start)) = envelope.last() {
                start = (y + previous) as f64 / 2.0
                    + (cost(y) - cost(previous)) / (2.0 * (y - previous) as f64);
                if start > previous_start {
                    break;
                }
                envelope.pop();
            }
            envelope.push((y, start));
        }
        if envelope.is_empty() {
            return;
        }

        let mut index = 0;
        for (y, out) in column.iter_mut().enumerate() {
            while envelope
                .get(index + 1)
                .is_some_and(|&(_, start)| start < y as f64)
            {
                index += 1;
            }
            let (source_y, _) = envelope[index];
            let base = base_cov[y * width + x];
            let source_x = horizontal(source_y);
            let dx = x as f64 - f64::from(source_x);
            let dy = y as f64 - source_y as f64;
            let mut value = base;
            if base < 255 && dx.abs().max(dy.abs()) < radius + 1.0 {
                // An antialiased source pixel only covers part of its cell.
                // Estimate its footprint with an equal-area square for distance sampling.
                let source_coverage = base_cov[source_y * width + source_x as usize];
                let half_side = 0.5 * (f64::from(source_coverage) / 255.0).sqrt();
                let falloff = |ox: f64, oy: f64| {
                    let edge_x = (ox.abs() - half_side).max(0.0);
                    let edge_y = (oy.abs() - half_side).max(0.0);
                    (1.0 - math::hypot(edge_x, edge_y) / radius).max(0.0)
                };
                let opacity = match aa_mode {
                    AaMode::Analytical => falloff(dx, dy),
                    AaMode::Ssaa4x4 => {
                        stroke_raster::average_samples(|sx, sy| falloff(dx + sx, dy + sy))
                    }
                };
                value = base.max(stroke_raster::coverage_to_u8(opacity));
            }
            *out = value;
        }
    });
    for (x, column) in values.chunks_exact(height.max(1)).enumerate() {
        for (y, &value) in column.iter().enumerate() {
            if value > 0 {
                set((x as u32, y as u32), value);
            }
        }
    }
    Ok(())
}
