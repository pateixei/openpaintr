use std::io;

use emath::{Vec2, vec2};
use gfx::gradient::{
    GR_NONE, GR_REFLECT, GR_WRAP, GT_CONICAL, GT_DIAMOND, GT_LINEAR, GT_LINEAR_REFLECTED,
    GT_RADIAL, GT_SPIRAL_CCW, GT_SPIRAL_CW, Grad, grad_t_span,
};
use openpaintr_core::{Pixel, for_each_row_with, math};

use super::{
    drag::HandleDrag,
    paint,
    selection::{Bounds, Point, Selection},
    tolerance::{self, StrokeBlend},
};

/// 14-bit Bayer threshold matrix matching `jflib-gfx`, indexed by canvas `(x & 3, y & 3)`.
const BAYER: [u32; 16] = [
    512, 8704, 2560, 10752, 12800, 4608, 14848, 6656, 3584, 11776, 1536, 9728, 15872, 7680, 13824,
    5632,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GradientShape {
    #[default]
    Linear,
    LinearReflected,
    Diamond,
    Radial,
    Conical,
    SpiralCw,
    SpiralCcw,
}

impl GradientShape {
    pub const ALL: [Self; 7] = [
        Self::Linear,
        Self::LinearReflected,
        Self::Diamond,
        Self::Radial,
        Self::Conical,
        Self::SpiralCw,
        Self::SpiralCcw,
    ];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::LinearReflected => "reflected-linear",
            Self::Diamond => "diamond",
            Self::Radial => "radial",
            Self::Conical => "conical",
            Self::SpiralCw => "spiral-clockwise",
            Self::SpiralCcw => "spiral-counterclockwise",
        }
    }

    fn code(self) -> u8 {
        match self {
            Self::Linear => GT_LINEAR,
            Self::LinearReflected => GT_LINEAR_REFLECTED,
            Self::Diamond => GT_DIAMOND,
            Self::Radial => GT_RADIAL,
            Self::Conical => GT_CONICAL,
            Self::SpiralCw => GT_SPIRAL_CW,
            Self::SpiralCcw => GT_SPIRAL_CCW,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GradientRepeat {
    #[default]
    None,
    Wrap,
    Reflect,
}

impl GradientRepeat {
    pub const ALL: [Self; 3] = [Self::None, Self::Wrap, Self::Reflect];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::None => "no-repeat",
            Self::Wrap => "repeat",
            Self::Reflect => "reflect",
        }
    }

    fn code(self) -> u8 {
        match self {
            Self::None => GR_NONE,
            Self::Wrap => GR_WRAP,
            Self::Reflect => GR_REFLECT,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GradientChannelMode {
    #[default]
    Colors,
    Transparency,
}

impl GradientChannelMode {
    pub const ALL: [Self; 2] = [Self::Colors, Self::Transparency];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Colors => "colors",
            Self::Transparency => "transparency",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GradientParams {
    pub shape: GradientShape,
    pub repeat: GradientRepeat,
    pub channel_mode: GradientChannelMode,
    pub dither: bool,
    pub blend: StrokeBlend,
}

impl Default for GradientParams {
    fn default() -> Self {
        Self {
            shape: GradientShape::Linear,
            repeat: GradientRepeat::None,
            channel_mode: GradientChannelMode::Colors,
            dither: false,
            blend: StrokeBlend::Normal,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GradientHandle {
    Start,
    End,
    Mid,
}

#[derive(Clone)]
pub struct GradientSession {
    pub start: Vec2,
    pub end: Vec2,
    pub primary: Pixel,
    pub secondary: Pixel,
    pub swapped: bool,
    pub params: GradientParams,
    pub dragging: Option<HandleDrag<GradientHandle, (Vec2, Vec2)>>,
}

impl GradientSession {
    pub fn new(
        start: Vec2,
        end: Vec2,
        primary: Pixel,
        secondary: Pixel,
        swapped: bool,
        params: GradientParams,
    ) -> Self {
        Self {
            start,
            end,
            primary,
            secondary,
            swapped,
            params,
            dragging: None,
        }
    }

    pub fn nudge(&mut self, dx: f32, dy: f32) {
        let delta = vec2(dx, dy);
        self.start += delta;
        self.end += delta;
    }

    pub fn render_preview(
        &self,
        base_layer: &[Pixel],
        size: Point,
        selection: Option<&Selection>,
    ) -> Vec<Pixel> {
        if size.0 == 0 || size.1 == 0 {
            return base_layer.to_vec();
        }
        self.render_region(base_layer, size, selection, paint::whole(size))
            .unwrap_or_else(|_| base_layer.to_vec())
    }

    pub fn render_region(
        &self,
        base_layer: &[Pixel],
        size: Point,
        selection: Option<&Selection>,
        region: Bounds,
    ) -> io::Result<Vec<Pixel>> {
        if size.0 == 0 || size.1 == 0 {
            return Ok(Vec::new());
        }
        let mut out = paint::crop(base_layer, size, region)?;
        let active = match selection {
            Some(sel) => match sel.bounds(size) {
                Some(bounds) => (
                    (bounds.0.0.max(region.0.0), bounds.0.1.max(region.0.1)),
                    (bounds.1.0.min(region.1.0), bounds.1.1.min(region.1.1)),
                ),
                None => return Ok(out),
            },
            None => region,
        };
        if active.0.0 > active.1.0 || active.0.1 > active.1.1 {
            return Ok(out);
        }
        let w = size.0 as usize;
        let reg_w = (region.1.0 - region.0.0 + 1) as usize;
        let ((x0, y0), (x1, y1)) = active;
        let (x0, x1) = (x0 as usize, x1 as usize);
        let (y0, y1) = (y0 as usize, y1 as usize);
        let span_w = x1 - x0 + 1;
        let (col_a, col_b) = if self.swapped {
            (self.secondary, self.primary)
        } else {
            (self.primary, self.secondary)
        };
        // Evaluate `t` at 4x4 SSAA coordinates and apply Bayer dithering afterwards in canvas space.
        let grad = Grad {
            typ: self.params.shape.code(),
            repeat: self.params.repeat.code(),
            flags: 0,
            col_a: col_a.to_argb_u32(),
            col_b: col_b.to_argb_u32(),
            sx: f64::from(self.start.x) * 4.0,
            sy: f64::from(self.start.y) * 4.0,
            ex: f64::from(self.end.x) * 4.0,
            ey: f64::from(self.end.y) * 4.0,
        };
        let [ra, ga, ba, aa] = col_a.0.map(u64::from);
        let [rb, gb, bb, ab] = col_b.0.map(u64::from);
        let is_colors = self.params.channel_mode == GradientChannelMode::Colors;
        let scratch = || {
            (
                vec![0i32; span_w * 4],
                vec![[0u64; 4]; span_w],
                vec![0u64; span_w],
            )
        };
        let start_gx = (x0 as i32) * 4;
        for_each_row_with(
            &mut out,
            reg_w,
            scratch,
            |(t_row, acc_rgba, acc_t), ry, row| {
                let y = region.0.1 as usize + ry;
                if y < y0 || y > y1 {
                    return;
                }
                if is_colors {
                    acc_rgba.fill([0; 4]);
                } else {
                    acc_t.fill(0);
                }
                for sy in 0..4 {
                    let gy = (y as i32) * 4 + sy;
                    grad_t_span(t_row, start_gx, gy, &grad);
                    if is_colors {
                        for (i, acc) in acc_rgba.iter_mut().enumerate() {
                            for sx in 0..4 {
                                let t =
                                    u64::try_from(t_row[i * 4 + sx].clamp(0, 16_384)).unwrap_or(0);
                                let it = 16_384 - t;
                                let a14 = it * aa + t * ab;
                                acc[0] += (it * ra + t * rb) * a14;
                                acc[1] += (it * ga + t * gb) * a14;
                                acc[2] += (it * ba + t * bb) * a14;
                                acc[3] += a14;
                            }
                        }
                    } else {
                        for (i, acc) in acc_t.iter_mut().enumerate() {
                            for sx in 0..4 {
                                *acc +=
                                    u64::try_from(t_row[i * 4 + sx].clamp(0, 16_384)).unwrap_or(0);
                            }
                        }
                    }
                }
                let rx_offset = x0 - region.0.0 as usize;
                for (i, x) in (x0..=x1).enumerate() {
                    let cov = selection.map_or(255, |sel| sel.coverage_u8((x as u32, y as u32)));
                    if cov == 0 {
                        continue;
                    }
                    let base = base_layer[y * w + x];
                    let bias_14 = u64::from(if self.params.dither {
                        BAYER[(y & 3) * 4 + (x & 3)]
                    } else {
                        8192
                    });
                    if is_colors {
                        let sum_a = acc_rgba[i][3];
                        let fg = if sum_a == 0 {
                            Pixel::default()
                        } else {
                            let avg_a = ((sum_a + (bias_14 << 4)) >> 18).min(255) as u8;
                            let ch = |c: usize| {
                                let c14 = (acc_rgba[i][c] + sum_a / 2) / sum_a;
                                ((c14 + bias_14) >> 14).min(255) as u8
                            };
                            Pixel([ch(0), ch(1), ch(2), avg_a])
                        };
                        row[rx_offset + i] =
                            tolerance::blend_covered(fg, base, cov, self.params.blend);
                    } else {
                        let sum_t = acc_t[i];
                        let sum_a = (262_144 - sum_t) * aa + sum_t * ab;
                        let ramp = ((sum_a + (bias_14 << 4)) >> 18).min(255) as u8;
                        let fg = base.scale_alpha(ramp);
                        row[rx_offset + i] =
                            tolerance::blend_covered(fg, base, cov, StrokeBlend::Overwrite);
                    }
                }
            },
        );
        Ok(out)
    }
}

pub fn snap_if(anchor: Vec2, end: Vec2, constrain: bool) -> Vec2 {
    if !constrain {
        return end;
    }
    let delta = end - anchor;
    let len = math::hypot_f32(delta.x, delta.y);
    if len < 1e-4 {
        return end;
    }
    let angle = math::atan2_f32(delta.y, delta.x);
    let step = std::f32::consts::FRAC_PI_4 / 3.0; // 15 deg
    let snapped = (angle / step).round() * step;
    let (sin, cos) = math::sin_cos_f32(snapped);
    anchor + Vec2::new(cos, sin) * len
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dither_produces_bayer_variation_across_canvas_and_render_region_matches_crop()
    -> io::Result<()> {
        let size = (32, 8);
        let base = vec![Pixel([255, 255, 255, 255]); size.0 as usize * size.1 as usize];
        for channel_mode in GradientChannelMode::ALL {
            let params_dither = GradientParams {
                channel_mode,
                dither: true,
                ..GradientParams::default()
            };
            let params_flat = GradientParams {
                channel_mode,
                dither: false,
                ..GradientParams::default()
            };
            let (a, b) = match channel_mode {
                GradientChannelMode::Colors => {
                    (Pixel([100, 100, 100, 255]), Pixel([101, 101, 101, 255]))
                }
                GradientChannelMode::Transparency => (Pixel([0, 0, 0, 100]), Pixel([0, 0, 0, 101])),
            };
            let dithered =
                GradientSession::new(vec2(0.0, 0.0), vec2(32.0, 0.0), a, b, false, params_dither)
                    .render_preview(&base, size, None);
            let flat =
                GradientSession::new(vec2(0.0, 0.0), vec2(32.0, 0.0), a, b, false, params_flat)
                    .render_preview(&base, size, None);
            assert_ne!(dithered, flat);
            // Midpoint columns sit at constant `x` across rows, so vertical rows vary with Bayer y.
            let col16: Vec<Pixel> = (0..8).map(|y| dithered[y * 32 + 16]).collect();
            assert!(
                col16.windows(2).any(|w| w[0] != w[1]),
                "expected vertical Bayer dither variation in {channel_mode:?}: {col16:?}"
            );
        }

        let session = GradientSession::new(
            vec2(2.0, 1.0),
            vec2(28.0, 6.0),
            Pixel([220, 40, 20, 200]),
            Pixel([20, 80, 240, 80]),
            false,
            GradientParams {
                dither: true,
                ..GradientParams::default()
            },
        );
        let sel = Selection::new(crate::selection::Shape::Ellipse, (4, 1), (26, 6));
        let full = session.render_preview(&base, size, Some(&sel));
        let region = ((3, 1), (27, 6));
        assert_eq!(
            session.render_region(&base, size, Some(&sel), region)?,
            paint::crop(&full, size, region)?
        );
        assert_eq!(
            session.render_region(&[], (0, 0), None, ((0, 0), (0, 0)))?,
            Vec::new()
        );
        Ok(())
    }
}
