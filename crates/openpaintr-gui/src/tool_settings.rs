//! The options of the painting, selection, and vector tools.

use openpaintr_core::Pixel;

use super::gradient_tool::GradientParams;
use super::selection::Combine;
use super::text_tool::TextParams;
use super::tolerance::{AlphaMatchMode, FillPattern, StrokeBlend};
use super::vector_tools::{LineCurveParams, ShapeParams};

/// What the toolbar sets: sizes, colors matching, blending, and the options of
/// each tool.
pub(super) struct ToolSettings {
    pub(super) diameter: u32,
    pub(super) pencil_diameter: u32,
    pub(super) hardness: u8,
    pub(super) spacing: u8,
    pub(super) fill_pattern: FillPattern,
    pub(super) stroke_blend: StrokeBlend,
    pub(super) selection_combine: Combine,
    pub(super) selection_feather: u8,
    pub(super) color_tolerance: u8,
    pub(super) alpha_match: AlphaMatchMode,
    pub(super) wand_contiguous: bool,
    pub(super) wand_composite: bool,
    pub(super) bucket_contiguous: bool,
    pub(super) bucket_composite: bool,
    pub(super) eyedropper_composite: bool,
    pub(super) eyedropper_stay: bool,
    // Per-tool options. `stroke_blend`, `fill_pattern` and `shape_thickness`
    // are shared between tools and stay the source of truth for those fields:
    // read these through `*_params()` so the shared values are applied.
    pub(super) gradient: GradientParams,
    pub(super) line_curve: LineCurveParams,
    pub(super) shape: ShapeParams,
    pub(super) text: TextParams,
    pub(super) shape_thickness: u32,
    pub(super) recolor_target: Option<Pixel>,
}

impl Default for ToolSettings {
    fn default() -> Self {
        Self {
            diameter: 12,
            pencil_diameter: 1,
            hardness: 100,
            spacing: 15,
            fill_pattern: FillPattern::Solid,
            stroke_blend: StrokeBlend::Normal,
            selection_combine: Combine::Replace,
            selection_feather: 0,
            color_tolerance: 25,
            alpha_match: AlphaMatchMode::Premultiplied,
            wand_contiguous: true,
            wand_composite: false,
            bucket_contiguous: true,
            bucket_composite: false,
            eyedropper_composite: false,
            eyedropper_stay: true,
            gradient: GradientParams::default(),
            line_curve: LineCurveParams::default(),
            shape: ShapeParams::default(),
            text: TextParams::default(),
            shape_thickness: LineCurveParams::default().thickness,
            recolor_target: None,
        }
    }
}

impl ToolSettings {
    pub(super) fn gradient_params(&self) -> GradientParams {
        GradientParams {
            blend: self.stroke_blend,
            ..self.gradient
        }
    }

    pub(super) fn set_gradient_params(&mut self, p: GradientParams) {
        self.stroke_blend = p.blend;
        self.gradient = p;
    }

    pub(super) fn line_curve_params(&self) -> LineCurveParams {
        LineCurveParams {
            thickness: self.shape_thickness,
            blend: self.stroke_blend,
            ..self.line_curve
        }
    }

    pub(super) fn set_line_curve_params(&mut self, p: LineCurveParams) {
        self.shape_thickness = p.thickness;
        self.stroke_blend = p.blend;
        self.line_curve = p;
    }

    pub(super) fn shape_params(&self) -> ShapeParams {
        ShapeParams {
            thickness: self.shape_thickness,
            pattern: self.fill_pattern,
            blend: self.stroke_blend,
            ..self.shape
        }
    }

    pub(super) fn set_shape_params(&mut self, p: ShapeParams) {
        self.shape_thickness = p.thickness;
        self.fill_pattern = p.pattern;
        self.stroke_blend = p.blend;
        self.shape = p;
    }

    pub(super) fn text_params(&self) -> TextParams {
        TextParams {
            blend: self.stroke_blend,
            ..self.text.clone()
        }
    }

    pub(super) fn set_text_params(&mut self, p: TextParams) {
        self.stroke_blend = p.blend;
        self.text = p;
    }
}
