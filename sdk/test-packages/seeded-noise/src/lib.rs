//! Add Noise: the example of docs/extensibility.md, section 2. Deterministic in
//! the seed, the pixel position, and the input.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect,
};

#[derive(Default)]
pub struct AddNoisePlugin;

impl EffectPlugin for AddNoisePlugin {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        // Each pixel depends only on itself and its (x, y) position, so the halo is zero.
        Ok(RenderPlan::cpu_tiles(
            0,
            BorderMode::Clamp,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn render_tile(
        &self,
        ctx: &OperationContext,
        params: &Params,
        _reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        let strength = (params.f32_or("intensity", 25.0) / 100.0 * 127.0) as i32;
        let mono = params.bool_or("mono", false);
        let seed = params.seed_or("seed", ctx.seed);

        for y in 0..dst.height() {
            for x in 0..dst.width() {
                let gx = dst.origin_x() + x;
                let gy = dst.origin_y() + y;
                let [r, g, b, a] = src.rgba8(x as i32, y as i32);

                if a == 0 || strength == 0 {
                    dst.set_rgba8(x, y, [r, g, b, a]);
                    continue;
                }

                let h = hash_2d(gx, gy, seed);
                let delta = |shift: u32| -> i32 {
                    let v = ((h >> shift) & 0xff) as i32;
                    ((v - 128) * strength) / 128
                };

                let (dr, dg, db) = if mono {
                    let d = delta(0);
                    (d, d, d)
                } else {
                    (delta(0), delta(8), delta(16))
                };

                dst.set_rgba8(
                    x,
                    y,
                    [
                        (r as i32 + dr).clamp(0, 255) as u8,
                        (g as i32 + dg).clamp(0, 255) as u8,
                        (b as i32 + db).clamp(0, 255) as u8,
                        a,
                    ],
                );
            }
        }
        Ok(())
    }
}

fn hash_2d(x: u32, y: u32, seed: u64) -> u64 {
    let mut z = seed ^ (u64::from(x) << 32) ^ u64::from(y);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

export_effect!(AddNoisePlugin);

#[cfg(test)]
mod ui_file {
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("add-noise", true)
            .float("intensity", "param.intensity", 0.0, 100.0, 25.0)
            .checkbox("mono", "param.mono", false)
            .seed("seed", "param.seed", 42)
            .build();
        assert_eq!(built, include_str!("../ui.json"));
    }
}
