//! Test guest for the sandbox: read a file, which needs the filesystem interface.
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
        let _ = std::fs::read("probe.txt");
        Ok(src)
    }
}

export!(Behavior);
