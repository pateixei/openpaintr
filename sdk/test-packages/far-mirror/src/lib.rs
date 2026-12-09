//! Far Mirror: reads the mirrored rectangle through declared source regions.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, SourceRect,
    TileMut, TileRegion, TileView, export_effect,
};

#[derive(Default)]
pub struct FarMirror;

impl EffectPlugin for FarMirror {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        Ok(RenderPlan::cpu_tiles(
            0,
            BorderMode::Clamp,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn source_regions(
        &self,
        ctx: &OperationContext,
        _params: &Params,
        region: &TileRegion,
    ) -> Result<Vec<SourceRect>, String> {
        let mx =
            i32::try_from(i64::from(ctx.doc_width) - i64::from(region.x) - i64::from(region.width))
                .map_err(|_| String::from("source x out of range"))?;
        let my = i32::try_from(
            i64::from(ctx.doc_height) - i64::from(region.y) - i64::from(region.height),
        )
        .map_err(|_| String::from("source y out of range"))?;
        Ok(vec![SourceRect::new(mx, my, region.width, region.height)])
    }

    fn render_tile(
        &self,
        ctx: &OperationContext,
        _params: &Params,
        _reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        for y in 0..dst.height() {
            let doc_y = src.origin_y() + y;
            let my = i32::try_from(i64::from(ctx.doc_height) - 1 - i64::from(doc_y))
                .map_err(|_| String::from("source y out of range"))?;
            for x in 0..dst.width() {
                let doc_x = src.origin_x() + x;
                let mx = i32::try_from(i64::from(ctx.doc_width) - 1 - i64::from(doc_x))
                    .map_err(|_| String::from("source x out of range"))?;
                let pixel = src
                    .source(mx, my)
                    .ok_or_else(|| format!("missing source pixel at ({mx}, {my})"))?;
                dst.set_rgba8(x, y, pixel);
            }
        }
        Ok(())
    }
}

export_effect!(FarMirror);

#[cfg(test)]
mod ui_file {
    use openpdnr_plugin_sdk::ui::UiBuilder;

    #[test]
    fn ui_json_is_the_builder_output() {
        let built = UiBuilder::new("far-mirror", false).build();
        assert_eq!(built, include_str!("../ui.json"));
    }
}
