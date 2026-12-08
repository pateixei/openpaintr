//! Histogram Mean: lightens or darkens each pixel toward the selection's mean brightness.
//!
//! The reduction sums `(R + G + B) × weight` and the weights, where the weight
//! is the selection's coverage of the pixel, or 255 without a selection.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect,
};

#[derive(Default)]
pub struct HistogramMean;

/// Two little-endian `u64` values: the weighted sum and the total weight.
fn pair_bytes(first: u64, second: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(16);
    out.extend_from_slice(&first.to_le_bytes());
    out.extend_from_slice(&second.to_le_bytes());
    out
}

fn read_pair(bytes: &[u8]) -> Result<(u64, u64), String> {
    if bytes.len() != 16 {
        return Err(format!("expected a 16-byte partial, got {}", bytes.len()));
    }
    let mut first = [0u8; 8];
    let mut second = [0u8; 8];
    first.copy_from_slice(&bytes[..8]);
    second.copy_from_slice(&bytes[8..]);
    Ok((u64::from_le_bytes(first), u64::from_le_bytes(second)))
}

impl EffectPlugin for HistogramMean {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            0,
            BorderMode::Clamp,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn reduce_tile(
        &self,
        _ctx: &OperationContext,
        _params: &Params,
        src: &TileView,
        coverage: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        let (width, height) = (src.width(), src.height());
        if let Some(coverage) = coverage {
            if coverage.len() != (width * height) as usize {
                return Err(format!(
                    "expected {} coverage bytes, got {}",
                    width * height,
                    coverage.len()
                ));
            }
        }
        let (mut sum, mut weight_sum) = (0u64, 0u64);
        for y in 0..height {
            for x in 0..width {
                let [r, g, b, _] = src.rgba8(x as i32, y as i32);
                let index = (y * width + x) as usize;
                let weight = coverage.map_or(255, |coverage| coverage[index]) as u64;
                sum += (u64::from(r) + u64::from(g) + u64::from(b)) * weight;
                weight_sum += weight;
            }
        }
        Ok(pair_bytes(sum, weight_sum))
    }

    fn finish_reduction(
        &self,
        _ctx: &OperationContext,
        _params: &Params,
        partials: Vec<Vec<u8>>,
    ) -> Result<Vec<u8>, String> {
        let (mut sum, mut weight_sum) = (0u64, 0u64);
        for partial in &partials {
            let (partial_sum, partial_weight) = read_pair(partial)?;
            sum += partial_sum;
            weight_sum += partial_weight;
        }
        Ok(pair_bytes(sum, weight_sum))
    }

    fn render_tile(
        &self,
        _ctx: &OperationContext,
        _params: &Params,
        reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        let bytes = reduction.ok_or_else(|| String::from("missing reduction"))?;
        let (sum, weight_sum) = read_pair(bytes)?;
        let mean = if weight_sum == 0 {
            128
        } else {
            (sum / (3 * weight_sum)) as i32
        };
        let shift = 128 - mean;
        let lift = |channel: u8| (i32::from(channel) + shift).clamp(0, 255) as u8;
        for y in 0..dst.height() {
            for x in 0..dst.width() {
                let [r, g, b, a] = src.rgba8(x as i32, y as i32);
                dst.set_rgba8(x, y, [lift(r), lift(g), lift(b), a]);
            }
        }
        Ok(())
    }
}

export_effect!(HistogramMean);

#[cfg(test)]
mod ui_file {
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("histogram-mean", false).build();
        assert_eq!(built, include_str!("../ui.json"));
    }
}
