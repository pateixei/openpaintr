//! Invert Colors: the package twin of the native adjustment, used by the parity test.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect,
};

#[derive(Default)]
pub struct InvertColors;

impl EffectPlugin for InvertColors {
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
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        for y in 0..dst.height() {
            for x in 0..dst.width() {
                let [r, g, b, a] = src.rgba8(x as i32, y as i32);
                dst.set_rgba8(x, y, [255 - r, 255 - g, 255 - b, a]);
            }
        }
        Ok(())
    }
}

export_effect!(InvertColors);

#[cfg(test)]
mod ui_file {
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("invert-colors", false).build();
        assert_eq!(built, include_str!("../ui.json"));
    }
}
