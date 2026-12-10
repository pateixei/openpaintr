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
        // The Wasm `unreachable` instruction traps the instance; on the host,
        // where the package's own unit tests build, a panic stands in for it.
        #[cfg(target_arch = "wasm32")]
        {
            core::arch::wasm32::unreachable()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            panic!("misbehaving-trap traps only as a Wasm component")
        }
    }
}

export_effect!(Misbehaving);
