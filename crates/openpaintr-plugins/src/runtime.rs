//! Sandboxed Wasmtime runtime, WIT bindings, deterministic WASI stubs, and
//! on-demand shared epoch ticker.

use std::{
    collections::HashMap,
    future::Future,
    io,
    pin::Pin,
    sync::{Arc, Condvar, Mutex, OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};

use openpaintr_core::CancelToken;
use wasmtime::{
    Config, Engine, ResourceLimiter, Store, UpdateDeadline,
    component::{Component, HasData, HasSelf, Linker, Resource, ResourceTable},
};
use wasmtime_wasi::{
    WasiCtx, WasiCtxView, WasiView,
    cli::{WasiCli, WasiCliView as _},
    p2::{
        DynPollable, Pollable,
        bindings::{self, clocks, sync::io as sync_io},
        subscribe,
    },
};

use crate::{
    check::REQUIRED_EXPORTS,
    imports::{ALLOWED_IMPORTS, component_imports},
    messages::{cancelled_error, compile_error, earlier_contract_error, import_error, run_error},
};

#[allow(clippy::too_many_arguments)]
mod bindings_wit {
    wasmtime::component::bindgen!({ path: "wit", world: "operation-plugin" });
}

use bindings_wit::OperationPlugin;
pub(crate) use bindings_wit::openpdnr::plugin::types as wit;

/// Period of the epoch ticker while at least one sandbox call is active.
pub const EPOCH_TICK_MS: u64 = 10;

/// Maximum Wasm linear memories allowed per store (total aggregate bytes are
/// still capped by [`RuntimeLimits::memory_bytes`]).
const MAX_MEMORIES: usize = 4;

/// Maximum tables allowed per store.
const MAX_TABLES: usize = 16;

/// Maximum aggregate table elements across all tables in a store.
const MAX_TABLE_ELEMENTS: usize = 16_384;

/// Maximum core module instances per component store.
const MAX_INSTANCES: usize = 16;

/// Maximum live host resources in a store's [`ResourceTable`].
const MAX_RESOURCES: usize = 1024;

/// The engine settings every component is compiled with (decision D9).
fn engine_config() -> Config {
    let mut config = Config::new();
    config.wasm_component_model(true);
    config.epoch_interruption(true);
    config.cranelift_nan_canonicalization(true);
    config.wasm_relaxed_simd(false);
    config.wasm_multi_memory(false);
    config.wasm_memory64(false);
    config.wasm_component_model_memory64(false);
    config.wasm_custom_page_sizes(false);
    config
}

struct TickerState {
    active: usize,
    parked: bool,
}

struct CompileSlot {
    result: OnceLock<Result<Component, LoadFailure>>,
    // `true` means that the one compiler thread for this slot has been claimed.
    started: Mutex<bool>,
    ready: Condvar,
}

impl CompileSlot {
    fn new() -> Self {
        Self {
            result: OnceLock::new(),
            started: Mutex::new(false),
            ready: Condvar::new(),
        }
    }
}

/// Process-wide Wasmtime engine, hardened linker, compilation cache, and
/// on-demand epoch ticker. The ticker thread stays parked while no sandbox call
/// is in flight, avoiding background wakeups when the editor is idle.
struct SharedRuntime {
    engine: Engine,
    linker: Linker<State>,
    ticker: Arc<(Mutex<TickerState>, Condvar)>,
    compile_cache: Mutex<HashMap<Vec<u8>, Arc<CompileSlot>>>,
    #[cfg(test)]
    compile_calls: Arc<Mutex<HashMap<Vec<u8>, usize>>>,
    #[cfg(test)]
    compile_delays: Arc<Mutex<HashMap<Vec<u8>, Duration>>>,
}

static SHARED: OnceLock<Result<SharedRuntime, String>> = OnceLock::new();

fn shared_runtime() -> Result<&'static SharedRuntime, String> {
    SHARED
        .get_or_init(|| {
            let engine = Engine::new(&engine_config()).map_err(|err| err.to_string())?;
            let mut linker = Linker::new(&engine);
            add_sandbox_wasi(&mut linker).map_err(|err| err.to_string())?;

            let ticker = Arc::new((
                Mutex::new(TickerState {
                    active: 0,
                    parked: false,
                }),
                Condvar::new(),
            ));
            let thread_ticker = Arc::clone(&ticker);
            let thread_engine = engine.clone();
            thread::Builder::new()
                .name("plugin-epoch".into())
                .spawn(move || {
                    let (lock, condvar) = &*thread_ticker;
                    loop {
                        let mut state = lock.lock().unwrap_or_else(|poison| poison.into_inner());
                        while state.active == 0 {
                            state.parked = true;
                            state = condvar
                                .wait(state)
                                .unwrap_or_else(|poison| poison.into_inner());
                            state.parked = false;
                        }
                        drop(state);
                        thread::sleep(Duration::from_millis(EPOCH_TICK_MS));
                        let state = lock.lock().unwrap_or_else(|poison| poison.into_inner());
                        if state.active > 0 {
                            thread_engine.increment_epoch();
                        }
                    }
                })
                .map_err(|err| err.to_string())?;

            Ok(SharedRuntime {
                engine,
                linker,
                ticker,
                compile_cache: Mutex::new(HashMap::new()),
                #[cfg(test)]
                compile_calls: Arc::new(Mutex::new(HashMap::new())),
                #[cfg(test)]
                compile_delays: Arc::new(Mutex::new(HashMap::new())),
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// RAII guard keeping the shared epoch ticker awake for the duration of one
/// Wasm call or instantiation.
pub(crate) struct CallGuard {
    ticker: Arc<(Mutex<TickerState>, Condvar)>,
}

impl CallGuard {
    fn enter(shared: &SharedRuntime) -> Self {
        let (lock, condvar) = &*shared.ticker;
        let mut state = lock.lock().unwrap_or_else(|poison| poison.into_inner());
        state.active += 1;
        if state.parked {
            condvar.notify_one();
        }
        drop(state);
        Self {
            ticker: Arc::clone(&shared.ticker),
        }
    }
}

impl Drop for CallGuard {
    fn drop(&mut self) {
        let (lock, _) = &*self.ticker;
        let mut state = lock.lock().unwrap_or_else(|poison| poison.into_inner());
        state.active = state.active.saturating_sub(1);
    }
}

/// Links only the minimal WASI 0.2 interfaces permitted by [`ALLOWED_IMPORTS`],
/// using deterministic zero clocks and non-blocking poll stubs so a guest can
/// neither read host wall time nor sleep past [`RuntimeLimits::time`] /
/// [`CancelToken`].
fn add_sandbox_wasi(linker: &mut Linker<State>) -> wasmtime::Result<()> {
    struct HasIo;
    impl HasData for HasIo {
        type Data<'a> = &'a mut ResourceTable;
    }

    // Minimal empty CLI environment and null stdio streams (no fs, net, or rng).
    bindings::cli::exit::add_to_linker::<State, WasiCli>(linker, State::cli)?;
    bindings::cli::environment::add_to_linker::<State, WasiCli>(linker, State::cli)?;
    bindings::cli::stdin::add_to_linker::<State, WasiCli>(linker, State::cli)?;
    bindings::cli::stdout::add_to_linker::<State, WasiCli>(linker, State::cli)?;
    bindings::cli::stderr::add_to_linker::<State, WasiCli>(linker, State::cli)?;
    bindings::cli::terminal_input::add_to_linker::<State, WasiCli>(linker, State::cli)?;
    bindings::cli::terminal_output::add_to_linker::<State, WasiCli>(linker, State::cli)?;
    bindings::cli::terminal_stdin::add_to_linker::<State, WasiCli>(linker, State::cli)?;
    bindings::cli::terminal_stdout::add_to_linker::<State, WasiCli>(linker, State::cli)?;
    bindings::cli::terminal_stderr::add_to_linker::<State, WasiCli>(linker, State::cli)?;

    // Error and null stream interfaces.
    sync_io::error::add_to_linker::<State, HasIo>(linker, |state| &mut state.table)?;
    sync_io::streams::add_to_linker::<State, HasIo>(linker, |state| &mut state.table)?;

    // Deterministic non-blocking clocks and poll stubs.
    clocks::wall_clock::add_to_linker::<State, HasSelf<State>>(linker, |state| state)?;
    clocks::monotonic_clock::add_to_linker::<State, HasSelf<State>>(linker, |state| state)?;
    sync_io::poll::add_to_linker::<State, HasSelf<State>>(linker, |state| state)?;
    Ok(())
}

/// What a component declares, found without running it (`plugin check`).
pub(crate) struct Inspection {
    pub imports: Vec<String>,
    pub exports: Vec<String>,
}

/// Compiles `wasm` and lists its imports and exports. Nothing is run.
pub(crate) fn inspect(wasm: &[u8]) -> Result<Inspection, String> {
    let shared = shared_runtime()?;
    let component = compile_component_cached(
        shared,
        wasm.to_vec(),
        RuntimeLimits::DEFAULT.compile_timeout,
    )
    .map_err(|failure| match failure {
        LoadFailure::Compile(message) => message,
        LoadFailure::Import(import) => import,
        LoadFailure::EarlierContract => "earlier contract".to_owned(),
    })?;
    let imports = component_imports(&shared.engine, &component);
    let exports = component
        .component_type()
        .exports(&shared.engine)
        .map(|(name, _)| name.to_owned())
        .collect();
    Ok(Inspection { imports, exports })
}

/// Limits of one call, as decision D9 of the plugin engine plan names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeLimits {
    /// Longest a single call may run.
    pub time: Duration,
    /// Aggregate linear memory one instance may grow to.
    pub memory_bytes: usize,
    /// Longest one exact Wasm module may spend compiling.
    pub compile_timeout: Duration,
}

impl RuntimeLimits {
    pub const DEFAULT: Self = Self {
        time: Duration::from_secs(30),
        memory_bytes: 256 * 1024 * 1024,
        compile_timeout: Duration::from_secs(30),
    };
}

/// Why a call was stopped by the sandbox rather than by the guest itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Cancelled,
    TimeLimit,
}

/// Aggregate memory, table, and instance limiter for one component [`Store`].
///
/// Accounting is conservatively monotonic (no rollback in `*_grow_failed`),
/// because Wasmtime's [`ResourceLimiter`] contract allows `*_grow_failed` to be
/// invoked without a preceding `*_growing` call (for instance on size overflow).
struct SandboxLimits {
    max_memory_bytes: usize,
    allocated_memory_bytes: usize,
    allocated_table_elements: usize,
}

impl SandboxLimits {
    fn new(max_memory_bytes: usize) -> Self {
        Self {
            max_memory_bytes,
            allocated_memory_bytes: 0,
            allocated_table_elements: 0,
        }
    }
}

impl ResourceLimiter for SandboxLimits {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > self.max_memory_bytes || maximum.is_some_and(|max| desired > max) {
            return Ok(false);
        }
        let delta = desired.saturating_sub(current);
        let Some(next) = self.allocated_memory_bytes.checked_add(delta) else {
            return Ok(false);
        };
        if next > self.max_memory_bytes {
            return Ok(false);
        }
        self.allocated_memory_bytes = next;
        Ok(true)
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > MAX_TABLE_ELEMENTS || maximum.is_some_and(|max| desired > max) {
            return Ok(false);
        }
        let delta = desired.saturating_sub(current);
        let Some(next) = self.allocated_table_elements.checked_add(delta) else {
            return Ok(false);
        };
        if next > MAX_TABLE_ELEMENTS {
            return Ok(false);
        }
        self.allocated_table_elements = next;
        Ok(true)
    }

    fn instances(&self) -> usize {
        MAX_INSTANCES
    }

    fn tables(&self) -> usize {
        MAX_TABLES
    }

    fn memories(&self) -> usize {
        MAX_MEMORIES
    }
}

/// Pollable backed by an immediately-ready future; never sleeps or blocks.
struct ReadyPollable;

impl Pollable for ReadyPollable {
    fn ready<'life0, 'async_trait>(
        &'life0 mut self,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(std::future::ready(()))
    }
}

/// Per-instance store data: an empty WASI context, bounded resource limits, and
/// the state of the call in progress.
pub(crate) struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: SandboxLimits,
    cancel: Option<CancelToken>,
    started: Instant,
    time_limit: Duration,
    pub(crate) stop: Option<Stop>,
}

impl State {
    fn check_stop(&mut self) -> wasmtime::Result<()> {
        if self.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
            self.stop = Some(Stop::Cancelled);
            return Err(wasmtime::Error::msg("plugin call cancelled"));
        }
        if self.started.elapsed() >= self.time_limit {
            self.stop = Some(Stop::TimeLimit);
            return Err(wasmtime::Error::msg("plugin call exceeded its time limit"));
        }
        Ok(())
    }

    fn push_ready_pollable(&mut self) -> wasmtime::Result<Resource<DynPollable>> {
        self.check_stop()?;
        let ready = self.table.push(ReadyPollable)?;
        let rep = ready.rep();
        match subscribe(&mut self.table, ready) {
            Ok(pollable) => Ok(pollable),
            Err(err) => {
                let _ = self.table.delete(Resource::<ReadyPollable>::new_own(rep));
                Err(err)
            }
        }
    }
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl clocks::wall_clock::Host for State {
    fn now(&mut self) -> wasmtime::Result<clocks::wall_clock::Datetime> {
        self.check_stop()?;
        Ok(clocks::wall_clock::Datetime {
            seconds: 0,
            nanoseconds: 0,
        })
    }

    fn resolution(&mut self) -> wasmtime::Result<clocks::wall_clock::Datetime> {
        Ok(clocks::wall_clock::Datetime {
            seconds: 0,
            nanoseconds: 1,
        })
    }
}

impl clocks::monotonic_clock::Host for State {
    fn now(&mut self) -> wasmtime::Result<clocks::monotonic_clock::Instant> {
        self.check_stop()?;
        Ok(0)
    }

    fn resolution(&mut self) -> wasmtime::Result<clocks::monotonic_clock::Duration> {
        Ok(1)
    }

    fn subscribe_instant(
        &mut self,
        _when: clocks::monotonic_clock::Instant,
    ) -> wasmtime::Result<Resource<DynPollable>> {
        self.push_ready_pollable()
    }

    fn subscribe_duration(
        &mut self,
        _when: clocks::monotonic_clock::Duration,
    ) -> wasmtime::Result<Resource<DynPollable>> {
        self.push_ready_pollable()
    }
}

impl sync_io::poll::Host for State {
    fn poll(&mut self, list: Vec<Resource<DynPollable>>) -> wasmtime::Result<Vec<u32>> {
        self.check_stop()?;
        if list.is_empty() {
            return Err(wasmtime::Error::msg("empty poll list"));
        }
        if list.len() > MAX_RESOURCES {
            return Err(wasmtime::Error::msg("poll list exceeds resource limit"));
        }
        for pollable in &list {
            self.table.get(pollable)?;
        }
        Ok((0..list.len() as u32).collect())
    }
}

impl sync_io::poll::HostPollable for State {
    fn ready(&mut self, pollable: Resource<DynPollable>) -> wasmtime::Result<bool> {
        self.check_stop()?;
        self.table.get(&pollable)?;
        Ok(true)
    }

    fn block(&mut self, pollable: Resource<DynPollable>) -> wasmtime::Result<()> {
        self.check_stop()?;
        self.table.get(&pollable)?;
        Ok(())
    }

    fn drop(&mut self, pollable: Resource<DynPollable>) -> wasmtime::Result<()> {
        <ResourceTable as sync_io::poll::HostPollable>::drop(&mut self.table, pollable)
    }
}

pub(crate) struct Instance {
    pub store: Store<State>,
    pub plugin: OperationPlugin,
}

impl Instance {
    /// Starts a call: it stops when `cancel` is set or the time limit passes.
    pub fn begin_call(&mut self, cancel: CancelToken) -> CallGuard {
        let state = self.store.data_mut();
        state.cancel = Some(cancel);
        state.started = Instant::now();
        state.stop = None;
        self.store.set_epoch_deadline(1);
        CallGuard::enter(shared_runtime().expect("shared runtime initialized"))
    }

    /// Clears the finished call's cancellation token before returning the
    /// instance to the idle pool.
    pub fn clear_cancel(&mut self) {
        self.store.data_mut().cancel = None;
    }

    /// The reason the sandbox stopped the call, if it did.
    pub fn stop_reason(&self) -> Option<Stop> {
        self.store.data().stop
    }

    /// Aggregate linear memory bytes currently allocated by this instance.
    pub fn memory_bytes(&self) -> usize {
        self.store.data().limits.allocated_memory_bytes
    }

    /// Number of live host resources held by this instance.
    pub fn resource_count(&self) -> usize {
        self.store.data().table.len()
    }
}

/// A component failure kept as text, so that every caller gets its own error.
#[derive(Clone, Debug)]
enum LoadFailure {
    Compile(String),
    Import(String),
    EarlierContract,
}

/// Stores the first result for a compilation slot. A timeout wins the slot even
/// if its compiler thread finishes later, so a timed-out module is never retried.
fn cache_compile_result(
    slot: &CompileSlot,
    result: Result<Component, LoadFailure>,
) -> Result<Component, LoadFailure> {
    let state = slot
        .started
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let _ = slot.result.set(result);
    slot.ready.notify_all();
    drop(state);
    match slot.result.get() {
        Some(result) => result.clone(),
        None => Err(LoadFailure::Compile("compilation thread exited".into())),
    }
}

/// Waits for the compiler thread without holding the cache-map mutex. A waiter
/// can also publish a timeout, which prevents the compiler from being retried.
fn wait_for_compile(slot: &CompileSlot, timeout: Duration) -> Result<Component, LoadFailure> {
    let started = Instant::now();
    let mut state = slot
        .started
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    loop {
        if let Some(result) = slot.result.get() {
            return result.clone();
        }
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            drop(state);
            return cache_compile_result(
                slot,
                Err(LoadFailure::Compile("compilation timed out".into())),
            );
        }
        let remaining = timeout.saturating_sub(elapsed);
        let (next_state, wait) = slot
            .ready
            .wait_timeout(state, remaining)
            .unwrap_or_else(|poison| poison.into_inner());
        state = next_state;
        if wait.timed_out() {
            if let Some(result) = slot.result.get() {
                return result.clone();
            }
            drop(state);
            return cache_compile_result(
                slot,
                Err(LoadFailure::Compile("compilation timed out".into())),
            );
        }
    }
}

