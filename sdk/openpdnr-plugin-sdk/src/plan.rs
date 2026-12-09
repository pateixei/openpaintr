//! The render plan an effect returns from `plan_render`.

use crate::wit;

pub use crate::wit::{BorderMode, PixelFormat, Schedule};

/// How a render is split and what it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderPlan {
    /// Pixels of input needed around each output tile.
    pub halo: u32,
    /// How the input beyond the document's edge is filled.
    pub border: BorderMode,
    /// The pixel format. `Rgba8Unorm` is the only format in 1.0.
    pub format: PixelFormat,
    /// How tiles or strips are scheduled across the output area.
    pub schedule: Schedule,
}

impl RenderPlan {
    /// A plan that runs on the CPU, one tile at a time.
    pub fn cpu_tiles(halo: u32, border: BorderMode, format: PixelFormat) -> Self {
        Self {
            halo,
            border,
            format,
            schedule: Schedule::ParallelTiles,
        }
    }

    /// A plan that runs on the CPU in ordered strips from top to bottom.
    pub fn cpu_strips(halo: u32, border: BorderMode, format: PixelFormat) -> Self {
        Self {
            halo,
            border,
            format,
            schedule: Schedule::OrderedStrips,
        }
    }

    #[doc(hidden)]
    pub fn into_wit(self) -> wit::RenderPlan {
        wit::RenderPlan {
            halo: self.halo,
            border: self.border,
            format: self.format,
            schedule: self.schedule,
            passes: crate::Vec::new(),
        }
    }
}
