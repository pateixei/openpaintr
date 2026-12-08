//! Misbehaving package: `render_tile` reads a file, which needs the filesystem interface.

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
        let _ = std::fs::read("probe.txt");
        let _ = dst;
        Ok(())
    }
}

export_effect!(Misbehaving);