/// Compiles each exact byte sequence once in a dedicated thread. The cache map
/// is only locked to find or insert the slot, never while compilation runs.
fn compile_component_cached(
    shared: &SharedRuntime,
    wasm: Vec<u8>,
    timeout: Duration,
) -> Result<Component, LoadFailure> {
    let slot = {
        let mut cache = shared
            .compile_cache
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        Arc::clone(
            cache
                .entry(wasm.clone())
                .or_insert_with(|| Arc::new(CompileSlot::new())),
        )
    };
    if let Some(result) = slot.result.get() {
        return result.clone();
    }

    let is_compiler = {
        let mut started = slot
            .started
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(result) = slot.result.get() {
            return result.clone();
        }
        if *started {
            false
        } else {
            *started = true;
            true
        }
    };
    if !is_compiler {
        return wait_for_compile(&slot, timeout);
    }

    let (sender, receiver) = mpsc::channel();
    let engine = shared.engine.clone();
    #[cfg(test)]
    let compile_calls = Arc::clone(&shared.compile_calls);
    #[cfg(test)]
    let compile_delays = Arc::clone(&shared.compile_delays);
    let spawned = thread::Builder::new()
        .name("plugin-compile".into())
        .spawn(move || {
            #[cfg(test)]
            {
                {
                    let mut calls = compile_calls
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    *calls.entry(wasm.clone()).or_insert(0) += 1;
                }
                let delay = compile_delays
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .get(&wasm)
                    .copied();
                if let Some(delay) = delay {
                    thread::sleep(delay);
                }
            }
            let result =
                Component::new(&engine, &wasm).map_err(|err| LoadFailure::Compile(err.to_string()));
            let _ = sender.send(result);
        });
    if spawned.is_err() {
        return cache_compile_result(
            &slot,
            Err(LoadFailure::Compile("compilation thread exited".into())),
        );
    }

    match receiver.recv_timeout(timeout) {
        Ok(result) => cache_compile_result(&slot, result),
        Err(mpsc::RecvTimeoutError::Timeout) => cache_compile_result(
            &slot,
            Err(LoadFailure::Compile("compilation timed out".into())),
        ),
        Err(mpsc::RecvTimeoutError::Disconnected) => cache_compile_result(
            &slot,
            Err(LoadFailure::Compile("compilation thread exited".into())),
        ),
    }
}

