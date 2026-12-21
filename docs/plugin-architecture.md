# OpenPaintR Plugin Architecture (`.openpdnr-plugin`)

This document specifies the portable package format, hybrid execution model (**WebAssembly and WGSL shaders**), and declarative interface for OpenPaintR extensions. It describes the **1.0 contract** (`openpdnr:plugin@1.0.0`), as the [plugin engine plan](plugin-engine-plan.md#4-the-10-contract) freezes it. Features that 1.0 leaves for later are marked **later in 1.x**.

> **Project rule** — Implement every effect in the **Effects** menu as a `.openpdnr-plugin`, using the public API and minimal `openpdnr-plugin-sdk` available to third-party developers.

Plugins reach the editor through the **operation registry** ([section 7](#7-operation-registry)), the same registry that holds the native adjustments. A plugin is one provider of registry entries among others: the menus, shortcuts, Repeat, previews, and history treat every entry alike.

## 1. Cross-platform goals and guarantees

- **One package.** The same `.openpdnr-plugin` file runs on **Windows, macOS, and Linux** (`x86_64` and `aarch64`) without recompilation or platform-specific `.dll`, `.so`, or `.dylib` files.
- **Hybrid CPU and GPU execution.**
  - **`plugin.wasm`** (built for `wasm32-wasip2` with `simd128`) runs in a **`wasmtime`** sandbox. It validates parameters, plans passes, and processes tiles on the CPU.
  - Optional **`*.wgsl`** compute shaders are validated by **`naga`** and run through **`wgpu`** on Vulkan (Linux and Windows), DirectX 12 (Windows), or Metal (macOS), on a `wgpu` device of the program's own (decision D2 of the plan).
  - **Parity and fallback.** Plugins with a GPU path can use it when available. The CPU path is the reference: it supports systems without a compatible GPU, automated Linux and WSL tests, and deterministic inspection.
- **Host-rendered declarative UI.** The host creates controls directly in **`egui`** and provides the active light pastel or dark theme, asynchronous previews, and shortcuts. Plugins use the host UI and require no GUI libraries or native windows.
- **Security and stability.** Isolate linear memory per instance, deny arbitrary disk and network access, limit memory, and use cooperative epoch interruption to cancel obsolete previews. Report plugin errors in the status bar or dialog while keeping the editor open.
- **Selection fidelity and antialiasing.** Plugins work on tiles copied from the active layer. The host commits the results using the selection's own `TMask` coverage, as rasterized under the antialiasing mode active when the selection was created.

## 2. Architecture flow

```mermaid
flowchart LR
    PKG[".openpdnr-plugin package (manifest.json + ui.json + plugin.wasm + .wgsl)"] --> LOADER["PluginLoader (validation, no disk cache)"]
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
├── manifest.json          # Identity, entries, capabilities, shortcut defaults
├── ui.json                # Interface: dialogs, parameters, and controls, read without compiling
├── plugin.wasm            # Required WebAssembly component (wasm32-wasip2)
├── shaders/               # Optional WGSL compute shaders (GPU passes, later in 1.x for the CPU-only path)
│   ├── pass_h.wgsl
│   └── pass_v.wgsl
└── i18n/                  # Package translations, one file per bundled language code
    ├── en-us.json         # Required
    └── fr-fr.json
```

Each file is limited in size, and the ZIP archive is read with limits on total size, file count, entry size, and compression ratio (plan step 3). Icons and other assets are not part of 1.0.

### 3.1. Version 2 `manifest.json` schema

The schema is published as [`plugin-manifest.schema.json`](plugin-manifest.schema.json) (JSON Schema, draft 2020-12). The example below is valid against it.

```json
{
  "schema_version": 2,
  "id": "org.openpaintr.effects.gaussian-blur",
  "name": "Gaussian Blur",
  "version": "1.0.0",
  "api_version": "1.0",
  "author": "OpenPaintR Team",
  "license": "MIT",
  "wasm": "plugin.wasm",
  "entries": [
    {
      "key": "gaussian-blur",
      "kind": "effect",
      "label": "menu.gaussian_blur",
      "category": "blurs",
      "order": 30,
      "shortcut": {
        "action": "plugin.gaussian-blur",
        "paint_net": ["Ctrl+Alt+G"],
        "adobe": ["Ctrl+Alt+G"]
      },
      "capabilities": {
        "needs_reduction": false,
        "max_halo_px": 256,
        "source_regions": false,
        "needs_seed": false,
        "supports_repeat": true,
        "gpu_wgsl": true
      },
      "shaders": [
        { "id": "blur_h", "path": "shaders/pass_h.wgsl", "entry": "cs_main" },
        { "id": "blur_v", "path": "shaders/pass_v.wgsl", "entry": "cs_main" }
      ]
    }
  ]
}
```

| Field | Type | Required | Description |
| --- | --- | :---: | --- |
| `schema_version` | `u32` | Yes | Manifest format version (`2`). Unknown fields are refused. Version `1`, the draft that 0.4.0-alpha shipped, is refused with a request to rebuild the package. |
| `id` | `string` | Yes | Unique reverse-domain identifier (`[a-z0-9._-]+`). Packages with the `openpaintr.` prefix are reserved. |
| `name` / `version` | `string` | Yes | Catalog display name, and the plugin's SemVer version. |
| `api_version` | `string` | Yes | Plugin ABI version this package targets (`"1.0"`). |
| `author` / `license` | `string` | Yes | Shown in the plugin manager. |
| `wasm` | `string` | Yes | Relative path to the `.wasm` component inside the archive. |
| `entries` | `array` | Yes | Exactly one entry, described below: a package is one effect or adjustment. The array leaves room for a later version to allow more. |
| `entries[].key` | `string` | Yes | Entry name within the package (`[a-z0-9-]+`). The operation identifier is `id` + `/` + `key`. |
| `entries[].kind` | `string` | Yes | `"effect"` (listed under **Effects**) or `"adjustment"` (listed under **Adjustments**). The value `"filetype"` is reserved for phase 5E. |
| `entries[].label` | `string` | Yes | **Translation key** of the menu label, never text. The interface adds `…` itself when the entry opens a dialog. |
| `entries[].category` | `string` | Effects: yes | Submenu key: one of the nine Paint.NET 5.2 categories (`artistic`, `blurs`, `color`, `distort`, `noise`, `object`, `photo`, `render`, `stylize`), or a package category translated in its own catalog. Optional for adjustments. |
| `entries[].order` | `u32` | Yes | Position in its menu. The engine sorts by `order`, then by registration order. |
| `entries[].shortcut` | `object` | No | `action` is the stable identifier (`plugin.` followed by lowercase letters, digits, `.`, `_`, or `-`). `paint_net` and `adobe` list the default bindings for each profile, as `shortcuts.schema.json` writes them. |
| `entries[].capabilities.needs_reduction` | `bool` | Yes | The host calls `reduce-tile` and `finish-reduction` only when `true`. |
| `entries[].capabilities.max_halo_px` | `u32` | Yes | Largest halo `plan-render` may return, at most `MAX_HALO` (1024). |
| `entries[].capabilities.source_regions` | `bool` | Yes | The host calls `source-regions` for each tile or strip and passes the declared rectangles to `render-tile` or `render-strip` ([section 5.1](#51-cpu-tile-pipeline-cputiles)). |
| `entries[].capabilities.needs_seed` | `bool` | Yes | The entry reads the seed. |
| `entries[].capabilities.supports_repeat` | `bool` | Yes | Repeat Last Effect may run the entry again. |
| `entries[].capabilities.gpu_wgsl` | `bool` | Yes | The entry has GPU passes. Its CPU path is still required. |
| `entries[].shaders` | `array` | No | WGSL shaders with `id`, `path`, and an `entry` point name. Each is validated by `naga`. |

Pixels in 1.0 are always `rgba8`, so the manifest has no pixel-format field.

### 3.2. Discovery and precedence

At startup and on reload, `PluginLoader` searches these locations in order.
1. **Built-in packages.** Official packages from `sdk/effects/`, compiled for `wasm32-wasip2` by the build script of `openpaintr-plugins` on every build and embedded with `include_bytes!`, so they cannot be swapped on disk. Built packages are never committed. A committed SHA-256 list of their source files and of the SDK they build against, `sdk/effects/SOURCES.sha256`, is checked by a test; `.gitattributes` keeps those files at LF line endings so the hashes hold on every system. A package in another location with the id of a built-in package is refused.
2. **System directory.**
   - **Linux** — `/usr/share/openpaintr/plugins`, and the `openpaintr/plugins` directory under each path in `XDG_DATA_DIRS`.
   - **Windows** — `%ProgramData%\OpenPaintR\plugins`.
   - **macOS** — `/Library/Application Support/OpenPaintR/Plugins`.
3. **User directory.**
   - **Linux** — `$XDG_DATA_HOME/openpaintr/plugins` (defaults to `~/.local/share/openpaintr/plugins`)
   - **Windows** — `%APPDATA%\OpenPaintR\plugins`
   - **macOS** — `~/Library/Application Support/OpenPaintR/plugins`

The variable `OPENPAINTR_PLUGIN_PATH`, and the command line's `--plugins <directory>`, replace the system and user directories, so that tests do not depend on what a machine has installed.

When IDs collide, a newer SemVer package in the user directory can override an older system package only with explicit consent, given in the plugin manager and kept in `plugins.json`. A built-in package is never overridden: a package elsewhere with its id is refused (decision D8).

## 4. ABI and WIT contract (`openpdnr:plugin@1.0.0`)

> **Status** — Frozen as `openpdnr:plugin@1.0.0` by the plugin engine item (its step 0). The WIT below is the file [`crates/openpaintr-plugins/wit/operation.wit`](../crates/openpaintr-plugins/wit/operation.wit) and [`sdk/openpdnr-plugin-sdk/wit/operation.wit`](../sdk/openpdnr-plugin-sdk/wit/operation.wit), and the two copies must stay identical (checked with `diff`). Later changes are `1.x` additions that stay compatible with 1.0. Before the freeze of step 9, the contract gained declared source regions, ordered strips, and one entry per package ([contract changes](plugin-contract-changes-design.md)); packages built for 0.4.0-alpha are refused with a request to rebuild them.

**Incremental evolution.** After the freeze, the contract is extended, never edited: a new version adds interfaces, worlds, or optional manifest fields, and a frozen record keeps its fields' types and meaning. The engine keeps loading packages built for every earlier frozen version, and each frozen version keeps a test package that every later release runs against its golden pixels.

The boundary between the host and `plugin.wasm` uses value types and linear buffers for WIT and Component Model compatibility and a stable binary representation.

**What 1.0 holds.**
- **Pixels.** `rgba8`: straight alpha, sRGB, four bytes per pixel, exactly `openpaintr_core::Pixel`. Nothing is converted on the way in or out. **Later in 1.x:** `rgba32float`, and premultiplied or linear formats, each with the host doing the conversion.
- **Interface file.** Each package has a `ui.json` (schema: [`plugin-ui.schema.json`](plugin-ui.schema.json)), read without compiling anything. It holds `schema_version` and, per entry, whether the entry opens a dialog and its parameters with their controls. The menu's label, category, order, and shortcut defaults are in the manifest ([section 3.1](#31-version-2-manifestjson-schema)). The contract has no `describe-ui` export: the registry checks the interface file when it registers an entry, so a package registers without compiling.
- **Controls.** `float`, `int`, `checkbox`, `choice`, `color`, `seed`, `angle`, and `center_offset` (a pair of numbers). These are the engine's `Float`, `Int`, `Checkbox`, `Choice`, `Color`, and `Seed` controls, plus `Angle` and `CenterOffset`. **Later in 1.x:** `Radio`, `step`, `unit`, `logarithmic`, `help`, `visible_if`, collapsible sections, `InfoText`, and the dialog's `title`, `width_hint`, and `live_preview_default`.
- **Unknown fields.** `ui.json` and `manifest.json` have a `schema_version`. A file with a field its version does not define is refused, so a newer package fails clearly on an older OpenPaintR.
- **Package translations.** `i18n/<language>.json`, one file per bundled language code, named as the catalogs in `translations/` are (`en-us`, `fr-fr`, `es-es`, `de-de`, `pt-br`, `it-it`, `ru-ru`, `ar-sa`, `zh-cn`, `ja-jp`), each at most 256 KiB. English is required. Keys are local to the package. A missing translation falls back to the package's English, then to the key.

```wit
// openpdnr:plugin@1.0.0, frozen by the plugin engine item
// (docs/plugin-architecture.md, section 4). The document and this file must stay identical.
package openpdnr:plugin@1.0.0;

interface types {
    enum pixel-format {
        rgba8-unorm,
    }

    enum border-mode {
        clamp,
        mirror,
        wrap,
        transparent,
    }

    enum schedule {
        parallel-tiles,
        ordered-strips,
    }

    record source-rect {
        x: s32,
        y: s32,
        w: u32,
        h: u32,
    }

    record source-block {
        rect: source-rect,
        pixels: list<u8>,
    }

    record operation-context {
        doc-width: u32,
        doc-height: u32,
        primary-rgba: list<u8>,
        secondary-rgba: list<u8>,
        sel-bounds: option<tuple<u32, u32, u32, u32>>,
        seed: u64,
        dpi-x: f64,
        dpi-y: f64,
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
        pair(tuple<f32, f32>),
    }

    record param-entry {
        key: string,
        val: param-value,
    }

    record gpu-pass {
        shader-id: string,
        entry-point: string,
        workgroups-per-tile: tuple<u32, u32, u32>,
        uniform-bytes: list<u8>,
        reads-previous-pass: bool,
    }

    record render-plan {
        halo: u32,
        border: border-mode,
        format: pixel-format,
        schedule: schedule,
        passes: list<gpu-pass>,
    }

    record strip-output {
        pixels: list<u8>,
        carry: list<u8>,
    }
}

world operation-plugin {
    use types.{operation-context, param-entry, render-plan, source-block, source-rect, strip-output, tile-region};

    export validate-params: func(ctx: operation-context, params: list<param-entry>) -> result<list<param-entry>, string>;
    export plan-render: func(ctx: operation-context, params: list<param-entry>) -> result<render-plan, string>;

    // Called only when the manifest declares `capabilities.source_regions`;
    // returns the rectangles of the source that rendering `region` reads, in
    // document coordinates.
    export source-regions: func(
        ctx: operation-context,
        params: list<param-entry>,
        region: tile-region,
    ) -> result<list<source-rect>, string>;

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

    // Called for each tile when `plan-render` returns `parallel-tiles`.
    export render-tile: func(
        ctx: operation-context,
        params: list<param-entry>,
        region: tile-region,
        src-pixels: list<u8>,
        sources: list<source-block>,
        reduction: option<list<u8>>,
    ) -> result<list<u8>, string>;

    // Called for each strip from top to bottom when `plan-render` returns
    // `ordered-strips`; an entry that only uses `parallel-tiles` returns an error.
    export render-strip: func(
        ctx: operation-context,
        params: list<param-entry>,
        region: tile-region,
        src-pixels: list<u8>,
        sources: list<source-block>,
        reduction: option<list<u8>>,
        carry: option<list<u8>>,
    ) -> result<strip-output, string>;
}
```

The 1.0 changes from the prototype's first revision: `describe-ui` is removed; `render-plan` gains `passes`; `operation-context` gains `dpi-x` and `dpi-y`; `param-value` gains `pair` for `center_offset`; `pixel-format` keeps only `rgba8-unorm` in 1.0. Names are the `openpdnr` names of [section 2 of the plan](plugin-engine-plan.md#2-names).

## 5. Hybrid execution model (CPU Wasm and GPU WGSL)

### 5.1. CPU tile pipeline (`CpuTiles`)

1. Before processing, the host calls `plan_render(ctx, params)`, which returns `(halo, border, format)` and any GPU passes. The halo may not exceed the manifest's `max_halo_px`.
2. The host divides the active selection's bounding box, or the whole document when there is no selection, into **`256 × 256 px` tiles**.
3. During an interactive preview, visible tiles receive top priority. When a slider moves, the cancellation token interrupts the previous batch through the `wasmtime` epoch.
4. For each tile, the host fills an expanded `(256 + 2 * halo) × (256 + 2 * halo)` buffer using the selected border mode at document edges. It then calls `render_tile` in a host thread pool, with one Wasm instance and `Store` per worker.
5. When the manifest sets `needs_reduction`, the host first calls `reduce_tile` on every tile and `finish_reduction` once, and passes the result to every `render_tile` call.
6. When the manifest sets `source_regions`, the host calls `source_regions` for each tile and passes the declared rectangles' pixels to `render_tile` as `sources`, in the declared order. Pixels outside the document follow the plan's border mode, as the halo does. One call may declare at most 4096 rectangles and 4,194,304 pixels in all, overlaps counted each time. When a tile's regions exceed that budget, the host splits the tile into four and asks again for each quarter, down to one pixel; a single pixel over the budget fails. The result does not depend on the splitting. Reductions receive no regions.

**Ordered strips.** When `plan_render` returns the `ordered-strips` schedule, the host does not render tiles. It renders strips as wide as the selection's bounds and 256 pixels high, one after another from top to bottom, on one thread, through `render_strip`. Each strip receives the previous strip's `carry`, opaque bytes of at most 64 MiB (`none` for the first), and returns its own. A strip may declare source regions, but is never split. Error diffusion, where each pixel depends on output already computed, needs this schedule. A preview of such an entry renders from the top of the selection's bounds, and a change of parameter restarts it there. This schedule has no GPU passes, by design: a plan that returns both is refused.

### 5.2. GPU pipeline with WGSL shaders (`GpuPasses`)

**Later in 1.x:** the executor is part of the plugin engine's step 7. The contract already carries the passes, and a plugin without GPU passes returns an empty `passes` list.

Use this pipeline for costly parallel effects such as large-radius blurs, distortions, fractals, and glow.
1. `plan_render` returns a `render-plan` with `halo`, `border`, `format`, and `passes`.
2. Each `gpu-pass` declares the following fields.
   - `shader-id` names a shader listed in `manifest.json`, and `entry-point` its entry function.
   - `workgroups-per-tile` is the dispatch size for one tile.
   - `uniform-bytes` holds the pass's own uniform struct, `#[repr(C)]` and 16-byte aligned (`std140` / `bytemuck::Pod`).
   - `reads-previous-pass` chains ping-pong passes, such as horizontal and vertical blur.
3. OpenPaintR reserves the following bindings in group 0. The textures are `rgba8unorm`, and 1.0 has no sampler: shaders read with `textureLoad` and never clamp to the tile.

| Binding | WGSL declaration | Contents |
| --- | --- | --- |
| `@group(0) @binding(0)` | `var src: texture_2d<f32>` | The source tile with its halo, `rgba8unorm`, read with `textureLoad` only. |
| `@group(0) @binding(1)` | `var dst: texture_storage_2d<rgba8unorm, write>` | The output: the tile's size without the halo. |
| `@group(0) @binding(2)` | `var<uniform> pass_params: PassUniforms` | The pass's own `uniform-bytes`. |
| `@group(0) @binding(3)` | `var<uniform> host: HostUniforms` | The definition below. |
| `@group(0) @binding(4)` | `var<storage, read> reduction: array<u32>` | The reduction's result, or one empty word when the entry has no reduction. |
| `@group(0) @binding(5)` | `var source: texture_2d<f32>` | The whole source at document size, `rgba8unorm`, read with `textureLoad` only, for an entry that declares `source_regions`; a 1 × 1 transparent texture otherwise. The SDK's `source_load(p: vec2<i32>, border: u32) -> vec4<f32>` applies the border mode, numbered in the WIT order of `border-mode`, to coordinates outside the document, as the CPU path does. A document larger than the device's largest texture renders the entry on the CPU. |

The host's uniform block has one definition, shared by these documents and the SDK's `gpu` module:

```wgsl
struct HostUniforms {
    tile_origin: vec2<u32>,   // offset 0: top-left corner of the tile in the document
    tile_size: vec2<u32>,     // offset 8: tile size without the halo
    doc_size: vec2<u32>,      // offset 16: document size
    halo: u32,                // offset 24
    seed_pad: u32,            // offset 28: unused
    seed: vec2<u32>,          // offset 32: low and high 32 bits of the seed
    dpi: vec2<f32>,           // offset 40: resolution in dots per inch
    primary: vec4<f32>,       // offset 48: primary color, straight alpha, 0..1
    secondary: vec4<f32>,     // offset 64: secondary color, straight alpha, 0..1
};                            // 80 bytes in total
```

**Halo and borders.** The host fills the halo with the plan's border mode before uploading, exactly as the CPU host does. With chained passes, every intermediate texture keeps the full halo, and the plan's halo must cover the sum of what the passes read beyond the tile.

4. If no supported `wgpu` device is available, such as in a headless session or on incompatible hardware, the host renders the entry on the CPU through `render_tile`.

### 5.3. Final compositing and `TMask` selection coverage

The host owns writes to `Document`. When it receives a processed tile, it applies these rules.
- With no active selection, write the tile to the temporary preview or commit layer.
- With an active selection, interpolate each pixel `(x, y)` between its original and effect values using the selection's `TMask` coverage `cov = selection.coverage_u8((x, y))`. Colors are weighted by their alpha, and the result is truncated, as Paint.NET 5.2 does; full coverage writes the effect's pixel exactly.
- On **OK**, save the consolidated changes as a single `Edit::Raster` entry in the document history.

## 6. Declarative UI (`UiSchema`) and host rendering

### 6.1. Declarative data model (`UiSchema`)

A package's interface is the flat parameter list of [`ui.json`](plugin-ui.schema.json). The engine's `openpaintr_engine::operations::schema` holds the same model: the native entries may also use the richer tree below (sections, linked groups, separators), which packages cannot use in 1.0.

Example `ui.json` for an entry with a dialog. It is valid against [`plugin-ui.schema.json`](plugin-ui.schema.json).

```json
{
  "schema_version": 1,
  "entries": [
    {
      "key": "gaussian-blur",
      "dialog": true,
      "parameters": [
        { "key": "radius", "label": "param.radius", "control": "int", "min": 0, "max": 200, "default": 6 },
        { "key": "tint", "label": "param.tint", "control": "color", "default": [255, 255, 255, 255], "allow_alpha": false },
        { "key": "center", "label": "param.center", "control": "center_offset", "default": [0.0, 0.0] }
      ]
    }
  ]
}
```

The 1.0 control model, as the engine holds it:

```rust
pub struct UiSchema {
    pub dialog: bool,
    pub params: Vec<ParamSpec>,
}

pub struct ParamSpec {
    pub key: String,
    /// Translation key of the label.
    pub label: LabelKey,
    pub control: ControlKind,
}

pub enum ControlKind {
    Float { min: f32, max: f32, default: f32 },
    Int { min: i32, max: i32, default: i32 },
    Checkbox { default: bool },
    Choice { default: u32, options: Vec<LabelKey> },
    Color { default_rgba: [u8; 4], allow_alpha: bool },
    Seed { default: u64 },
    Angle { default_deg: f32 },
    CenterOffset { default_x: f32, default_y: f32 },
}
```

Each control stores its value in `ParamValue`: `Float` as `f32`, `Int` as `i32`, `Checkbox` as `bool`, `Choice` as the option index, `Color` as `[u8; 4]`, `Seed` as `u64`, `Angle` as `f32` degrees, and `CenterOffset` as a `Pair` of `f32` values. The WIT `param-value` has a case for each of them.

**Later in 1.x:** `step`, `unit`, `logarithmic`, `help`, `visible_if`, `Radio`, collapsible sections, `InfoText`, and the dialog's `title`, `width_hint`, and `live_preview_default`.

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
- **Theme integration.** Sliders, checkboxes, angle dials, and color controls inherit the active light pastel or dark theme.
- **Reset defaults.** The footer button restores every `default` from `UiSchema` to `params` and restarts the preview.
- **Live preview and cancellation.** A control change calls `validate_params`, cancels the previous job, and schedules a new render after a short debounce, such as 16–32 ms.
- **Repeat last effect.** On **OK**, the host stores `(entry id, params)` in the session. **Repeat Last Effect** (`Ctrl+F` in the Paint.NET profile) applies them again without opening the dialog.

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
    /// Position in the menu: entries sort by `order`, then by registration.
    pub order: u32,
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

    /// Rectangles of the source, in document coordinates, that rendering
    /// `region` reads beyond its halo. Empty by default. The host passes their
    /// pixels in `TileView::sources`, within the budget of section 5.1.
    fn source_regions(&self, ctx: &OperationContext, params: &ParamBag, region: TileRegion)
        -> Result<Vec<SourceRect>, Diagnostic> {
        Ok(Vec::new())
    }

    /// One strip of the `OrderedStrips` schedule, from top to bottom: writes
    /// its output and returns the carry for the next strip. An error by default.
    fn render_strip(
        &self,
        ctx: &OperationContext,
        params: &ParamBag,
        reduction: Option<&ReductionResult>,
        region: TileRegion,
        src: TileView<'_>,
        carry: Option<&[u8]>,
    ) -> Result<(TileBuf, Vec<u8>), Diagnostic>;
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

`PartialReduction` and `ReductionResult` are opaque bytes, so a Wasm entry and a native entry pass through the same host code. A reduction receives the selection's coverage of each tile, in the WIT as `coverage`: one byte per pixel of the output area, row by row, without the halo, and absent without a selection. In the engine, `validate`, `plan`, `source_regions`, `render_tile`, `render_strip`, `reduce_tile`, and `finish_reduction` also receive the `CancelToken`; native entries ignore it. `plan` returns a `RenderPlan` with the halo, the border mode, and the `Schedule` (`ParallelTiles` by default, or `OrderedStrips`). Native entries keep the defaults: no regions, parallel tiles.

### 7.2. Registration and menus

- Native providers register first. A package whose `id` starts with `openpaintr.`, or collides with a registered entry, is rejected with an actionable error; package precedence among themselves follows [section 3.2](#32-discovery-and-precedence).
- **Adjustments** lists the native entries in Paint.NET 5.2 order, then a separator, then plugin adjustments: those with a `category` in submenus, the rest directly.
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

The prototype is in [`prototypes/operation-registry`](../prototypes/operation-registry): the contract (`wit/operation.wit`), which the guest implements (`guest`, built for `wasm32-wasip2`, which produces an 86 KB component), and the provider with its tests (`host`, on `wasmtime` 51 and `wasmtime-wasi` 51, with `wit-bindgen` 0.63 in the guest). It was last checked against the 1.0 contract, with the engine's current context and `order` field.

```sh
cd prototypes/operation-registry
cargo build --release -p invert-colors-guest --target wasm32-wasip2
cargo test --release -p operation-registry-host
cargo test --release -p operation-registry-host -- --ignored --nocapture  # measurements
```

**Findings** — November 29, 2026. The contract is the prototype's `wit/operation.wit`, signed off by the project owner on November 30, 2026 and now in section 4. Findings 1, 4, 7, 8, and 10 come from running the prototype; findings 2, 3, 5, 6, 9, and 11 are design decisions it informed. The host no longer calls `describe-ui`: the interface file replaces it, as section 4 states. The measurements used the prototype's lock file of that day, which is not versioned; they are indicative.

1. **Parity.** The Wasm entry registers through `Registry::add` as an ordinary adjustment and produces the same pixels as the native Invert Colors, with no selection and with an antialiased ellipse.
2. **Names.** The world is `operation-plugin` and its context `operation-context`: adjustments use it as much as effects. Adopted.
3. **Reductions.** The reduction exports are always present; an entry without a reduction returns an error, and the host calls them only when the manifest declares `capabilities.needs_reduction`. A guest implements two trivial functions; a second world would double the kinds of component. Adopted. Whether opaque bytes suffice is left to Auto-Level and Levels, the first entries with a reduction.
4. **Cost of the boundary.** On one thread, a `256 × 256` tile costs about 48 µs through Wasm against 4–6 µs native (copying 256 KiB in and out, about 0.7 ns per pixel). Applied to a `4096 × 4096` layer on 24 threads, Invert Colors takes 26–28 ms native and 29–30 ms through Wasm, three runs each: the host's own reading, compositing, and allocation dominate. Larger tiles are not needed for `halo = 0`.
5. **Smaller records.** `tile-region` keeps the output area and `halo`; the input area follows from them. `has-selection` duplicates `sel-bounds` and is removed. `render-plan` becomes a record of `halo`, `border`, and `format`, and gains `passes`, a list that is empty for CPU-only entries. `dpi-x` and `dpi-y` stay in the contract, as the engine's context now carries them.
6. **Labels.** History entries took `&'static str` labels, so a package's label, which comes from its own translations, could not reach the history. The plugin engine item changes the history's label to an owned key (rule F1 applies, since history changes).
7. **Sandbox.** A component built for `wasm32-wasip2` imports WASI through the standard library even when it uses none of it. The prototype links WASI with an empty context: no directories, environment, network, or arguments. The plugin engine item refuses components that import outside that minimal set (decision D3).
8. **Instances.** A `Store` is not shared between threads, so the provider keeps a pool of instances, one per thread rendering at the same time.
9. **Native entries.** A first version of the native provider called its map through a function pointer for each pixel and took about 50 µs per tile, slower than the Wasm path; the provider is now generic over the map, so that the loop is inlined (4–6 µs).
10. **Transparent pixels.** Where selection coverage is full, the host writes the result exactly, so that the color under a transparent pixel survives; interpolating there with premultiplied alpha erased it, and Invert Alpha applied twice did not restore the layer.
11. **Changes to section 7.1.** The descriptor carries what the menus need without calling the entry: the default bindings for each shortcut profile, and `order`. Native errors are `io::Error` carrying a `Diagnostic`, as elsewhere in the engine. The prototype passed guest and runtime errors as untranslated text; the plugin engine wraps them in a `Diagnostic` with a key (rule D2).
12. **Untrusted descriptions.** The registry refuses an entry whose schema has repeated keys, unordered or non-finite ranges, or defaults outside them, and the host refuses a halo above `MAX_HALO` (1024 px), so that a package cannot make the host panic or allocate without bound. Limits on fuel, time, and memory per call are set by the plugin engine item (decision D9), as is discarding an instance after a trap, which the prototype already does.

## 8. Minimal plugin SDK (`openpdnr-plugin-sdk`)

The SDK is a `#![no_std]` crate with `alloc`, built for `wasm32-wasip2`. It lives in `sdk/openpdnr-plugin-sdk/`, **outside** the project's workspace, with its own `Cargo.toml` and lock file (decision D10). It depends on no OpenPaintR crate, and it provides the WIT bindings, the export macro, and the helpers below.

The author implements one trait. Only `plan_render` is required. An entry implements `render_tile` when its plan uses `ParallelTiles`, or `render_strip` when it uses `OrderedStrips`; the other one keeps its default, which returns an error. The reduction methods and `source_regions` have defaults too, so an entry writes only what it uses.

```rust
pub trait EffectPlugin {
    /// Default: the parameters as given.
    fn validate_params(&self, ctx: &OperationContext, params: Params) -> Result<Params, String> { Ok(params) }

    fn plan_render(&self, ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String>;

    /// Called only when the manifest sets `source_regions`. Default: no regions.
    fn source_regions(&self, ctx: &OperationContext, params: &Params, region: &TileRegion)
        -> Result<Vec<SourceRect>, String> { Ok(Vec::new()) }

    /// Called only when the manifest sets `needs_reduction`.
    fn reduce_tile(&self, ctx: &OperationContext, params: &Params,
        src: &TileView, coverage: Option<&[u8]>) -> Result<Vec<u8>, String> { Err("no reduction".into()) }
    fn finish_reduction(&self, ctx: &OperationContext, params: &Params, partials: Vec<Vec<u8>>)
        -> Result<Vec<u8>, String> { Err("no reduction".into()) }

    /// `reduction` is the result of `finish_reduction`, or `None` without a reduction.
    /// For `ParallelTiles`. Default: an error.
    fn render_tile(&self, ctx: &OperationContext, params: &Params, reduction: Option<&[u8]>,
        src: &TileView, dst: &mut TileMut) -> Result<(), String> { Err("no parallel tiles".into()) }

    /// For `OrderedStrips`: `carry` is what the strip above returned (`None` for the
    /// first strip); the returned bytes go to the strip below. Default: an error.
    fn render_strip(&self, ctx: &OperationContext, params: &Params, reduction: Option<&[u8]>,
        src: &TileView, carry: Option<&[u8]>, dst: &mut TileMut) -> Result<Vec<u8>, String> {
        Err("no ordered strips".into()) }
}

export_effect!(MyPlugin);
```

| Module | Responsibility |
| --- | --- |
| `sdk::meta` | Document context (`OperationContext`): size, primary and secondary colors, selection bounds, seed, and DPI. |
| `sdk::ui` | `UiBuilder`, which writes the `ui.json` file from the same description the plugin's parameter reads use, so the two cannot disagree. Its controls are the 1.0 list of section 6.1. |
| `sdk::params` | Typed reads by key through `Params` (`f32_or`, `i32_or`, `bool_or`, `color_or`, `seed_or`, `choice_or`, and `pair_or`). |
| `sdk::tile` | `TileView::rgba8(x, y)` reads the expanded input at coordinates relative to the output area's top-left corner (`i32`, valid from `-halo` to the size plus `halo`), and panics outside it. `TileView::source(x, y)` reads a declared source region in document coordinates and returns `None` outside every block. `TileRegion` is the output area passed to `source_regions`. `TileMut::set_rgba8` writes the output. `TileView::row_bytes(y)` returns the input bytes of row `y` (the left and right halos included) as `&[u8]`, and panics outside the tile and its halo; `TileMut::row_bytes_mut(y)` returns the `width * 4` output bytes of row `y` as `&mut [u8]`, and panics outside the tile. Pixels are `rgba8` only. |
| `sdk::source` | `SourceRect`, a rectangle in document coordinates, and `merge_rects`, which merges a list down to the host's rectangle limit (also re-exported at the crate root). |
| `sdk::plan` | `RenderPlan` with `cpu_tiles(halo, border, format)` and `cpu_strips(halo, border, format)`, the `Schedule` each sets, and the re-exported `BorderMode` and `PixelFormat` (`Rgba8Unorm` is the only format in 1.0). `passes` stay empty until step 7. |
| `sdk::effect` | The `EffectPlugin` trait of this section. |
| `sdk::math` | Deterministic `libm` math functions on `f64` (and `f32` for the `*f` forms): trigonometric, inverse trigonometric, exponential, logarithmic, power, rounding, and `hypot`, so that results are the same on every platform (rule A7). |
| `sdk::simd` | `Rgba`, four `i32` lanes with `add`, `scale`, and `clamp`. On `wasm32` with `simd128` the lanes are a `v128`; otherwise they are plain arithmetic. Both give the same integers. |
| `sdk::blend` | Linear-light (IEC 61966-2-1) compositing and blend modes (W3C and Direct2D definitions), shared by the built-in fractal effects (`julia-fractal`, `mandelbrot-fractal`) and available to third-party plugins. |
| `sdk::sweep` | Weighted path-blur sampling pipeline (`Path`, `source_regions`, `render`) in premultiplied linear light, shared by `radial-blur` and `zoom-blur`. |
| `sdk::warp` | Paint.NET 5.2's distortion pipeline (`Edge`, `Warp`, supersampled bilinear sampling, `source_regions`, `render`), shared by `bulge`, `polar-inversion`, `spherize`, `tile-reflection`, `twist`, and `waves`. |
| `sdk::gpu` | **Later in step 7:** `PlanBuilder` for `render-plan` passes, the `HostUniforms` struct of section 5.2 as `#[repr(C)]` `Pod`, and `source_load`, the WGSL helper that reads the whole source bound at binding 5. |
| `export_effect!` | Macro that generates the WIT exports from one `EffectPlugin` implementation, reductions included. The type must implement `Default`; the host calls each export on a fresh value of it. |
