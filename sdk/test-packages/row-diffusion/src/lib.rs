//! Row Diffusion: vertical 1D error diffusion across ordered strips.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect,
};

#[derive(Default)]
pub struct RowDiffusion;

impl EffectPlugin for RowDiffusion {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_strips(
            0,
            BorderMode::Clamp,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn render_strip(
        &self,
        _ctx: &OperationContext,
        _params: &Params,
        _reduction: Option<&[u8]>,
        src: &TileView,
        carry: Option<&[u8]>,
        dst: &mut TileMut,
    ) -> Result<Vec<u8>, String> {
        let width = dst.width() as usize;
        let mut errors = match carry {
            None => vec![0_i16; width],
            Some(bytes) => {
                if bytes.len() != width * 2 {
                    return Err(format!(
                        "expected {} carry bytes for strip width {width}, got {}",
                        width * 2,
                        bytes.len()
                    ));
                }
                bytes
                    .chunks_exact(2)
                    .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
                    .collect()
            }
        };

        for y in 0..dst.height() {
            for x in 0..dst.width() {
                let [r, _, _, a] = src.rgba8(x as i32, y as i32);
                let adjusted = i32::from(r) + i32::from(errors[x as usize]);
                let out = if adjusted >= 128 { 255_u8 } else { 0_u8 };
                errors[x as usize] = (adjusted - i32::from(out))
                    .clamp(i32::from(i16::MIN), i32::from(i16::MAX))
                    as i16;
                dst.set_rgba8(x, y, [out, out, out, a]);
            }
        }

        let mut next_carry = Vec::with_capacity(width * 2);
        for err in errors {
            next_carry.extend_from_slice(&err.to_le_bytes());
        }
        Ok(next_carry)
    }
}

export_effect!(RowDiffusion);

#[cfg(test)]
mod ui_file {
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("row-diffusion", false).build();
        assert_eq!(built, include_str!("../ui.json"));
    }
}