pub(crate) struct PackageRuntime {
    id: String,
    shared: &'static SharedRuntime,
    wasm: Mutex<Option<Vec<u8>>>,
    limits: RuntimeLimits,
    component: OnceLock<Result<Component, LoadFailure>>,
}

impl PackageRuntime {
    /// Prepares access to the shared engine and linker. The component is
    /// compiled on first use, after which its raw bytes are released.
    pub fn new(package_id: &str, wasm_bytes: Vec<u8>, limits: RuntimeLimits) -> io::Result<Self> {
        let shared = shared_runtime().map_err(|err| run_error(package_id, err))?;
        Ok(Self {
            id: package_id.to_owned(),
            shared,
            wasm: Mutex::new(Some(wasm_bytes)),
            limits,
            component: OnceLock::new(),
        })
    }

    /// The compiled component, compiled and checked against import and export
    /// rules once on first use.
    fn component(&self, entry_id: &str) -> io::Result<&Component> {
        let loaded = self.component.get_or_init(|| {
            let wasm = self
                .wasm
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .take()
                .unwrap_or_default();
            let component =
                compile_component_cached(self.shared, wasm, self.limits.compile_timeout)?;
            for import in component_imports(&self.shared.engine, &component) {
                if !ALLOWED_IMPORTS.contains(&import.as_str()) {
                    return Err(LoadFailure::Import(import));
                }
            }
            let component_type = component.component_type();
            let exports: Vec<&str> = component_type
                .exports(&self.shared.engine)
                .map(|(name, _)| name)
                .collect();
            if REQUIRED_EXPORTS
                .iter()
                .any(|expected| !exports.contains(expected))
            {
                return Err(LoadFailure::EarlierContract);
            }
            Ok(component)
        });
        match loaded {
            Ok(component) => Ok(component),
            Err(LoadFailure::Compile(message)) => Err(compile_error(&self.id, message.clone())),
            Err(LoadFailure::Import(import)) => Err(import_error(entry_id, import.clone())),
            Err(LoadFailure::EarlierContract) => Err(earlier_contract_error(&self.id)),
        }
    }

