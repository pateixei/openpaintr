# OpenPaintR Plugin Architecture (`.openpdnr-plugin`)

This document specifies the planned portable package format, hybrid execution model (**WebAssembly and WGSL shaders**), and declarative UI for OpenPaintR extensions.

> **Project rule** — Implement every effect in the **Effects** menu as a `.openpdnr-plugin`, using the public API and minimal `openpdnr-plugin-sdk` available to third-party developers.

Plugins reach the editor through the **operation registry** ([section 7](#7-operation-registry)), the same registry that holds the native adjustments. A plugin is one provider of registry entries among others: the menus, shortcuts, Repeat, previews, and history treat every entry alike.

## 1. Cross-platform goals and guarantees

- **One package.** The same `.openpdnr-plugin` file runs on **Windows, macOS, and Linux** (`x86_64` and `aarch64`) without recompilation or platform-specific `.dll`, `.so`, or `.dylib` files.
- **Hybrid CPU and GPU execution.**
  - **`plugin.wasm`** (`wasm32-unknown-unknown` with `simd128`) runs in a **`wasmtime`** sandbox. It defines parameters, validates options, plans passes, and processes tiles on the CPU.
  - Optional **`*.wgsl`** compute shaders are validated by **`naga`** and run through **`wgpu`** on Vulkan (Linux and Windows), DirectX 12 (Windows), or Metal (macOS).
  - **Parity and fallback.** Plugins with a GPU path can use it when available. The reference Wasm implementation supports systems without a compatible GPU, automated Linux and WSL tests, and deterministic inspection.
- **Host-rendered declarative UI.** The host creates controls directly in **`egui`** and provides the active light pastel or dark theme, asynchronous previews, and shortcuts. Plugins use the host UI and require no GUI libraries or native windows.
- **Security and stability.** Isolate linear memory per instance, deny arbitrary disk and network access, limit memory, and use cooperative epoch or fuel interruption to cancel obsolete previews. Report plugin errors in the status bar or dialog while keeping the editor open.
- **Selection fidelity and antialiasing.** Plugins work on tiles copied from the active layer. The host commits the results using the selection's own `TMask` coverage, as rasterized under the antialiasing mode active when the selection was created.

## 2. Architecture flow

```mermaid
flowchart LR
    PKG[".openpdnr-plugin package (manifest.json + plugin.wasm + .wgsl)"] --> LOADER["PluginLoader (validation and cache)"]
    LOADER -->|"Wasm provider"| REG["OperationRegistry (engine)"]
    NATIVE["Native adjustments"] -->|"native provider"| REG
    REG -->|"menus, shortcuts, Repeat"| UIHOST["PluginUiHost (egui light or dark theme)"]
    UIHOST -->|"ParamBag"| SESSION["EffectSession (debounce and cancellation)"]
    SESSION -->|"plan_render"| PLAN{"Execution mode"}
    PLAN -->|"CpuTiles"| WASM["Wasmtime sandbox (SIMD128)"]
    PLAN -->|"GpuPasses"| WGPU["wgpu pipeline (WGSL via naga)"]
    WGPU -.->|"CPU fallback"| WASM
    WASM --> COMP["Host TMask compositor (selection coverage)"]
    WGPU --> COMP
    COMP -->|"One Edit::Raster entry"| HIST["History and Repeat Last Effect"]
```

## 3. Package layout

A `.openpdnr-plugin` is a standard **ZIP** archive with the following layout.

```text
my-effect.openpdnr-plugin
├── manifest.json          # Metadata, capabilities, and entry points
├── plugin.wasm            # Required WebAssembly module
├── shaders/               # Optional WGSL compute shaders
│   ├── pass_h.wgsl
│   └── pass_v.wgsl
└── assets/                # Optional SVG/JSON vector icon and translations
    └── icon.svg
```

### 3.1. Version 1 `manifest.json` schema

```json
{
  "schema_version": 1,
  "id": "org.openpaintr.effects.gaussian-blur",
  "name": "Gaussian Blur",
  "version": "1.0.0",
  "api_version": "1.0",
  "kind": "effect",
  "author": "OpenPaintR Team",
  "license": "MIT",
  "menu": {
    "category": "Blurs",
    "label": "Gaussian Blur...",
    "order": 30,
    "shortcut_action": "effects.gaussian_blur"
  },
  "capabilities": {
    "cpu_wasm": true,
    "gpu_wgsl": true,
    "pixel_format": "rgba32float",
    "max_halo_px": 256,
    "needs_seed": false,
    "supports_repeat": true
  },
  "entrypoints": {
    "wasm": "plugin.wasm",
    "shaders": [
      { "id": "blur_h", "path": "shaders/pass_h.wgsl", "entry": "cs_main" },
      { "id": "blur_v", "path": "shaders/pass_v.wgsl", "entry": "cs_main" }
    ]
  }
}
```

| Field | Type | Required | Description |
| --- | --- | :---: | --- |
| `schema_version` | `u32` | Yes | Manifest format version (`1`). |
| `id` | `string` | Yes | Unique reverse-domain identifier (`[a-z0-9._-]+`). |
| `name` / `version` | `string` | Yes | Catalog display name and plugin SemVer version. |
| `api_version` | `string` | Yes | Expected plugin ABI version (`"1.0"`). |
| `kind` | `string` | Yes | `"effect"` (listed under **Effects**) or `"adjustment"` (listed under **Adjustments**), both from phase 5. The value `"filetype"` is reserved for phase 5E. |
| `menu.category` | `string` | Effects only | For an effect, the submenu under **Effects**, such as `"Blurs"`, `"Artistic"`, or `"Noise"`. For an adjustment, an optional submenu under **Adjustments**; without one, the entry is listed after the native adjustments. |
| `menu.shortcut_action` | `string` | No | Stable identifier registered in `shortcuts.schema.json` when the effect has a default shortcut. |
| `capabilities.pixel_format` | `string` | Yes | `"rgba8unorm"` or `"rgba32float"`, with explicit premultiplied or straight linear alpha. |
| `capabilities.max_halo_px` | `u32` | Yes | Maximum neighborhood radius in pixels around each tile. |
| `entrypoints.wasm` | `string` | Yes | Relative path to the `.wasm` file inside the ZIP archive. |
| `entrypoints.shaders` | `array` | No | WGSL shaders with `id`, `path`, and an `entry` point name. |

### 3.2. Discovery and precedence

At startup and on reload, `PluginLoader` searches these locations in order.
1. **Built-in packages.** Official `.openpdnr-plugin` packages shipped with OpenPaintR make up the default **Effects** menu.
2. **System directory.** The shared application installation.
3. **User directory.**
   - **Linux** — `$XDG_DATA_HOME/openpaintr/plugins` (defaults to `~/.local/share/openpaintr/plugins`)
   - **Windows** — `%APPDATA%\OpenPaintR\plugins`
   - **macOS** — `~/Library/Application Support/OpenPaintR/plugins`

When IDs collide, a newer SemVer package in the user directory can override an older package only with explicit consent. Official built-in plugins retain integrity verification.

## 4. ABI and WIT contract (`openpdnr:plugin@1.0.0`)

> **Status** — Revised from the [Invert Colors prototype](#75-invert-colors-prototype) and signed off by the project owner on November 30, 2026. The plugin engine item adds the GPU passes of [section 5.2](#52-gpu-pipeline-with-wgsl-shaders-gpupasses) to `render-plan` as a list that is empty for CPU-only entries, and freezes `openpdnr:plugin@1.0.0` when it ships. With Auto-Level, the owner approved on December 1, 2026 passing the selection coverage to `reduce-tile`.

The boundary between the host and `plugin.wasm` uses value types and linear buffers for WIT and Component Model compatibility and a stable binary representation. The same contract is in [`prototypes/operation-registry/wit/operation.wit`](../prototypes/operation-registry/wit/operation.wit).

```wit
package openpdnr:plugin@1.0.0;

interface types {
    enum pixel-format {
        rgba8-unorm,
        rgba32-float,
    }

    enum border-mode {
        clamp,
        mirror,
        wrap,
        transparent,
    }

    record operation-context {
        doc-width: u32,
        doc-height: u32,
        primary-rgba: list<u8>,
        secondary-rgba: list<u8>,
        sel-bounds: option<tuple<u32, u32, u32, u32>>,
        seed: u64,
    }

    record tile-region {
        out-x: u32,
        out-y: u32,
        out-w: u32,
        out-h: u32,
        halo: u32,
    }

    variant param-value {
        float32(f32),
        int32(s32),
        boolean(bool),
        rgba8(list<u8>),
        choice(u32),
        seed(u64),
    }

    record param-entry {
        key: string,
        val: param-value,
    }

    record render-plan {
        halo: u32,
        border: border-mode,
        format: pixel-format,
    }
}

world operation-plugin {
    use types.{operation-context, param-entry, render-plan, tile-region};

    export describe-ui: func() -> list<u8>;
    export validate-params: func(ctx: operation-context, params: list<param-entry>) -> result<list<param-entry>, string>;
    export plan-render: func(ctx: operation-context, params: list<param-entry>) -> result<render-plan, string>;

    // Called only when the manifest declares `capabilities.needs_reduction`;
    // an entry without a reduction returns an error.
    export reduce-tile: func(
        ctx: operation-context,
        params: list<param-entry>,
        region: tile-region,
        src-pixels: list<u8>,
        coverage: option<list<u8>>,
    ) -> result<list<u8>, string>;
    export finish-reduction: func(
        ctx: operation-context,
        params: list<param-entry>,
        partials: list<list<u8>>,
    ) -> result<list<u8>, string>;

    export render-tile: func(
        ctx: operation-context,
        params: list<param-entry>,
        region: tile-region,
        src-pixels: list<u8>,
        reduction: option<list<u8>>,
    ) -> result<list<u8>, string>;
}
```

## 5. Hybrid execution model (CPU Wasm and GPU WGSL)

### 5.1. CPU tile pipeline (`CpuTiles`)

1. Before processing, the host calls `plan_render(ctx, params)`, which returns `(halo_px, border_mode, pixel_format)`.
2. The host divides the active selection's bounding box, or the whole document when there is no selection, into **`256 × 256 px` tiles**.
3. During an interactive preview, visible tiles receive top priority. When a slider moves, the cancellation token signals the `wasmtime` epoch to interrupt the previous batch.
4. For each tile, the host fills an expanded `(256 + 2 * halo_px) × (256 + 2 * halo_px)` buffer using the selected `border_mode` at document edges. It then calls `render_tile` in a host thread pool, with one Wasm instance and `Store` per worker.

### 5.2. GPU pipeline with WGSL shaders (`GpuPasses`)

Use this pipeline for costly parallel effects such as large-radius blurs, distortions, fractals, and glow.
1. `plan_render` returns `RenderPlan::GpuPasses(halo_px, border_mode, pixel_format, passes)`.
2. Each pass declares the following fields.
   - `shader_id` identifies the shader listed in `manifest.json`.
   - `uniform_bytes` contains a 16-byte-aligned `#[repr(C)]` struct (`std140` / `bytemuck::Pod`).
   - `reads_previous_pass` chains ping-pong passes, such as horizontal and vertical blur.
3. OpenPaintR reserves the following WGSL bindings in group 0.

| Binding | WGSL type | Purpose |
| --- | --- | --- |
| `@group(0) @binding(0)` | `texture_2d<f32>` | Input texture from the layer or previous pass. |
| `@group(0) @binding(1)` | `texture_storage_2d<rgba32float, write>` | Output texture for the current pass. |
| `@group(0) @binding(2)` | `sampler` | Host-managed linear/clamp sampler that follows `border_mode`. |
| `@group(0) @binding(3)` | `var<uniform> host: HostUniforms` | Dimensions (`width`, `height`), `seed`, primary and secondary colors, and DPI. |
| `@group(0) @binding(4)` | `var<uniform> params: PluginUniforms` | `uniform_bytes` supplied by the plugin's Wasm module. |

4. If no supported `wgpu` device is available, such as in a headless session or on incompatible hardware, the host falls back to the Wasm module's `render_tile`.

### 5.3. Final compositing and `TMask` selection coverage

The host owns writes to `Document`. When it receives a processed tile, it applies these rules.
- With no active selection, write the tile to the temporary preview or commit layer.
- With an active selection, interpolate each pixel `(x, y)` between its original and effect values using the selection's `TMask` coverage `cov = selection.coverage_u8((x, y))`. Colors are weighted by their alpha, and the result is truncated, as Paint.NET 5.2 does; full coverage writes the effect's pixel exactly.
- On **OK**, save the consolidated changes as a single `Edit::Raster` entry in the document history.

## 6. Declarative UI (`UiSchema`) and host rendering

### 6.1. Declarative data model (`UiSchema`)

The plugin describes its UI using declarative data structures without callbacks or window types. The engine's implementation is `openpaintr_engine::operations::schema`, which keeps translation keys rather than text and is a subset of the model below; the plugin engine item brings the two together.

```rust
pub struct UiSchema {
    pub title: String,
    pub width_hint: Option<f32>,
    pub live_preview_default: bool,
    pub nodes: Vec<UiNode>,
}

pub enum UiNode {
    Section {
        title: String,
        collapsible: bool,
        default_open: bool,
        children: Vec<UiNode>,
    },
    Row(Vec<UiNode>),
    Separator,
    InfoText {
        text: String,
        muted: bool,
    },
    Control(ControlSpec),
    /// Controls that move together while `toggle`, a checkbox, is on: the
    /// dialog gives every number control among `children` the value just set
    /// on one of them. Each keeps its own parameter; the numbers of one group
    /// are all whole or all decimal (Posterize's linked channels).
    Linked {
        toggle: ControlSpec,
        children: Vec<UiNode>,
    },
}

pub struct ControlSpec {
    pub key: String,
    pub label: String,
    pub help: Option<String>,
    pub visible_if: Option<VisibilityRule>,
    pub enabled_if: Option<VisibilityRule>,
    pub kind: ControlKind,
}

pub enum ControlKind {
    SliderF32 { min: f32, max: f32, default: f32, step: Option<f32>, unit: Option<String>, logarithmic: bool },
    SliderI32 { min: i32, max: i32, default: i32, unit: Option<String> },
    Angle { default_deg: f32 },
    CenterOffset { default_x: f32, default_y: f32 },
    Color { default_rgba: [u8; 4], allow_alpha: bool },
    Checkbox { default: bool },
    Select { default: u32, options: Vec<EnumOption> },
    Radio { default: u32, options: Vec<EnumOption> },
    Seed { default: u64 },
}

pub struct VisibilityRule {
    pub key: String,
    pub equals: ParamValue,
}
```

### 6.2. Host rendering (`PluginUiHost`)

In the editor (`crates/openpaintr-gui`), `PluginUiHost` and `EffectDialogController` assemble the declarative UI.

```rust
pub struct EffectModalState {
    pub plugin_id: PluginId,
    pub schema: UiSchema,
    pub params: ParamBag,
    pub preview_enabled: bool,
    pub running_job: Option<PreviewJobHandle>,
    pub last_error: Option<String>,
}

pub trait PluginUiHost {
    /// Renders the `UiSchema` as an `egui` card or modal using `Theme::styled_card`.
    /// Returns `true` when the user changes a parameter.
    fn show_schema(
        &self,
        ui: &mut egui::Ui,
        theme: Theme,
        schema: &UiSchema,
        params: &mut ParamBag,
    ) -> bool;

    /// Renders the floating effect dialog with its title, generated controls,
    /// Preview checkbox, progress indicator, Reset Defaults, Cancel, and OK.
    fn show_effect_modal(
        &self,
        ctx: &egui::Context,
        theme: Theme,
        state: &mut EffectModalState,
    ) -> ModalOutcome;
}
```

The host provides the same behavior to all plugins.
- **Theme integration.** `Section` groups use `Theme::styled_card`. Sliders, checkboxes, angle dials, and color controls inherit the active light pastel or dark theme.
- **Reset defaults.** The footer button restores every `default` from `UiSchema` to `params` and restarts the preview.
- **Live preview and cancellation.** A control change calls `validate_params`, cancels the previous job, and schedules a new render after a short debounce, such as 16–32 ms.
- **Repeat last effect.** On **OK**, the host stores `(plugin_id, params)` in the session. **Repeat Last Effect** (`Ctrl+F` in the Paint.NET profile) applies them again without opening the dialog.

## 7. Operation registry

> **Status** — The registry, its host, and the native Invert Colors and Invert Alpha are in `openpaintr-engine` (`operations`). The Invert Colors prototype ran through the Wasm path, and its [findings](#75-invert-colors-prototype) and the revised contract were signed off by the project owner on November 30, 2026. [Roadmap item](roadmap.md#phase-5--plugin-engine-adjustments-effects-catalog-and-extensibility)

Every adjustment and effect is an entry in one registry in `openpaintr-engine`. Providers add entries; nothing else does. The native adjustments are the first provider. The Wasm provider, which turns installed `.openpdnr-plugin` packages into entries, follows with the plugin engine and changes neither the menus nor the host.

The interface builds the **Adjustments** and **Effects** menus, the shortcut registrations, and Repeat from the registry, never from a fixed list. The command line lists and runs entries through the same registry, so both front ends call one implementation (architecture rule B1).

### 7.1. Entries

Each entry has three parts. All of them are plain data or engine code, with no windowing or widget type (rules A2 and B2).

```rust
/// What the menus, shortcuts, and command line know about an entry.
pub struct OperationDescriptor {
    /// Stable identifier, also the history and Repeat key. Native entries
    /// use the reserved `openpaintr.` prefix; packages use their manifest `id`.
    pub id: OperationId,
    /// Translation key of the menu label. Native entries resolve it in the
    /// bundled catalogs; plugin entries in the package's own translations.
    pub label_key: LabelKey,
    pub kind: OperationKind,
    /// Submenu key, required for effects and optional for adjustments.
    pub category: Option<CategoryKey>,
    /// Stable action identifier in `shortcuts.schema.json`, with its default
    /// binding in each profile.
    pub shortcut_action: Option<ShortcutActionId>,
    pub supports_repeat: bool,
}

pub enum OperationKind {
    Adjustment,
    Effect,
}

/// One entry: descriptor, parameter schema, and execution.
pub trait Operation: Send + Sync {
    fn descriptor(&self) -> &OperationDescriptor;

    /// Declarative parameters (section 6). `UiSchema` and `ParamBag` move to
    /// the engine as plain data; the interface renders them.
    fn schema(&self) -> &UiSchema;

    /// Native entries may name a dedicated dialog for controls the schema
    /// cannot express, such as the Curves editor or the Levels histogram.
    fn dialog(&self) -> DialogKind {
        DialogKind::Schema
    }

    fn validate(&self, ctx: &OperationContext, params: ParamBag) -> Result<ParamBag, Diagnostic>;
    fn plan(&self, ctx: &OperationContext, params: &ParamBag) -> Result<RenderPlan, Diagnostic>;

    /// Optional global reduction over the source pixels, such as a histogram.
    /// The host calls `reduce_tile` on every tile, then `finish_reduction`
    /// once, and passes the result to every `render_tile` call.
    fn reduction(&self) -> Option<&dyn Reduction> {
        None
    }

    fn render_tile(
        &self,
        ctx: &OperationContext,
        params: &ParamBag,
        reduction: Option<&ReductionResult>,
        region: TileRegion,
        src: TileView<'_>,
    ) -> Result<TileBuf, Diagnostic>;
}

pub trait Reduction: Send + Sync {
    /// `coverage`: one byte per pixel of the tile's output area, row by row,
    /// without the halo; `None` without a selection.
    fn reduce_tile(&self, ctx: &OperationContext, params: &ParamBag, region: TileRegion, src: TileView<'_>,
        coverage: Option<&[u8]>) -> Result<PartialReduction, Diagnostic>;
    fn finish_reduction(&self, ctx: &OperationContext, params: &ParamBag, partials: Vec<PartialReduction>)
        -> Result<ReductionResult, Diagnostic>;
}

/// A source of entries: the native adjustments, or the Wasm provider.
pub trait OperationProvider {
    fn entries(&self) -> Vec<Arc<dyn Operation>>;
}
```

`PartialReduction` and `ReductionResult` are opaque bytes, so a Wasm entry and a native entry pass through the same host code. A reduction receives the selection's coverage of each tile, in the WIT as `coverage`: one byte per pixel of the output area, row by row, without the halo, and absent without a selection.

### 7.2. Registration and menus

- Native providers register first. A package whose `id` starts with `openpaintr.`, or collides with a registered entry, is rejected with an actionable error; package precedence among themselves follows [section 3.2](#32-discovery-and-precedence).
- **Adjustments** lists the native entries in Paint.NET 5.2 order, then a separator, then plugin adjustments: those with a `menu.category` in submenus, the rest directly.
- **Effects** lists entries by category submenu, as in the Paint.NET 5.2 catalog.
- Each `shortcut_action` is registered in the central shortcut system with its defaults from the Paint.NET and Adobe profiles. Saved customizations survive entries being added or removed (rule D6).

### 7.3. Shared host

One host in the engine runs every entry, whatever its provider. It validates parameters, holds the operation being adjusted as a session (rule C3), schedules cancelable asynchronous tile previews that redraw only changed tiles (rule C5), composites through the selection's `TMask` coverage ([section 5.3](#53-final-compositing-and-tmask-selection-coverage), rule C6), resets to defaults, records one history entry per commit with its memory accounted for (rule C4), and stores `(id, params)` for Repeat. The interface renders the schema or the entry's dialog and turns gestures into host calls.

### 7.4. Draft changes to the WIT contract

> **Adopted** — The prototype confirmed these changes with the revisions in [section 7.5](#75-invert-colors-prototype); [section 4](#4-abi-and-wit-contract-openpdnrplugin100) holds the result. The draft below is kept as the record of what was tested.

The prototype must confirm or revise these changes before `openpdnr:plugin@1.0.0` is frozen.

```wit
// Proposed additions to openpdnr:plugin@1.0.0 (draft).
world operation-plugin {
    use types.{effect-context, param-entry, render-plan, tile-region};

    export describe-ui: func() -> list<u8>;
    export validate-params: func(ctx: effect-context, params: list<param-entry>) -> result<list<param-entry>, string>;
    export plan-render: func(ctx: effect-context, params: list<param-entry>) -> result<render-plan, string>;

    // Called only when the manifest declares `capabilities.needs_reduction`.
    export reduce-tile: func(
        ctx: effect-context,
        params: list<param-entry>,
        region: tile-region,
        src-pixels: list<u8>,
    ) -> result<list<u8>, string>;
    export finish-reduction: func(
        ctx: effect-context,
        params: list<param-entry>,
        partials: list<list<u8>>,
    ) -> result<list<u8>, string>;

    export render-tile: func(
        ctx: effect-context,
        params: list<param-entry>,
        region: tile-region,
        src-pixels: list<u8>,
        reduction: option<list<u8>>,
    ) -> result<list<u8>, string>;
}
```

Open questions for the prototype:
- Whether the world is renamed from `effect-plugin` to `operation-plugin`, and `effect-context` to `operation-context`, now that adjustments use it too.
- Whether the reduction exports are always present (and return an error when unused) or live in a second world, since a component cannot have optional exports.
- The cost of crossing the boundary per `256 × 256` tile for an operation as cheap as Invert Colors, compared with the native entry, and whether larger tiles are needed for `max_halo_px = 0`.
- Whether opaque bytes for reductions are enough, or a typed histogram record is worth adding.

### 7.5. Invert Colors prototype

Before the registry interface is frozen, Invert Colors runs through the Wasm path:
1. A module built against a draft of `openpdnr-plugin-sdk`, exporting the draft world above.
2. A minimal provider that loads it with `wasmtime` and registers it as an ordinary entry next to the native Invert Colors.
3. A check that both entries produce identical pixels, with and without an antialiased selection, and a measurement of the per-tile overhead.

The prototype has its own Cargo `[workspace]` and is not a member of the project's workspace, so it adds no dependency to the closed lists (rules A1 and A3). Adding `wasmtime` to a workspace crate belongs to the plugin engine item and needs the project owner's approval.

The prototype is in [`prototypes/operation-registry`](../prototypes/operation-registry): the proposed contract (`wit/operation.wit`), which the guest implements in full and of which the host calls only `render-tile`, the guest (`guest`, built for `wasm32-wasip2`, which produces an 86 KB component), and the provider with its tests (`host`, on `wasmtime` 51 and `wasmtime-wasi` 51, with `wit-bindgen` 0.63 in the guest).

```sh
cd prototypes/operation-registry
cargo build --release -p invert-colors-guest --target wasm32-wasip2
cargo test --release -p operation-registry-host
cargo test --release -p operation-registry-host -- --ignored --nocapture  # measurements
```

**Findings** — November 29, 2026. The contract is the prototype's `wit/operation.wit`, signed off by the project owner on November 30, 2026 and now in section 4. Findings 1, 4, 7, 8, and 10 come from running the prototype; findings 2, 3, 5, 6, 9, and 11 are design decisions it informed, and the host's calls to `describe-ui`, `validate-params`, `plan-render`, and the reduction exports remain for the plugin engine item. The measurements used the prototype's lock file of that day, which is not versioned; they are indicative.

1. **Parity.** The Wasm entry registers through `Registry::add` as an ordinary adjustment and produces the same pixels as the native Invert Colors, with no selection and with an antialiased ellipse.
2. **Names.** The world is `operation-plugin` and its context `operation-context`: adjustments use it as much as effects. Adopted.
3. **Reductions.** The reduction exports are always present; an entry without a reduction returns an error, and the host calls them only when the manifest declares `capabilities.needs_reduction`. A guest implements two trivial functions; a second world would double the kinds of component. Adopted. Whether opaque bytes suffice is left to Auto-Level and Levels, the first entries with a reduction.
4. **Cost of the boundary.** On one thread, a `256 × 256` tile costs about 48 µs through Wasm against 4–6 µs native (copying 256 KiB in and out, about 0.7 ns per pixel). Applied to a `4096 × 4096` layer on 24 threads, Invert Colors takes 26–28 ms native and 29–30 ms through Wasm, three runs each: the host's own reading, compositing, and allocation dominate. Larger tiles are not needed for `halo = 0`.
5. **Smaller records.** `tile-region` keeps the output area and `halo`; the input area follows from them. `has-selection` duplicates `sel-bounds` and is removed. `render-plan` becomes a record of `halo`, `border`, and `format`; the plugin engine item adds the GPU passes to it as a list that is empty for CPU-only entries. The prototype left out `dpi-x` and `dpi-y`, which stay in the contract.
6. **Labels.** History entries take `&'static str` labels, so a package's label, which comes from its own translations, cannot reach the history yet. The plugin engine item changes the history's label to an owned key (rule F1 applies, since history changes).
7. **Sandbox.** A component built for `wasm32-wasip2` imports WASI through the standard library even when it uses none of it. The prototype links WASI with an empty context: no directories, environment, network, or arguments. The plugin engine item decides whether to refuse components that import more than that minimal set.
8. **Instances.** A `Store` is not shared between threads, so the provider keeps a pool of instances, one per thread rendering at the same time.
9. **Native entries.** A first version of the native provider called its map through a function pointer for each pixel and took about 50 µs per tile, slower than the Wasm path; the provider is now generic over the map, so that the loop is inlined (4–6 µs).
10. **Transparent pixels.** Where selection coverage is full, the host writes the result exactly, so that the color under a transparent pixel survives; interpolating there with premultiplied alpha erased it, and Invert Alpha applied twice did not restore the layer.
11. **Changes to section 7.1.** The descriptor carries what the menus need without calling the entry: the `dialog` (none, schema, or native), and the default bindings for each shortcut profile. Native errors are `io::Error` carrying a `Diagnostic`, as elsewhere in the engine. The prototype passes guest and runtime errors as untranslated text; the plugin engine wraps them in a `Diagnostic` with a key (rule D2).
12. **Untrusted descriptions.** The registry refuses an entry whose schema has repeated keys, unordered or non-finite ranges, or defaults outside them, and the host refuses a halo above `MAX_HALO` (1024 px), so that a package cannot make the host panic or allocate without bound. Limits on fuel, time, and memory per call belong to the plugin engine item, as does discarding an instance after a trap, which the prototype already does.

## 8. Minimal plugin SDK (`openpdnr-plugin-sdk`)

The workspace will provide a `#![no_std]` crate with `alloc` at `crates/openpdnr-plugin-sdk`. It handles ABI serialization and raw Wasm pointers for plugin authors.

| Module | Responsibility |
| --- | --- |
| `sdk::meta` | Document context (`EffectContext`), primary and secondary colors, and the seed. |
| `sdk::ui` | Fluent `UiBuilder` for `SliderF32`, `SliderI32`, `Angle`, `CenterOffset`, `Color`, `Select`, `Seed`, and `visible_if` rules. |
| `sdk::params` | Typed reads by key through `Params` (`f32_or`, `i32_or`, `bool_or`, `color_or`, `seed_or`, and `choice_or`). |
| `sdk::tile` | `TileView` with safe `(x, y)` access to the expanded halo and RGBA8/RGBA32F helpers, plus `TileMut` and alpha premultiplication utilities. |
| `sdk::gpu` | `GpuPlanBuilder` for `RenderPlan::GpuPasses` with safe `bytemuck` serialization. |
| `sdk::simd` | Lightweight wrappers over `core::arch::wasm32` (`v128`) for four-channel floating-point RGBA vectors. |
| `sdk::export_effect!` | Macro that registers the `EffectPlugin` trait implementation and generates the Wasm runtime exports. |
