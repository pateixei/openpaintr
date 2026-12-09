//! The trait an effect implements.

use alloc::{string::String, vec::Vec};

use crate::{
    meta::OperationContext,
    params::Params,
    plan::RenderPlan,
    source::SourceRect,
    tile::{TileMut, TileRegion, TileView},
};

/// One effect or adjustment. The host calls these methods through the
/// exported `Guest` implementation; `export_effect!` connects the two.
///
/// [`plan_render`](EffectPlugin::plan_render) is required, and an effect
/// implements [`render_tile`](EffectPlugin::render_tile) (for `ParallelTiles`)
/// or [`render_strip`](EffectPlugin::render_strip) (for `OrderedStrips`). The
/// reduction methods are needed only by an entry that declares `needs_reduction`.
pub trait EffectPlugin {
    /// Checks and normalizes parameters before a render. The default keeps them.
    fn validate_params(&self, _ctx: &OperationContext, params: Params) -> Result<Params, String> {
        Ok(params)
    }

    /// The halo, border, format, and schedule for this call.
    fn plan_render(&self, ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String>;

    /// Declares source rectangles in document coordinates needed beyond the
    /// halo for `region`. Called only when `capabilities.source_regions` is true.
    fn source_regions(
        &self,
        _ctx: &OperationContext,
        _params: &Params,
        _region: &TileRegion,
    ) -> Result<Vec<SourceRect>, String> {
        Ok(Vec::new())
    }

    /// Reduces one tile of the source to a partial result. `coverage` holds one
    /// byte per output pixel, row by row, without the halo, or is `None`.
    fn reduce_tile(
        &self,
        _ctx: &OperationContext,
        _params: &Params,
        _src: &TileView,
        _coverage: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        Err(String::from("no reduction"))
    }

    /// Combines the partial results of every tile.
    fn finish_reduction(
        &self,
        _ctx: &OperationContext,
        _params: &Params,
        _partials: Vec<Vec<u8>>,
    ) -> Result<Vec<u8>, String> {
        Err(String::from("no reduction"))
    }

    /// Writes the output of one tile. `reduction` is the result of
    /// `finish_reduction`, or `None` when the entry has no reduction.
    fn render_tile(
        &self,
        _ctx: &OperationContext,
        _params: &Params,
        _reduction: Option<&[u8]>,
        _src: &TileView,
        _dst: &mut TileMut,
    ) -> Result<(), String> {
        Err(String::from("no parallel tiles"))
    }

    /// Writes the output of one ordered strip and returns the carry bytes for
    /// the next strip. Called when `plan_render` sets `Schedule::OrderedStrips`.
    fn render_strip(
        &self,
        _ctx: &OperationContext,
        _params: &Params,
        _reduction: Option<&[u8]>,
        _src: &TileView,
        _carry: Option<&[u8]>,
        _dst: &mut TileMut,
    ) -> Result<Vec<u8>, String> {
        Err(String::from("no ordered strips"))
    }
}