    pub fn instantiate(&self, entry_id: &str, cancel: &CancelToken) -> io::Result<Instance> {
        cancel.check()?;
        let component = self.component(entry_id)?;
        let mut table = ResourceTable::new();
        table.set_max_capacity(MAX_RESOURCES);
        let state = State {
            wasi: WasiCtx::builder().build(),
            table,
            limits: SandboxLimits::new(self.limits.memory_bytes),
            cancel: Some(cancel.clone()),
            started: Instant::now(),
            time_limit: self.limits.time,
            stop: None,
        };
        let mut store = Store::new(&self.shared.engine, state);
        store.limiter(|state| &mut state.limits);
        // Every tick the callback decides: stop for cancellation or the time limit, or go on.
        store.epoch_deadline_callback(|mut context| {
            context.data_mut().check_stop()?;
            Ok(UpdateDeadline::Continue(1))
        });
        store.set_epoch_deadline(1);
        let _guard = CallGuard::enter(self.shared);
        let plugin = match OperationPlugin::instantiate(&mut store, component, &self.shared.linker)
        {
            Ok(plugin) => plugin,
            Err(err) => {
                return Err(match store.data().stop {
                    Some(Stop::Cancelled) => cancelled_error(entry_id),
                    Some(Stop::TimeLimit) => {
                        run_error(entry_id, "the call exceeded its time limit")
                    }
                    None => run_error(entry_id, err.to_string()),
                });
            }
        };
        Ok(Instance { store, plugin })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state(cancel: CancelToken, time_limit: Duration) -> State {
        let mut table = ResourceTable::new();
        table.set_max_capacity(MAX_RESOURCES);
        State {
            wasi: WasiCtx::builder().build(),
            table,
            limits: SandboxLimits::new(1024 * 1024),
            cancel: Some(cancel),
            started: Instant::now(),
            time_limit,
            stop: None,
        }
    }

    fn compile_call_count(shared: &SharedRuntime, wasm: &[u8]) -> usize {
        shared
            .compile_calls
            .lock()
            .unwrap()
            .get(wasm)
            .copied()
            .unwrap_or(0)
    }

    #[test]
    fn sandbox_limits_enforce_aggregate_memory_tables_and_resist_unpaired_fail() {
        let mut limits = SandboxLimits::new(128 * 1024);
        assert_eq!(limits.memories(), MAX_MEMORIES);
        assert_eq!(limits.tables(), MAX_TABLES);
        assert_eq!(limits.instances(), MAX_INSTANCES);

        // Memory 1 grows to 64 KiB, then memory 2 tries to grow to 128 KiB -> exceeds 128 KiB total.
        assert!(limits.memory_growing(0, 64 * 1024, None).unwrap());
        assert_eq!(limits.allocated_memory_bytes, 64 * 1024);
        assert!(!limits.memory_growing(0, 128 * 1024, None).unwrap());
        assert_eq!(limits.allocated_memory_bytes, 64 * 1024);

        // An unpaired `memory_grow_failed` must never subtract previously allocated bytes.
        limits
            .memory_grow_failed(wasmtime::Error::msg("overflow"))
            .unwrap();
        assert_eq!(limits.allocated_memory_bytes, 64 * 1024);
        assert!(limits.memory_growing(0, 64 * 1024, None).unwrap());
        assert_eq!(limits.allocated_memory_bytes, 128 * 1024);
        assert!(!limits.memory_growing(64 * 1024, 128 * 1024, None).unwrap());

        // Table growth is bounded by MAX_TABLE_ELEMENTS and unpaired `table_grow_failed`
        // cannot reset the counter to bypass the limit.
        assert!(limits.table_growing(0, MAX_TABLE_ELEMENTS, None).unwrap());
        limits
            .table_grow_failed(wasmtime::Error::msg("overflow"))
            .unwrap();
        assert_eq!(limits.allocated_table_elements, MAX_TABLE_ELEMENTS);
        assert!(!limits.table_growing(0, 1, None).unwrap());
    }

    #[test]
    fn clocks_and_poll_are_deterministic_nonblocking_and_bounded() {
        let cancel = CancelToken::new();
        let mut state = test_state(cancel.clone(), Duration::from_secs(30));

        assert_eq!(
            clocks::wall_clock::Host::now(&mut state).unwrap().seconds,
            0
        );
        assert_eq!(
            clocks::wall_clock::Host::now(&mut state)
                .unwrap()
                .nanoseconds,
            0
        );
        assert_eq!(clocks::monotonic_clock::Host::now(&mut state).unwrap(), 0);

        // Subscribing to u64::MAX duration and blocking must return immediately without sleeping.
        let started = Instant::now();
        let pollable =
            clocks::monotonic_clock::Host::subscribe_duration(&mut state, u64::MAX).unwrap();
        assert!(sync_io::poll::HostPollable::ready(&mut state, pollable).unwrap());
        let pollable =
            clocks::monotonic_clock::Host::subscribe_duration(&mut state, u64::MAX).unwrap();
        sync_io::poll::HostPollable::block(&mut state, pollable).unwrap();
        assert!(
            started.elapsed() < Duration::from_millis(100),
            "poll::block must not sleep on host thread"
        );

        // Empty poll list and oversized poll list both trap cleanly.
        assert!(sync_io::poll::Host::poll(&mut state, Vec::new()).is_err());
        let valid_handle =
            clocks::monotonic_clock::Host::subscribe_duration(&mut state, 1).unwrap();
        let huge: Vec<_> = (0..=MAX_RESOURCES)
            .map(|_| Resource::new_borrow(valid_handle.rep()))
            .collect();
        assert!(sync_io::poll::Host::poll(&mut state, huge).is_err());

        // Reaching MAX_RESOURCES - 1 and failing subscribe cleans up the orphan ReadyPollable.
        let mut almost_full = test_state(CancelToken::new(), Duration::from_secs(30));
        for _ in 0..(MAX_RESOURCES - 1) {
            almost_full.table.push(ReadyPollable).unwrap();
        }
        assert_eq!(almost_full.table.len(), MAX_RESOURCES - 1);
        assert!(clocks::monotonic_clock::Host::subscribe_duration(&mut almost_full, 1).is_err());
        assert_eq!(almost_full.table.len(), MAX_RESOURCES - 1);

        // Dropping pollables frees both child and parent resource table slots.
        let mut fresh = test_state(CancelToken::new(), Duration::from_secs(30));
        let handle = clocks::monotonic_clock::Host::subscribe_duration(&mut fresh, 1).unwrap();
        assert!(!fresh.table.is_empty());
        sync_io::poll::HostPollable::drop(&mut fresh, handle).unwrap();
        assert_eq!(fresh.table.len(), 0);

        // Cancelled token immediately stops clock/poll calls and records Stop::Cancelled.
        cancel.cancel();
        assert!(clocks::monotonic_clock::Host::now(&mut state).is_err());
        assert_eq!(state.stop, Some(Stop::Cancelled));

        // Leaking pollables without drop hits MAX_RESOURCES cap instead of 1,000,000.
        let mut leaky = test_state(CancelToken::new(), Duration::from_secs(30));
        let mut hit_limit = false;
        for _ in 0..=MAX_RESOURCES {
            if clocks::monotonic_clock::Host::subscribe_duration(&mut leaky, 1).is_err() {
                hit_limit = true;
                break;
            }
        }
        assert!(hit_limit, "ResourceTable must cap leaked handles");
    }

    #[test]
    fn multi_memory_core_module_is_rejected() {
        let shared = shared_runtime().expect("shared runtime");
        // Minimal Wasm core module declaring 2 linear memories (section 5, count 2: min 0, min 0).
        let multi_memory_wasm: &[u8] = &[
            0x00, 0x61, 0x73, 0x6d, // magic
            0x01, 0x00, 0x00, 0x00, // version 1
            0x05, 0x05, // memory section, 5 bytes
            0x02, // 2 memories
            0x00, 0x00, // memory 0: min 0
            0x00, 0x00, // memory 1: min 0
        ];
        assert!(
            wasmtime::Module::new(&shared.engine, multi_memory_wasm).is_err(),
            "wasm_multi_memory(false) must reject multi-memory modules"
        );
        // Minimal Wasm core module declaring a 64-bit linear memory (flags = 0x04, min = 0).
        let memory64_wasm: &[u8] = &[
            0x00, 0x61, 0x73, 0x6d, // magic
            0x01, 0x00, 0x00, 0x00, // version 1
            0x05, 0x03, // memory section, 3 bytes
            0x01, // 1 memory
            0x04, 0x00, // memory64 flag 0x04, min 0
        ];
        assert!(
            wasmtime::Module::new(&shared.engine, memory64_wasm).is_err(),
            "wasm_memory64(false) must reject memory64 modules"
        );
    }

    #[test]
    fn identical_wasm_compiles_only_once() {
        let shared = shared_runtime().expect("shared runtime");
        // A valid empty component with a custom section makes this byte sequence
        // distinct from other tests while still compiling successfully.
        let wasm = b"\0asm\x0d\x00\x01\x00\x00\x02\x01x".to_vec();
        let before = compile_call_count(shared, &wasm);
        let first = compile_component_cached(shared, wasm.clone(), Duration::from_secs(30));
        let second = compile_component_cached(shared, wasm.clone(), Duration::from_secs(30));
        assert!(first.is_ok());
        assert!(second.is_ok());
        assert_eq!(compile_call_count(shared, &wasm), before + 1);
    }

    #[test]
    fn failed_compilation_is_cached() {
        let shared = shared_runtime().expect("shared runtime");
        let wasm = b"invalid cached failure".to_vec();
        let before = compile_call_count(shared, &wasm);
        let first = compile_component_cached(shared, wasm.clone(), Duration::from_secs(30));
        let second = compile_component_cached(shared, wasm.clone(), Duration::from_secs(30));
        assert!(matches!(first, Err(LoadFailure::Compile(_))));
        assert!(matches!(second, Err(LoadFailure::Compile(_))));
        assert_eq!(compile_call_count(shared, &wasm), before + 1);
    }

    #[test]
    fn compilation_timeout_is_cached() {
        let shared = shared_runtime().expect("shared runtime");
        let wasm = b"invalid cached timeout".to_vec();
        shared
            .compile_delays
            .lock()
            .unwrap()
            .insert(wasm.clone(), Duration::from_millis(200));
        let before = compile_call_count(shared, &wasm);
        let first = compile_component_cached(shared, wasm.clone(), Duration::from_millis(1));
        let second = compile_component_cached(shared, wasm.clone(), Duration::from_secs(30));
        assert!(matches!(
            first,
            Err(LoadFailure::Compile(message)) if message == "compilation timed out"
        ));
        assert!(matches!(
            second,
            Err(LoadFailure::Compile(message)) if message == "compilation timed out"
        ));
        assert_eq!(compile_call_count(shared, &wasm), before + 1);
    }

    #[test]
    fn concurrent_identical_wasm_compiles_only_once() {
        let shared = shared_runtime().expect("shared runtime");
        let wasm = b"\0asm\x0d\x00\x01\x00\x00\x02\x01y".to_vec();
        shared
            .compile_delays
            .lock()
            .unwrap()
            .insert(wasm.clone(), Duration::from_millis(20));
        let before = compile_call_count(shared, &wasm);
        let (first, second) = thread::scope(|scope| {
            let first = scope
                .spawn(|| compile_component_cached(shared, wasm.clone(), Duration::from_secs(30)));
            let second = scope
                .spawn(|| compile_component_cached(shared, wasm.clone(), Duration::from_secs(30)));
            (first.join(), second.join())
        });
        assert!(first.unwrap().is_ok());
        assert!(second.unwrap().is_ok());
        assert_eq!(compile_call_count(shared, &wasm), before + 1);
    }

    #[test]
    fn raw_wasm_bytes_are_released_after_compilation_attempt() {
        let runtime = PackageRuntime::new(
            "org.example.release",
            b"not wasm".to_vec(),
            RuntimeLimits::DEFAULT,
        )
        .expect("runtime");
        assert!(
            runtime.wasm.lock().unwrap().is_some(),
            "raw bytes stay lazy until first compile"
        );
        assert!(runtime.component("org.example.release/op").is_err());
        assert!(
            runtime.wasm.lock().unwrap().is_none(),
            "raw bytes must be released once compilation runs"
        );
    }
}
