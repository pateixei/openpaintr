//! Test guest for the sandbox: grow memory past the limit inside `render-tile`.
//! Built for `wasm32-wasip2` by the test helper; not part of the workspace.

wit_bindgen::generate!({ path: "../../../wit", world: "operation-plugin" });

use openpdnr::plugin::types::{BorderMode, PixelFormat};

struct Behavior;

impl Guest for Behavior {
    fn validate_params(
        _: OperationContext,
        params: Vec<ParamEntry>,
    ) -> Result<Vec<ParamEntry>, String> {
        Ok(params)
    }

    fn plan_render(_: OperationContext, _: Vec<ParamEntry>) -> Result<RenderPlan, String> {
        Ok(RenderPlan {
            halo: 0,
            border: BorderMode::Clamp,
            format: PixelFormat::Rgba8Unorm,
            passes: Vec::new(),
        })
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
        src: Vec<u8>,
        _: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, String> {
        let mut chunks: Vec<Vec<u8>> = Vec::new();
        loop {
            chunks.push(vec![1u8; 8 << 20]);
            std::hint::black_box(&chunks);
        }
    }
}

export!(Behavior);
