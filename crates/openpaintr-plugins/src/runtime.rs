//! Sandboxed Wasmtime runtime, WIT bindings, and epoch ticker.

use std::{
    io,
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use wasmtime::{
    Config, Engine, Store, StoreLimits, StoreLimitsBuilder, UpdateDeadline,
    component::{Component, Linker, ResourceTable},
};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::imports::{ALLOWED_IMPORTS, component_imports};
use crate::messages::{compile_error, earlier_contract_error, import_error, run_error};

#[allow(clippy::too_many_arguments)]
mod bindings {
    wasmtime::component::bindgen!({ path: "wit", world: "operation-plugin" });
}

use bindings::OperationPlugin;
pub(crate) use bindings::openpdnr::plugin::types as wit;

/// The engine settings every component is compiled with (decision D9).
fn engine_config() -> Config {
    let mut config = Config::new();
    config.wasm_component_model(true);
    config.epoch_interruption(true);
    config.cranelift_nan_canonicalization(true);
    config.wasm_relaxed_simd(false);
    config
}

/// What a component declares, found without running it (`plugin check`).
pub(crate) struct Inspection {
    pub imports: Vec<String>,
    pub exports: Vec<String>,
}

/// Compiles `wasm` and lists its imports and exports. Nothing is run.
pub(crate) fn inspect(wasm: &[u8]) -> Result<Inspection, String> {
    let engine = Engine::new(&engine_config()).map_err(|err| err.to_string())?;
    let component = Component::new(&engine, wasm).map_err(|err| err.to_string())?;
    let imports = component_imports(&engine, &component);
    let exports = component
        .component_type()
        .exports(&engine)
        .map(|(name, _)| name.to_owned())
        .collect();
    Ok(Inspection { imports, exports })
}

/// Period of the epoch ticker; one tick is the cancellation latency.
pub const EPOCH_TICK_MS: u64 = 10;

/// Limits of one call, as decision D9 of the plugin engine plan names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeLimits {
    /// Longest a single call may run.
    pub time: Duration,
    /// Linear memory one instance may grow to.
    pub memory_bytes: usize,
}

impl RuntimeLimits {
    pub const DEFAULT: Self = Self {
        time: Duration::from_secs(30),
        memory_bytes: 256 * 1024 * 1024,
    };
}

/// Why a call was stopped by the sandbox rather than by the guest itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Cancelled,
    TimeLimit,
}

/// Per-instance store data: an empty WASI context, memory limits, and the
/// state of the call in progress.
pub(crate) struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: StoreLimits,
    cancelled: Arc<AtomicBool>,
    started: Instant,
    time_limit: Duration,
    pub(crate) stop: Option<Stop>,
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
    /// Starts a call: it stops when `cancelled` is set or the time limit passes.
    pub fn begin_call(&mut self, cancelled: Arc<AtomicBool>) {
        let state = self.store.data_mut();
        state.cancelled = cancelled;
        state.started = Instant::now();
        state.stop = None;
        self.store.set_epoch_deadline(1);
    }

    /// The reason the sandbox stopped the call, if it did.
    pub fn stop_reason(&self) -> Option<Stop> {
        self.store.data().stop
    }
}

/// A component failure kept as text, so that every caller gets its own error.
#[derive(Clone, Debug)]
enum LoadFailure {
    Compile(String),
    Import(String),
}

pub(crate) struct PackageRuntime {
    id: String,
    engine: Engine,
    wasm: Vec<u8>,
    linker: Linker<State>,
    limits: RuntimeLimits,
    component: OnceLock<Result<Component, LoadFailure>>,
    ticker_stop: Arc<(Mutex<bool>, Condvar)>,
    ticker_thread: Option<JoinHandle<()>>,
}

impl PackageRuntime {
    /// Prepares the engine and linker. The component is compiled on first use.
    pub fn new(package_id: &str, wasm_bytes: Vec<u8>, limits: RuntimeLimits) -> io::Result<Self> {
        let engine =
            Engine::new(&engine_config()).map_err(|err| run_error(package_id, err.to_string()))?;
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
            id: package_id.to_owned(),
            engine,
            wasm: wasm_bytes,
            linker,
            limits,
            component: OnceLock::new(),
            ticker_stop,
            ticker_thread: Some(ticker_thread),
        })
    }

    /// The compiled component, compiled and checked against the import rule on first use.
    fn component(&self, entry_id: &str) -> io::Result<&Component> {
        let loaded = self.component.get_or_init(|| {
            let component = Component::new(&self.engine, &self.wasm)
                .map_err(|err| LoadFailure::Compile(err.to_string()))?;
            for import in component_imports(&self.engine, &component) {
                if !ALLOWED_IMPORTS.contains(&import.as_str()) {
                    return Err(LoadFailure::Import(import));
                }
            }
            Ok(component)
        });
        match loaded {
            Ok(component) => Ok(component),
            Err(LoadFailure::Compile(message)) => Err(compile_error(&self.id, message.clone())),
            Err(LoadFailure::Import(import)) => Err(import_error(entry_id, import.clone())),
        }
    }

    pub fn instantiate(&self, entry_id: &str) -> io::Result<Instance> {
        let component = self.component(entry_id)?;
        let has_export = |expected: &str| {
            component
                .component_type()
                .exports(&self.engine)
                .any(|(name, _)| name == expected)
        };
        if !has_export("render-strip") || !has_export("source-regions") {
            return Err(earlier_contract_error(&self.id));
        }
        let state = State {
            wasi: WasiCtx::builder().build(),
            table: ResourceTable::new(),
            limits: StoreLimitsBuilder::new()
                .memory_size(self.limits.memory_bytes)
                .build(),
            cancelled: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            time_limit: self.limits.time,
            stop: None,
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|state| &mut state.limits);
        // Every tick the callback decides: stop for cancellation or the time limit, or go on.
        store.epoch_deadline_callback(|mut context| {
            let state = context.data_mut();
            if state.cancelled.load(Ordering::Relaxed) {
                state.stop = Some(Stop::Cancelled);
                return Err(wasmtime::Error::msg("plugin call cancelled"));
            }
            if state.started.elapsed() >= state.time_limit {
                state.stop = Some(Stop::TimeLimit);
                return Err(wasmtime::Error::msg("plugin call exceeded its time limit"));
            }
            Ok(UpdateDeadline::Continue(1))
        });
        store.set_epoch_deadline(1);
        let plugin = OperationPlugin::instantiate(&mut store, component, &self.linker)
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
