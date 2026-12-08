//! The trait an effect implements.

use alloc::{string::String, vec::Vec};

use crate::{
    meta::OperationContext,
    params::Params,
    plan::RenderPlan,
    tile::{TileMut, TileView},
};

/// One effect or adjustment. The host calls these methods through the
/// exported `Guest` implementation; `export_effect!` connects the two.
///
/// Only [`plan_render`](EffectPlugin::plan_render) and
/// [`render_tile`](EffectPlugin::render_tile) are required. The reduction
/// methods are needed only by an entry that declares `needs_reduction`.
pub trait EffectPlugin {
    /// Checks and normalizes parameters before a render. The default keeps them.
    fn validate_params(&self, _ctx: &OperationContext, params: Params) -> Result<Params, String> {
        Ok(params)
    }

    /// The halo, border, and format for this call.
    fn plan_render(&self, ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String>;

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
        ctx: &OperationContext,
        params: &Params,
        reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String>;
}
