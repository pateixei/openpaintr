//! A transform being adjusted: what moves, and how.

use emath::Vec2;

use super::{
    floating::Image,
    geometry::{Affine, Resampling},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransformTarget {
    Mask,
    Pixels,
    Layer,
}

impl TransformTarget {
    pub fn short_label_key(self) -> &'static str {
        match self {
            Self::Mask => "move-selection",
            Self::Pixels => "move-pixels",
            Self::Layer => "transform-layer",
        }
    }
}

pub struct TransformState {
    pub target: TransformTarget,
    pub affine: Affine,
    pub method: Resampling,
    pub floating: Option<Image>,
    pub clone_source: bool,
    /// The corners of the content before the transform, in canvas pixels.
    pub bounds: (Vec2, Vec2),
}

impl TransformState {
    pub fn new(target: TransformTarget, affine: Affine, bounds: (Vec2, Vec2)) -> Self {
        Self {
            target,
            affine,
            bounds,
            method: Resampling::Nearest,
            floating: None,
            clone_source: false,
        }
    }

    pub fn with_floating(affine: Affine, bounds: (Vec2, Vec2), floating: Image) -> Self {
        Self {
            target: TransformTarget::Pixels,
            affine,
            bounds,
            method: Resampling::Bilinear,
            floating: Some(floating),
            clone_source: false,
        }
    }

    pub fn nudge(&mut self, dx: f64, dy: f64) {
        self.affine.shift.0 += dx;
        self.affine.shift.1 += dy;
    }

    pub fn move_pivot(&mut self, world: Vec2) {
        let world_pt = (f64::from(world.x), f64::from(world.y));
        let new_center = self.affine.inverse(world_pt);
        if !new_center.0.is_finite() || !new_center.1.is_finite() {
            return;
        }
        self.affine.center = new_center;
        self.affine.shift = (world_pt.0 - new_center.0, world_pt.1 - new_center.1);
    }
}
