use std::io;

use openpaintr_core::math;
use openpaintr_core::{for_each_row, for_each_row_with};

use super::{render_settings::AaMode, selection::Point, stroke_raster};

fn feather_pixel_coverage(d: f64, radius: f64) -> f64 {
    let lo = d - 0.5;
    let hi = d + 0.5;
    let inside = (hi.min(0.0) - lo).max(0.0);
    let rlo = lo.max(0.0);
    let rhi = hi.min(radius);
    let ramp = if rhi > rlo {
        (rhi - rlo) * (1.0 - 0.5 * (rlo + rhi) / radius)
    } else {
        0.0
    };
    (inside + ramp).clamp(0.0, 1.0)
}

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
    if width == 0 || height == 0 {
        return Ok(());
    }
    if !radius.is_finite() || radius <= 0.0 {
        for y in 0..height as u32 {
            for x in 0..width as u32 {
                let value = coverage((x, y));
                if value > 0 {
                    set((x, y), value);
                }
            }
        }
        return Ok(());
    }
    let area = width
        .checked_mul(height)
        .ok_or_else(openpaintr_core::out_of_memory)?;
    const EMPTY: u32 = u32::MAX;
    let mut nearest = openpaintr_core::try_vec_filled(area, EMPTY)?;
    let seed_rows = |nearest: &mut [u32], threshold: u8| {
        for_each_row(nearest, width, |y, row| {
            let mut site = EMPTY;
            for (x, nearest) in row.iter_mut().enumerate() {
                if coverage((x as u32, y as u32)) >= threshold {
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
    };
    seed_rows(&mut nearest, 128);
    let faint_only = !nearest.iter().any(|&v| v != EMPTY);
    if faint_only {
        seed_rows(&mut nearest, 1);
    }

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
            let point = (x as u32, y as u32);
            let base = coverage(point);
            let source_x = horizontal(source_y);
            let dx = x as f64 - f64::from(source_x);
            let dy = y as f64 - source_y as f64;
            let mut value = base;
            if base < 255 && dx.abs().max(dy.abs()) < radius + 1.5 {
                let source_coverage = coverage((source_x, source_y as u32));
                let c_src = f64::from(source_coverage) / 255.0;
                let opacity = if faint_only {
                    let falloff =
                        |ox: f64, oy: f64| c_src * (1.0 - math::hypot(ox, oy) / radius).max(0.0);
                    match aa_mode {
                        AaMode::Analytical => falloff(dx, dy),
                        AaMode::Ssaa4x4 => {
                            stroke_raster::average_samples(|sx, sy| falloff(dx + sx, dy + sy))
                        }
                    }
                } else if source_x == x as u32 && source_y == y {
                    let d_center = 0.5 - c_src;
                    match aa_mode {
                        AaMode::Analytical => feather_pixel_coverage(d_center, radius),
                        AaMode::Ssaa4x4 => {
                            let sum: f64 = [-0.375_f64, -0.125, 0.125, 0.375]
                                .into_iter()
                                .map(|o| (1.0 - (d_center + o).max(0.0) / radius).max(0.0))
                                .sum();
                            sum / 4.0
                        }
                    }
                } else {
                    // An antialiased source pixel above 50% covers part of its cell;
                    // shrink the core square around its center accordingly.
                    let half_side = (c_src - 0.5).max(0.0);
                    let edge_dist = |ox: f64, oy: f64| {
                        let edge_x = (ox.abs() - half_side).max(0.0);
                        let edge_y = (oy.abs() - half_side).max(0.0);
                        math::hypot(edge_x, edge_y)
                    };
                    match aa_mode {
                        AaMode::Analytical => feather_pixel_coverage(edge_dist(dx, dy), radius),
                        AaMode::Ssaa4x4 => stroke_raster::average_samples(|sx, sy| {
                            (1.0 - edge_dist(dx + sx, dy + sy) / radius).max(0.0)
                        }),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_preserves_faint_only_mask_peak() -> io::Result<()> {
        let mut out = [0u8; 9 * 9];
        expand(
            (9, 9),
            4.0,
            AaMode::Analytical,
            |pt| if pt == (4, 4) { 40 } else { 0 },
            |(x, y), cov| out[(y * 9 + x) as usize] = cov,
        )?;
        assert_eq!(out[4 * 9 + 4], 40);
        assert!(out.iter().all(|&c| c <= 40));
        assert!(out[4 * 9 + 5] > 0 && out[4 * 9 + 5] < 40);
        Ok(())
    }

    #[test]
    fn expand_handles_zero_and_non_finite_radius_and_empty_canvas() -> io::Result<()> {
        for radius in [0.0, -2.0, f64::NAN] {
            let mut out = [0u8; 4];
            expand(
                (2, 2),
                radius,
                AaMode::Analytical,
                |pt| if pt == (1, 0) { 200 } else { 0 },
                |(x, y), cov| out[(y * 2 + x) as usize] = cov,
            )?;
            assert_eq!(out, [0, 200, 0, 0]);
        }
        expand((0, 0), 4.0, AaMode::Analytical, |_| 0, |_, _| {})?;
        Ok(())
    }
}
