//! Minimal SDK for OpenPaintR plugins, contract `openpdnr:plugin@1.0.0`.
//!
//! A plugin implements [`EffectPlugin`] for a type with `Default`, and exports
//! it with [`export_effect!`]. The interface of each entry is written in
//! `ui.json`, which [`ui::UiBuilder`] produces. The SDK is `no_std` with
//! `alloc`, and it targets `wasm32-wasip2`.

#![no_std]

extern crate alloc;

pub mod effect;
pub mod math;
pub mod meta;
pub mod params;
pub mod plan;
pub mod simd;
pub mod tile;
pub mod ui;

#[doc(hidden)]
pub mod __bindings {
    wit_bindgen::generate!({
        path: "wit",
        world: "operation-plugin",
        pub_export_macro: true,
        export_macro_name: "__export_openpdnr_bindings",
    });
}

#[doc(hidden)]
pub use __bindings::openpdnr::plugin::types as wit;
#[doc(hidden)]
pub use alloc::{string::String, vec::Vec};

pub use effect::EffectPlugin;
pub use meta::OperationContext;
pub use params::{Params, Value};
pub use plan::{BorderMode, PixelFormat, RenderPlan};
pub use tile::{TileMut, TileView};

/// Exports `$plugin`, a type that implements [`EffectPlugin`] and `Default`, as
/// the component's operation. Call it once, at the top level of the crate.
#[macro_export]
macro_rules! export_effect {
    ($plugin:ty) => {
        #[doc(hidden)]
        struct __OpenPdnrEffect;

        impl $crate::__bindings::Guest for __OpenPdnrEffect {
            fn validate_params(
                ctx: $crate::wit::OperationContext,
                params: $crate::Vec<$crate::wit::ParamEntry>,
            ) -> Result<$crate::Vec<$crate::wit::ParamEntry>, $crate::String> {
                let plugin = <$plugin as ::core::default::Default>::default();
                let ctx = $crate::OperationContext::from_wit(ctx);
                let params = $crate::Params::from_wit(params);
                plugin
                    .validate_params(&ctx, params)
                    .map(|params| params.into_wit())
            }

            fn plan_render(
                ctx: $crate::wit::OperationContext,
                params: $crate::Vec<$crate::wit::ParamEntry>,
            ) -> Result<$crate::wit::RenderPlan, $crate::String> {
                let plugin = <$plugin as ::core::default::Default>::default();
                let ctx = $crate::OperationContext::from_wit(ctx);
                let params = $crate::Params::from_wit(params);
                plugin
                    .plan_render(&ctx, &params)
                    .map(|plan| plan.into_wit())
            }

            fn reduce_tile(
                ctx: $crate::wit::OperationContext,
                params: $crate::Vec<$crate::wit::ParamEntry>,
                region: $crate::wit::TileRegion,
                src_pixels: $crate::Vec<u8>,
                coverage: Option<$crate::Vec<u8>>,
            ) -> Result<$crate::Vec<u8>, $crate::String> {
                let plugin = <$plugin as ::core::default::Default>::default();
                let ctx = $crate::OperationContext::from_wit(ctx);
                let params = $crate::Params::from_wit(params);
                let src = $crate::TileView::from_wit(region, &src_pixels)?;
                plugin.reduce_tile(&ctx, &params, &src, coverage.as_deref())
            }

            fn finish_reduction(
                ctx: $crate::wit::OperationContext,
                params: $crate::Vec<$crate::wit::ParamEntry>,
                partials: $crate::Vec<$crate::Vec<u8>>,
            ) -> Result<$crate::Vec<u8>, $crate::String> {
                let plugin = <$plugin as ::core::default::Default>::default();
                let ctx = $crate::OperationContext::from_wit(ctx);
                let params = $crate::Params::from_wit(params);
                plugin.finish_reduction(&ctx, &params, partials)
            }

            fn render_tile(
                ctx: $crate::wit::OperationContext,
                params: $crate::Vec<$crate::wit::ParamEntry>,
                region: $crate::wit::TileRegion,
                src_pixels: $crate::Vec<u8>,
                reduction: Option<$crate::Vec<u8>>,
            ) -> Result<$crate::Vec<u8>, $crate::String> {
                let plugin = <$plugin as ::core::default::Default>::default();
                let ctx = $crate::OperationContext::from_wit(ctx);
                let params = $crate::Params::from_wit(params);
                let src = $crate::TileView::from_wit(region, &src_pixels)?;
                // The output buffer is created here, so its size always matches the tile.
                let mut dst = $crate::TileMut::new(
                    src.origin_x(),
                    src.origin_y(),
                    src.width(),
                    src.height(),
                );
                plugin.render_tile(&ctx, &params, reduction.as_deref(), &src, &mut dst)?;
                Ok(dst.into_bytes())
            }
        }

        $crate::__bindings::__export_openpdnr_bindings!(__OpenPdnrEffect with_types_in $crate::__bindings);
    };
}
