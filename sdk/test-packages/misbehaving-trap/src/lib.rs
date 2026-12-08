//! Misbehaving package: `render_tile` traps on purpose.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect,
};

#[derive(Default)]
pub struct Misbehaving;

impl EffectPlugin for Misbehaving {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            0,
            BorderMode::Clamp,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn render_tile(
        &self,
        _ctx: &OperationContext,
        _params: &Params,
        _reduction: Option<&[u8]>,
        _src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        let _ = dst;
        core::arch::wasm32::unreachable()
    }
}

export_effect!(Misbehaving);
