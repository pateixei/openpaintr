//! A minimal Wasm provider: it loads one component built against the draft
//! contract and registers it as an ordinary entry of the operation registry.

use std::{
    io,
    path::Path,
    sync::{Arc, Mutex},
};

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::operations::{
    self as ops, DefaultShortcuts, DialogKind, Operation, OperationDescriptor, OperationId,
    OperationKind, OperationProvider, ParamBag, TileView, UiSchema,
};
use wasmtime::{
    Config, Engine, Store,
    component::{Component, Linker, ResourceTable},
};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

wasmtime::component::bindgen!({ path: "../wit", world: "operation-plugin" });

use openpdnr::plugin::types as wit;

/// What each instance owns: an empty WASI context, with no files, network,
/// environment, or clock beyond what WASI always offers.
struct State {
    wasi: WasiCtx,
    table: ResourceTable,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

struct Instance {
    store: Store<State>,
    plugin: OperationPlugin,
}

/// One registry entry backed by a component. Instances are pooled, one per
/// thread that renders at the same time.
pub struct WasmOperation {
    descriptor: OperationDescriptor,
    schema: UiSchema,
    engine: Engine,
    component: Component,
    linker: Linker<State>,
    pool: Mutex<Vec<Instance>>,
}

/// Guest and runtime errors arrive as untranslated text; the plugin engine
/// reports them as a `Diagnostic` with a key (finding 11).
fn error(message: impl ToString) -> io::Error {
    io::Error::other(message.to_string())
}

impl WasmOperation {
    pub fn load(path: &Path, id: &str) -> io::Result<Self> {
        let mut config = Config::new();
        config.wasm_component_model(true);
        let engine = Engine::new(&config).map_err(error)?;
        let component = Component::from_file(&engine, path).map_err(error)?;
        let mut linker = Linker::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(error)?;
        Ok(Self {
            descriptor: OperationDescriptor {
                id: OperationId::new(id.to_owned()),
                // A package's label comes from its own translations; history
                // labels are `&'static str` today (finding 6).
                label_key: "invert-colors".into(),
                kind: OperationKind::Adjustment,
                category_key: None,
                shortcut_action: None,
                shortcuts: DefaultShortcuts::default(),
                dialog: DialogKind::None,
                supports_repeat: true,
                // Entries sort by `order`; the prototype lists its package after the
                // native adjustments, which use smaller values.
                order: 1000,
            },
            schema: UiSchema::default(),
            engine,
            component,
            linker,
            pool: Mutex::new(Vec::new()),
        })
    }

    fn instantiate(&self) -> io::Result<Instance> {
        let state = State {
            wasi: WasiCtx::builder().build(),
            table: ResourceTable::new(),
        };
        let mut store = Store::new(&self.engine, state);
        let plugin = OperationPlugin::instantiate(&mut store, &self.component, &self.linker)
            .map_err(error)?;
        Ok(Instance { store, plugin })
    }

    fn with_instance<T>(&self, run: impl FnOnce(&mut Instance) -> io::Result<T>) -> io::Result<T> {
        let pooled = self.pool.lock().map_err(error)?.pop();
        let mut instance = match pooled {
            Some(instance) => instance,
            None => self.instantiate()?,
        };
        let result = run(&mut instance);
        // An instance that trapped cannot run again; one that failed is dropped
        // as well rather than told apart.
        if result.is_ok() {
            self.pool.lock().map_err(error)?.push(instance);
        }
        result
    }
}

fn context(ctx: &ops::OperationContext) -> wit::OperationContext {
    wit::OperationContext {
        doc_width: ctx.size.0,
        doc_height: ctx.size.1,
        primary_rgba: ctx.primary.0.to_vec(),
        secondary_rgba: ctx.secondary.0.to_vec(),
        sel_bounds: ctx
            .selection_bounds
            .map(|(min, max)| (min.0, min.1, max.0, max.1)),
        seed: ctx.seed,
        dpi_x: ctx.dpi_x,
        dpi_y: ctx.dpi_y,
    }
}

impl Operation for WasmOperation {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn render_tile(
        &self,
        ctx: &ops::OperationContext,
        _params: &ParamBag,
        reduction: Option<&[u8]>,
        src: &TileView<'_>,
        out: &mut [Pixel],
        _cancel: &CancelToken,
    ) -> io::Result<()> {
        let region = wit::TileRegion {
            out_x: src.origin.0,
            out_y: src.origin.1,
            out_w: src.size.0,
            out_h: src.size.1,
            halo: src.halo,
        };
        let bytes = Pixel::to_rgba_bytes(src.pixels)?;
        let result = self.with_instance(|instance| {
            instance
                .plugin
                .call_render_tile(
                    &mut instance.store,
                    &context(ctx),
                    &[],
                    region,
                    &bytes,
                    &[],
                    reduction,
                )
                .map_err(error)?
                .map_err(error)
        })?;
        if result.len() != out.len() * 4 {
            return Err(error("the tile returned has the wrong size"));
        }
        out.copy_from_slice(&Pixel::from_rgba_vec(result)?);
        Ok(())
    }
}

/// The provider of one loaded component.
pub struct WasmProvider(pub Arc<WasmOperation>);

impl OperationProvider for WasmProvider {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        vec![self.0.clone()]
    }
}
