//! Invert Colors written against the openpdnr:plugin@1.0.0 contract. Built for
//! `wasm32-wasip2`, which produces a component.

wit_bindgen::generate!({ path: "../wit", world: "operation-plugin" });

use openpdnr::plugin::types::{BorderMode, PixelFormat, Schedule};

struct InvertColors;

impl Guest for InvertColors {
    fn validate_params(
        _: OperationContext,
        params: Vec<ParamEntry>,
    ) -> Result<Vec<ParamEntry>, String> {
        if params.is_empty() {
            Ok(params)
        } else {
            Err("Invert Colors has no parameters".into())
        }
    }

    fn plan_render(_: OperationContext, _: Vec<ParamEntry>) -> Result<RenderPlan, String> {
        Ok(RenderPlan {
            halo: 0,
            border: BorderMode::Clamp,
            format: PixelFormat::Rgba8Unorm,
            schedule: Schedule::ParallelTiles,
            // Invert Colors is a per-pixel map: it has no GPU passes.
            passes: Vec::new(),
        })
    }

    fn source_regions(
        _: OperationContext,
        _: Vec<ParamEntry>,
        _: TileRegion,
    ) -> Result<Vec<SourceRect>, String> {
        Ok(Vec::new())
    }

    fn reduce_tile(
        _: OperationContext,
        _: Vec<ParamEntry>,
        _: TileRegion,
        _: Vec<u8>,
        _: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, String> {
        Err("no reduction".into())
    }

    fn finish_reduction(
        _: OperationContext,
        _: Vec<ParamEntry>,
        _: Vec<Vec<u8>>,
    ) -> Result<Vec<u8>, String> {
        Err("no reduction".into())
    }

    fn render_tile(
        _: OperationContext,
        _: Vec<ParamEntry>,
        _: TileRegion,
        mut src: Vec<u8>,
        _: Vec<SourceBlock>,
        _: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, String> {
        for pixel in src.chunks_exact_mut(4) {
            pixel[0] = 255 - pixel[0];
            pixel[1] = 255 - pixel[1];
            pixel[2] = 255 - pixel[2];
        }
        Ok(src)
    }

    fn render_strip(
        _: OperationContext,
        _: Vec<ParamEntry>,
        _: TileRegion,
        _: Vec<u8>,
        _: Vec<SourceBlock>,
        _: Option<Vec<u8>>,
        _: Option<Vec<u8>>,
    ) -> Result<StripOutput, String> {
        Err("no ordered strips".into())
    }
}

export!(InvertColors);
