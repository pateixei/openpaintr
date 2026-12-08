//! Sandboxed Wasmtime runtime, WIT bindings, and epoch ticker.

use std::{
    io,
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::Duration,
};

use wasmtime::{
    Config, Engine, Store, StoreLimits, StoreLimitsBuilder,
    component::{Component, Linker, ResourceTable},
};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::messages::run_error;

wasmtime::component::bindgen!({ path: "wit", world: "operation-plugin" });

pub(crate) use openpdnr::plugin::types as wit;

pub const MAX_LINEAR_MEMORY_BYTES: usize = 256 * 1024 * 1024;
pub const EPOCH_TICK_MS: u64 = 10;
pub const EPOCH_DEADLINE_TICKS: u64 = 3000;

/// Per-instance store data: an empty WASI context and a 256 MiB memory limiter.
pub(crate) struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: StoreLimits,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

pub(crate) struct Instance {
    pub store: Store<State>,
    pub plugin: OperationPlugin,
}

impl Instance {
    pub fn reset_deadline(&mut self) {
        self.store.set_epoch_deadline(EPOCH_DEADLINE_TICKS);
    }
}

pub(crate) struct PackageRuntime {
    engine: Engine,
    component: Component,
    linker: Linker<State>,
    ticker_stop: Arc<(Mutex<bool>, Condvar)>,
    ticker_thread: Option<JoinHandle<()>>,
}

impl PackageRuntime {
    pub fn compile(package_id: &str, wasm_bytes: &[u8]) -> io::Result<Self> {
        let mut config = Config::new();
        config.wasm_component_model(true);
        config.epoch_interruption(true);
        config.cranelift_nan_canonicalization(true);
        config.wasm_relaxed_simd(false);

        let engine = Engine::new(&config).map_err(|err| run_error(package_id, err.to_string()))?;
        let component = Component::new(&engine, wasm_bytes)
            .map_err(|err| run_error(package_id, err.to_string()))?;
        let mut linker = Linker::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker)
            .map_err(|err| run_error(package_id, err.to_string()))?;

        let ticker_stop = Arc::new((Mutex::new(false), Condvar::new()));
        let thread_stop = ticker_stop.clone();
        let thread_engine = engine.clone();
        let ticker_thread = thread::Builder::new()
            .name(format!("plugin-epoch-{package_id}"))
            .spawn(move || {
                let (lock, condvar) = &*thread_stop;
                let mut stopped = lock.lock().unwrap_or_else(|poison| poison.into_inner());
                while !*stopped {
                    let (guard, _) = condvar
                        .wait_timeout(stopped, Duration::from_millis(EPOCH_TICK_MS))
                        .unwrap_or_else(|poison| poison.into_inner());
                    stopped = guard;
                    if !*stopped {
                        thread_engine.increment_epoch();
                    }
                }
            })
            .map_err(|err| run_error(package_id, err.to_string()))?;

        Ok(Self {
            engine,
            component,
            linker,
            ticker_stop,
            ticker_thread: Some(ticker_thread),
        })
    }

    pub fn instantiate(&self, entry_id: &str) -> io::Result<Instance> {
        let state = State {
            wasi: WasiCtx::builder().build(),
            table: ResourceTable::new(),
            limits: StoreLimitsBuilder::new()
                .memory_size(MAX_LINEAR_MEMORY_BYTES)
                .build(),
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|state| &mut state.limits);
        store.set_epoch_deadline(EPOCH_DEADLINE_TICKS);
        let plugin = OperationPlugin::instantiate(&mut store, &self.component, &self.linker)
            .map_err(|err| run_error(entry_id, err.to_string()))?;
        Ok(Instance { store, plugin })
    }
}

impl Drop for PackageRuntime {
    fn drop(&mut self) {
        let (lock, condvar) = &*self.ticker_stop;
        *lock.lock().unwrap_or_else(|poison| poison.into_inner()) = true;
        condvar.notify_all();
        if let Some(handle) = self.ticker_thread.take() {
            let _ = handle.join();
        }
    }
}
