use std::io;

use emath::{Vec2, vec2};
use gfx::gradient::{
    GF_ALPHA_MODE, GF_DITHER, GR_NONE, GR_REFLECT, GR_WRAP, GT_CONICAL, GT_DIAMOND, GT_LINEAR,
    GT_LINEAR_REFLECTED, GT_RADIAL, GT_SPIRAL_CCW, GT_SPIRAL_CW, Grad, grad_alpha_span, grad_span,
};
use openpaintr_core::math;
use openpaintr_core::{Pixel, for_each_row_with};

use super::{
    drag::HandleDrag,
    paint,
    selection::{Bounds, Point, Selection},
    tolerance::{self, StrokeBlend},
};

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

    /// Renders only `region` into a tightly packed buffer initialized from
    /// `base_layer`, avoiding a full-layer allocation on preview frames (Rule C5).
    pub fn render_region(
        &self,
        base_layer: &[Pixel],
        size: Point,
        selection: Option<&Selection>,
        region: Bounds,
    ) -> io::Result<Vec<Pixel>> {
        let mut out = paint::crop(base_layer, size, region)?;
        if size.0 == 0 || size.1 == 0 {
            return Ok(out);
        }
        let ((rx0, ry0), (rx1, ry1)) = region;
        let reg_w = (rx1 - rx0 + 1) as usize;
        let active = match selection {
            Some(sel) => {
                let Some(((sx0, sy0), (sx1, sy1))) = sel.bounds(size) else {
                    return Ok(out);
                };
                let x0 = rx0.max(sx0);
                let y0 = ry0.max(sy0);
                let x1 = rx1.min(sx1).min(size.0 - 1);
                let y1 = ry1.min(sy1).min(size.1 - 1);
                if x0 > x1 || y0 > y1 {
                    return Ok(out);
                }
                ((x0, y0), (x1, y1))
            }
            None => ((rx0, ry0), (rx1.min(size.0 - 1), ry1.min(size.1 - 1))),
        };
        let ((x0, y0), (x1, y1)) = active;
        let rel_x0 = (x0 - rx0) as usize;
        let rel_y0 = (y0 - ry0) as usize;
        let rel_y1 = (y1 - ry0) as usize;
        self.render_rows(
            &mut out[rel_y0 * reg_w..(rel_y1 + 1) * reg_w],
            reg_w,
            rel_x0,
            base_layer,
            size.0 as usize,
            selection,
            ((x0, y0), (x1, y1)),
        );
        Ok(out)
    }

    pub fn render_preview(
        &self,
        base_layer: &[Pixel],
        size: Point,
        selection: Option<&Selection>,
    ) -> Vec<Pixel> {
        let w = size.0 as usize;
        let mut out = base_layer.to_vec();
        if size.0 == 0 || size.1 == 0 {
            return out;
        }
        let ((x0, y0), (x1, y1)) = match selection {
            Some(sel) => match sel.bounds(size) {
                Some(((sx0, sy0), (sx1, sy1))) => {
                    let x1 = sx1.min(size.0 - 1);
                    let y1 = sy1.min(size.1 - 1);
                    if sx0 > x1 || sy0 > y1 {
                        return out;
                    }
                    ((sx0, sy0), (x1, y1))
                }
                None => return out,
            },
            None => ((0, 0), (size.0 - 1, size.1 - 1)),
        };
        self.render_rows(
            &mut out[y0 as usize * w..(y1 as usize + 1) * w],
            w,
            x0 as usize,
            base_layer,
            w,
            selection,
            ((x0, y0), (x1, y1)),
        );
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn render_rows(
        &self,
        out_rows: &mut [Pixel],
        out_stride: usize,
        out_x0: usize,
        base_layer: &[Pixel],
        base_stride: usize,
        selection: Option<&Selection>,
        ((x0, y0), (x1, _y1)): Bounds,
    ) {
        let (x0, x1) = (x0 as usize, x1 as usize);
        let y0 = y0 as usize;
        let span_w = x1 - x0 + 1;
        let (col_a, col_b) = if self.swapped {
            (self.secondary, self.primary)
        } else {
            (self.primary, self.secondary)
        };
        let mut flags = if self.params.dither { GF_DITHER } else { 0 };
        if self.params.channel_mode == GradientChannelMode::Transparency {
            flags |= GF_ALPHA_MODE;
        }
        // Evaluate at 4x4 SSAA coordinates so rotated/conical/spiral ramps stay anti-aliased.
        let grad = Grad {
            typ: self.params.shape.code(),
            repeat: self.params.repeat.code(),
            flags,
            col_a: col_a.to_argb_u32(),
            col_b: col_b.to_argb_u32(),
            sx: f64::from(self.start.x) * 4.0,
            sy: f64::from(self.start.y) * 4.0,
            ex: f64::from(self.end.x) * 4.0,
            ey: f64::from(self.end.y) * 4.0,
        };
        // Each row is computed on its own, with scratch buffers sized to the active span.
        let is_colors = self.params.channel_mode == GradientChannelMode::Colors;
        let scratch = || {
            (
                if is_colors {
                    vec![0u8; span_w * 4 * 4]
                } else {
                    Vec::new()
                },
                if is_colors {
                    Vec::new()
                } else {
                    vec![0u8; span_w * 4]
                },
                vec![[0u32; 4]; span_w],
            )
        };
        let start_gx = (x0 as i32) * 4;
        for_each_row_with(
            out_rows,
            out_stride,
            scratch,
            |(sub_row, alpha_row, acc_rgba), row_idx, row| {
                let y = y0 + row_idx;
                acc_rgba.fill([0; 4]);
                for sy in 0..4 {
                    let gy = (y as i32) * 4 + sy;
                    match self.params.channel_mode {
                        GradientChannelMode::Colors => {
                            grad_span(sub_row, start_gx, gy, &grad);
                            for (i, acc) in acc_rgba.iter_mut().enumerate() {
                                for sx in 0..4 {
                                    let off = (i * 4 + sx) * 4;
                                    // gfx uses BGRA in little-endian memory (FMT_ARGB)
                                    let Pixel([r, g, b, a]) = Pixel::from_bgra(
                                        sub_row[off..off + 4].try_into().expect("4 bytes"),
                                    );
                                    let a32 = u32::from(a);
                                    acc[0] += u32::from(r) * a32;
                                    acc[1] += u32::from(g) * a32;
                                    acc[2] += u32::from(b) * a32;
                                    acc[3] += a32;
                                }
                            }
                        }
                        GradientChannelMode::Transparency => {
                            grad_alpha_span(alpha_row, start_gx, gy, &grad);
                            for (i, acc) in acc_rgba.iter_mut().enumerate() {
                                for sx in 0..4 {
                                    acc[3] += u32::from(alpha_row[i * 4 + sx]);
                                }
                            }
                        }
                    }
                }
                for (i, x) in (x0..=x1).enumerate() {
                    let cov = selection.map_or(255, |sel| sel.coverage_u8((x as u32, y as u32)));
                    if cov == 0 {
                        continue;
                    }
                    let base = base_layer[y * base_stride + x];
                    match self.params.channel_mode {
                        GradientChannelMode::Colors => {
                            let sum_a = acc_rgba[i][3];
                            let fg = if sum_a == 0 {
                                Pixel::default()
                            } else {
                                let avg_a = super::stroke_raster::avg16_u8(sum_a);
                                Pixel([
                                    ((acc_rgba[i][0] + sum_a / 2) / sum_a).min(255) as u8,
                                    ((acc_rgba[i][1] + sum_a / 2) / sum_a).min(255) as u8,
                                    ((acc_rgba[i][2] + sum_a / 2) / sum_a).min(255) as u8,
                                    avg_a,
                                ])
                            };
                            row[out_x0 + i] =
                                tolerance::blend_covered(fg, base, cov, self.params.blend);
                        }
                        GradientChannelMode::Transparency => {
                            let ramp = super::stroke_raster::avg16_u8(acc_rgba[i][3]);
                            let fg = base.scale_alpha(ramp);
                            row[out_x0 + i] =
                                tolerance::blend_covered(fg, base, cov, StrokeBlend::Overwrite);
                        }
                    }
                }
            },
        );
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
