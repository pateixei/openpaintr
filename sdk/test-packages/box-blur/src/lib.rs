//! Box Blur: the integer mean over a square window, with a halo equal to the radius.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect,
};

#[derive(Default)]
pub struct BoxBlur;

/// The `radius` parameter, limited to the range of the control.
fn radius(params: &Params) -> u32 {
    params.i32_or("radius", 2).clamp(0, 16) as u32
}

impl EffectPlugin for BoxBlur {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            radius(params),
            BorderMode::Clamp,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn render_tile(
        &self,
        _ctx: &OperationContext,
        params: &Params,
        _reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        let radius = radius(params) as i32;
        let count = ((2 * radius + 1) * (2 * radius + 1)) as u32;
        for y in 0..dst.height() {
            for x in 0..dst.width() {
                let mut sums = [0u32; 4];
                for dy in -radius..=radius {
                    for dx in -radius..=radius {
                        let pixel = src.rgba8(x as i32 + dx, y as i32 + dy);
                        for (sum, channel) in sums.iter_mut().zip(pixel) {
                            *sum += u32::from(channel);
                        }
                    }
                }
                dst.set_rgba8(x, y, sums.map(|sum| (sum / count) as u8));
            }
        }
        Ok(())
    }
}

export_effect!(BoxBlur);

#[cfg(test)]
mod ui_file {
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("box-blur", true)
            .int("radius", "param.radius", 0, 16, 2)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }
}
