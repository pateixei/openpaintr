# Plugin Engine — Execution Plan

> **Status** — Revision 2, approved by the project owner on December 3, 2026. The owner accepted the recommendations for decisions D0, D1, and D10 on the same day; the others are answered before the step each names. It plans the phase 5 roadmap item **Shared infrastructure and plugin engine** ([roadmap](roadmap.md#phase-5--plugin-engine-adjustments-effects-catalog-and-extensibility)), whose design is in [plugin-architecture.md](plugin-architecture.md) and [extensibility.md](extensibility.md). The roadmap places it after 5A; this plan can be approved now and started when 5A is signed off.
>
> Revision 2 answers a review of revision 1 that was checked against the code. Its main changes:
> - Each package declares its interface in data, so registering a package compiles nothing.
> - The 1.0 contract is cut down to what the engine can do, and the documents are corrected to match.
> - The GPU work gets a `wgpu` device of its own.
> - The SDK moves out of the workspace.
> - The engine and core preparation becomes a step of its own, before any new dependency.

## 1. Goal

Third parties and OpenPaintR itself ship adjustments and effects as portable packages.
- **Menus.** Installing a package adds entries to the **Adjustments** or **Effects** menu through the operation registry that already holds the native adjustments. The menus and the host do not change.
- **Sandbox.** A package runs sandboxed, the same on Windows, macOS, and Linux, on `x86_64` and `aarch64`.
- **Execution.** A package works on the CPU through WebAssembly, and optionally faster on the GPU through WGSL shaders. The CPU path is the reference.

## 2. Names

The project owner renamed the package and the SDK on December 2, 2026. Step 0 applies the new names to every document, the prototype, and the WIT file before any code uses them.

| What | Before | After |
| --- | --- | --- |
| Package format and file extension | `.rpdn-plugin` | `.openpdnr-plugin` |
| WIT contract | `rustpdn:plugin@1.0.0` | `openpdnr:plugin@1.0.0` |
| SDK crate | `rustpdn-plugin-sdk` | `openpdnr-plugin-sdk` |
| Rust path in plugins | `rustpdn_plugin_sdk::` | `openpdnr_plugin_sdk::` |
| Example manifest `id` | `org.rustpdn.effects.…` | `org.openpaintr.effects.…` |

## 3. Scope

**In scope** (from the roadmap item):
- **Packages:**
  - the portable package and its loader: discovery, validation, and precedence;
  - integrity of the built-in packages.
- **Runtime:**
  - a sandboxed `wasmtime` runtime with `simd128`;
  - limits on memory and time;
  - cancellation of obsolete previews.
- **GPU:** optional WGSL compute passes on `wgpu`, validated by `naga`, with the deterministic CPU path as the fallback.
- **Contract and SDK:**
  - the WIT contract `openpdnr:plugin@1.0.0`, frozen when this item ships;
  - the declarative interface file;
  - the minimal `openpdnr-plugin-sdk`.
- **Operation registry:**
  - A Wasm provider for the registry.
  - Packages of kind `adjustment` or `effect` become menu entries.
  - Operations receive the layer, the selection's `TMask` coverage, declarative parameters, and the seed.
- **Command line:** `plugin check`, `plugin pack`, and `plugin test`.
- **Interface:**
  - Repeat Last Effect (`Ctrl+F`) through the registry;
  - an installed-plugin manager;
  - actionable load and execution errors;
  - access to the extension catalog.

**Out of scope:**
- The official effects: 5B and 5C. This item ships only test packages.
- File codecs as plugins: 5E.
- Signing third-party packages.
- An online store.
- What the 1.0 contract leaves for later (section 4).

## 4. The 1.0 contract

The documents promise more than the engine does today. Freezing 1.0 means choosing what it holds. Everything left out can arrive in a compatible `1.x`, because the interface is data and the contract only grows.

**Pixels:**
- **In 1.0:** `rgba8`: straight alpha, sRGB, four bytes per pixel. It is exactly `openpaintr_core::Pixel`, so nothing is converted on the way in or out.
- **Later:** `rgba32float` and premultiplied or linear formats, each a `1.x` addition with the host doing the conversion.

**Interface:** declared in data, not by a Wasm export.
- **The interface file.** Each entry has a `ui.json` in the package, read without compiling anything. It holds:
  - whether the entry opens a dialog;
  - its parameters and their controls;
  - its label, category, menu order, and default shortcuts.
- **Why.** The registry checks the schema when it registers an entry, and the menu needs to know whether the entry opens a dialog. With the interface in data, a package registers without compiling, and `describe-ui` leaves the WIT contract.
- **Controls in 1.0.**
  - The engine's existing controls: `Float`, `Int`, `Checkbox`, `Choice`, `Color`, and `Seed`, as `schema.rs` defines them.
  - Two new ones: `Angle`, and `CenterOffset`, which is a pair of numbers.
  - Both new controls are added to the engine, the interface, and the command line in step 2.
- **Parameter values.** WIT's `param-value` and the engine's `ParamValue` gain a `pair` variant for `CenterOffset`.
- **Later:** `Radio`, `step`, `unit`, `logarithmic`, `help`, `visible_if`, collapsible sections, `InfoText`, and the dialog's `title`, `width_hint`, and `live_preview_default`.
- **Unknown fields.** The interface file has a `schema_version`. A file that names a field unknown to its version is refused, so a newer package fails clearly on an older OpenPaintR.

**Manifest:** the v1 schema is published as `docs/plugin-manifest.schema.json`, beside the interface file's schema `docs/plugin-ui.schema.json`. It now states:
- **Reductions:** `capabilities.needs_reduction`.
- **Halo:** `capabilities.max_halo_px`, at most `MAX_HALO` (1024). `plan-render` may not return a halo larger than this.
- **Shortcuts:**
  - each entry's shortcut action identifier;
  - its default bindings for the Paint.NET and Adobe profiles, as `DefaultShortcuts` holds them.
- **Menu order:** each entry's `order`, which `OperationDescriptor` gains.
- **Labels:** translation keys, never text with a trailing ellipsis. The interface adds `…` itself when the entry opens a dialog.

**Package translations:**
- `i18n/<language>.json`, one file per bundled language code, each at most 256 KiB.
- English is required.
- Keys are local to the package and resolved through its own catalog.
- A missing translation falls back to the package's English, then to the key.

**WIT, beyond the names:**
- **Removed:** `describe-ui`.
- **GPU passes.** `render-plan` gains `passes: list<gpu-pass>`, each with:
  - `shader-id` and `entry-point`;
  - `workgroups-per-tile: tuple<u32, u32, u32>`;
  - `uniform-bytes`;
  - `reads-previous-pass`.
- **DPI.** `operation-context` gains `dpi-x: f64` and `dpi-y: f64`, as `Document::resolution_dpi` returns them (prototype finding 5).
- **Reductions.**
  - `reduce-tile` and `finish-reduction` stay.
  - The host calls them only when the manifest sets `needs_reduction`.
  - Their result reaches `render-tile`, as today, and the GPU passes, as a read-only buffer.

**GPU bindings** (`@group(0)`, one definition shared by the documents and the SDK):

| Binding | Contents |
| --- | --- |
| 0 | The source tile with its halo: `texture_2d<f32>`, `rgba8unorm`, read with `textureLoad` only. 1.0 has no sampler. |
| 1 | The output: `texture_storage_2d<rgba8unorm, write>`, the tile's size without the halo. |
| 2 | The pass's own uniforms. |
| 3 | `HostUniforms`: <ul><li>the tile's origin and size;</li><li>the halo;</li><li>the document's size;</li><li>the seed;</li><li>the primary and secondary colors;</li><li>the DPI.</li></ul> |
| 4 | The reduction's result as a read-only storage buffer, or one empty word. |

**Halo and borders on the GPU:**
- **Borders.** The host fills the halo with the plan's border mode before uploading, exactly as the CPU host does. Shaders never clamp to the tile.
- **Several passes.** With chained passes, every intermediate texture keeps the full halo. The plan's halo must cover the sum of what the passes read beyond the tile.

## 5. Where the code goes

The engine and the command line must stay free of rendering crates (rule A2), and `wgpu` is one. So the Wasm runtime and the GPU executor live apart:

| Crate | Changes |
| --- | --- |
| `openpaintr-core` | `Diagnostic` gains named arguments, so an error can carry a package identifier and a guest message (rule D2). |
| `openpaintr-engine` | <ul><li>`Operation` and `Reduction` methods receive the `CancelToken`.</li><li>`OperationContext` gains the DPI.</li><li>`OperationDescriptor` gains `order`.</li><li>History labels become owned (prototype finding 6).</li><li>`ParamValue` gains `Pair`; `ControlKind` gains `Angle` and `CenterOffset`.</li><li>`RenderPlan` gains GPU passes, and the host gains a `GpuExecutor` trait.</li><li>`read_capped` and `open_nonblocking` move here from the interface's `storage.rs`, into `openpaintr_engine::files`, so every crate reads outside files with the same limits.</li></ul> |
| `openpaintr-platform` | `UserDirectory::Data`, and the system plugin directory of each system (rule A6). |
| **`openpaintr-plugins`** (new, headless) | <ul><li>Reads packages: a ZIP with size limits, through `openpaintr_engine::files`.</li><li>Validates manifests, interface files, and translations.</li><li>Discovers and ranks packages.</li><li>Runs the `wasmtime` sandbox and provides the Wasm `OperationProvider`.</li><li>Validates WGSL with `naga`, and hands each validated shader's source, entry point, and workgroup size to the executor.</li><li>Keeps the plugins' on/off state and overrides in its own settings file.</li></ul>It depends on `core`, `engine`, and `platform`, and on no windowing, widget, or rendering crate. |
| `openpaintr-gui` | <ul><li>Loads packages in the background and swaps in the new registry.</li><li>Builds the Effects menu from the registry, and looks up package translations.</li><li>Implements `GpuExecutor` on a `wgpu` device of its own.</li><li>Adds the plugin manager, the catalog link, and actions on status bar notices.</li></ul> |
| `openpaintr-cli` | The `plugin check`, `plugin pack`, and `plugin test` commands, and `--plugins <directory>`. Always CPU. |
| `openpaintr`, `openpaintr-cli`, `openpaintr-gui` | A `plugins` feature in each, on by default. The verification build without default features stays without `wasmtime`. |
| **`openpdnr-plugin-sdk`** (new, outside the workspace) | Lives in `sdk/openpdnr-plugin-sdk/` with its own `Cargo.toml` and lock file, outside the workspace (decision D10). `#![no_std]` with `alloc`, built for `wasm32-wasip2`. It depends on no OpenPaintR crate. |

Each new workspace crate gets a row in the [architecture table](architecture.md#crates) and a rule in the architecture test (rule A1). The pixel math check of rule A7 is extended to `openpaintr-plugins`.

## 6. Decisions for the project owner

| # | Decision | Recommendation | Step |
| --- | --- | --- | --- |
| D0 | The spelling `openpdnr`. | **Accepted.** As the owner wrote it. It becomes a file extension and a contract name, so it is confirmed before step 0. | 0 |
| D1 | New external dependencies (rule A3). | <p>**Accepted.** Approve, each pinned.</p><p>**`openpaintr-plugins`:**</p><ul><li>`wasmtime` with `component-model`, `cranelift`, `runtime`, `std`, and `parallel-compilation`;</li><li>`wasmtime-wasi`, used only for the stubs of decision D3;</li><li>`zip`, deflate only, reading only;</li><li>`flate2` with only its pure-Rust backend, the one `png` already uses, because `zip` 9 leaves the backend to the caller and its default would change the bytes of every PNG the program writes (approved by the project owner on December 10, 2026);</li><li>`naga` with `wgsl-in`, the version eframe's `wgpu` uses;</li><li>`serde` and `serde_json`, already in the workspace;</li><li>`semver`;</li><li>`sha2`, for decision D7's check of the built-in list.</li></ul><p>**The SDK:** `wit-bindgen`, `libm`, and `bytemuck`.</p> | 0 |
| D2 | Where GPU passes run. | On a `wgpu` device of its own, from its own instance, created on first use. It is not eframe's device: a shader that hangs or exhausts memory loses only this device, and the window keeps drawing. It works whether the window draws with `wgpu` or `glow`. Every submission runs inside error scopes, and a lost device sends the entry back to the CPU. Needs no feature beyond the defaults, since 1.0 has no float textures and no sampler. | 7 |
| D3 | What a package may import. | <p>Refuse any import outside a fixed list: the WASI interfaces the Rust standard library links on `wasm32-wasip2`. Each is linked to a deterministic stub:</p><ul><li>random bytes come from the operation's seed;</li><li>clocks return zero;</li><li>the environment and arguments are empty;</li><li>standard output and error go to the log, capped;</li><li>file and socket interfaces are refused.</li></ul><p>The list is kept in one place and checked by `plugin check`.</p> | 3 |
| D4 | When modules compile. | In the background, right after the packages register, at low priority and in parallel. An entry chosen before its module is ready waits for it with a progress note. No disk cache: loading a precompiled module is `unsafe` (`Module::deserialize`), which rule A5 forbids. | 3 |
| D5 | Where the test packages come from. | <ul><li>Built from source in `sdk/test-packages/` by a test helper.</li><li>The helper uses a target directory of its own, so it never waits on the workspace's build lock.</li><li>Without the `wasm32-wasip2` target, the tests fail with the `rustup` command to run.</li><li>Built packages are not committed.</li></ul> | 4 |
| D6 | What the **extension catalog** is. | A link from the plugin manager to a page listing known packages. The address is kept in one place, and until a catalog exists it opens the plugin section of the project's documentation. | 8 |
| D7 | Integrity of built-in packages. | Built into the program with `include_bytes!`, so they cannot be swapped on disk. The build script of `openpaintr-plugins` compiles them from `sdk/effects/` on every build, so every build needs the `wasm32-wasip2` target; built packages are not committed. A committed SHA-256 list of their source files, checked by a test, guards against accidental changes (revised by the project owner on December 9, 2026). Packages in the system and user directories are third-party packages: never trusted as built-in. | 3 |
| D8 | Overriding a built-in package with a newer one from the user directory. | Never: a package in any other location with the id of a built-in package is refused, whatever its version. An author who wants a variant publishes it under another id. Decided by the project owner on December 9, 2026, replacing "allowed after confirmation". Overrides between system and user packages keep the consent rule of the plugin manager. | 8 |
| D9 | Limits. | <ul><li>**Engine:** one `wasmtime` `Engine` for the program, with:<ul><li>`cranelift_nan_canonicalization` on;</li><li>relaxed SIMD and threads off.</li></ul></li><li>**Memory:** 256 MiB of linear memory per instance, through `StoreLimits`.</li><li>**Instances:**<ul><li>At most one instance per rendering thread and entry.</li><li>An instance whose memory grew past 64 MiB is dropped after its call.</li><li>An entry's pool is emptied when no session has used it for 30 s.</li></ul></li><li>**Time:**<ul><li>An epoch thread ticks every 10 ms while any call runs, and parks otherwise.</li><li>At each tick, a call stops if its `CancelToken` is set or it has run for 30 s.</li></ul></li><li>The limits are kept in one place and tested.</li></ul> | 3 |
| D10 | The SDK outside the workspace. | <p>**Accepted.** The bindings `wit-bindgen` generates use `unsafe`, and SIMD needs `cfg(target_arch)` and `cfg(target_feature)`. Inside the workspace these break rules A5 and A6. Outside it, the rules stay as they are, and the architecture test gains a check: no workspace crate depends on the SDK.</p><p>A CI job builds the SDK and the test packages. This is an exception to the current rules, so it needs the owner's approval before step 4.</p> | 4 |
| D11 | Where the plugins' settings live. | In the plugins' own `plugins.json` in the configuration directory, written through `openpaintr_engine::files`. `GlobalSettings` stays `Copy`. | 8 |

## 7. Steps

Each step ends with:
- the verification commands passing (rule F4);
- a review against the [checklist](../.claude/agents/plan-reviewer.md);
- the owner's sign-off before the next step starts.

Benchmarks run only during sign-off (rule F2).

A step that adds an external dependency also updates, in the same change:
- the Credits list (`crates/openpaintr-gui/src/credits/packages.tsv`);
- [`THIRD-PARTY-NOTICES.md`](../THIRD-PARTY-NOTICES.md);
- `deny.toml`.

This keeps `the_credits_list_matches_the_dependencies` and `cargo deny` passing at every step (rule A4).

### Step 0 — Names, documents, and contract

- **Renames.** Apply [section 2](#2-names) to:
  - `plugin-architecture.md`, `extensibility.md`, and `roadmap.md` (open items only; completed ones keep their text, with a note);
  - `architecture-improvement-plan.md`, `codec-design.md`, `readme-detailed.md`, `README.md`, and `AGENTS.md`;
  - the prototype's WIT, guest, and host;
  - every link whose anchor changes with a renamed heading, this plan's included. The doc-links test guards this.
- **Documents corrected to the 1.0 contract** of section 4:
  - Build for `wasm32-wasip2`, not `wasm32-unknown-unknown`.
  - `rgba8` pixels only.
  - The interface in `ui.json`.
  - The controls of 1.0, with the rest listed as later.
  - One definition of `HostUniforms` and of the GPU bindings.
  - `needs_reduction` and the shortcut defaults in the manifest.
  - Labels without an ellipsis.
  - An `EffectPlugin` trait with the reduction methods and the reduction's result in `render_tile`.
  - `plugin pack -o`.
  - `plugin test` checking the CPU only.
- **Contract frozen** as in section 4: the WIT file, `docs/plugin-manifest.schema.json`, and `docs/plugin-ui.schema.json`.
- **Decisions D0, D1, and D10** were accepted on December 3, 2026.

*Crates:* none yet; documents and the prototype. *Rules:* A3, D1.

*Acceptance:*
- No document, file, or identifier keeps the old names, except the notes on completed roadmap items.
- The prototype still builds and its tests pass under the new names.
- The WIT file is identical in the documentation and the prototype.
- Every example in the documents uses only what section 4 puts in 1.0.

### Step 1 — Golden tests of what changes

Before any code moves (rule F1), commit golden tests of:
- the registry's entries and order;
- the Adjustments menu as built from the registry;
- the output of every native adjustment through the host, with and without an antialiased selection;
- the history labels, icons, and memory of an applied adjustment;
- Repeat;
- the error messages that `Diagnostic` produces today.

*Crates:* `engine`, `gui`. *Rules:* F1, F3.

*Acceptance:* the goldens pass on the current code and are committed alone.

### Step 2 — Engine, core, and platform preparation

No new dependency. Everything later steps need from the existing crates, behind the step 1 goldens:

- **Cancellation.** `validate`, `plan`, `render_tile`, `reduce_tile`, and `finish` receive the `CancelToken`. Native entries ignore it.
- **Context.** `OperationContext` gains the DPI.
- **Seed:**
  - Each operation dialog draws a random seed when it opens, and **Reseed** changes it.
  - `LastOperation` keeps the seed, so Repeat reproduces the result.
  - The command line takes `--seed`, with a default of 0.
- **Schema:**
  - `ParamValue::Pair`, and `ControlKind::Angle` and `ControlKind::CenterOffset`, in the engine, the schema dialog, and the command line.
  - `OperationDescriptor::order`.
- **History:**
  - Labels become owned.
  - Each entry records its label and its kind when it is made, so its icon and text no longer depend on the live registry (`history_glyph`).
- **Registry:**
  - `Registry` can be rebuilt from its providers and swapped as a new `Arc`.
  - A session that is open keeps the `Arc` of the operation it started with.
  - The interface swaps registries only between frames.
- **Diagnostics:**
  - `Diagnostic` gains named arguments.
  - `i18n::error_message` fills its placeholders.
  - Every catalog stays consistent.
- **Files.** `read_capped` and `open_nonblocking` move to `openpaintr_engine::files`. The interface calls them there.
- **Platform:**
  - `UserDirectory::Data`, which is `$XDG_DATA_HOME/openpaintr` on Linux, its counterparts on Windows and macOS, and `data/` in portable mode.
  - The system plugin directory: `/usr/share/openpaintr/plugins` and `XDG_DATA_DIRS` on Linux, `%ProgramData%\OpenPaintR\plugins` on Windows, and `/Library/Application Support/OpenPaintR/Plugins` on macOS.
- **Notices.** A status bar notice can carry an action, shown as a link.
- **Shortcuts:**
  - The shortcut system can add actions after startup and merge their default bindings.
  - Arriving actions never rewrite `shortcuts.json`.
  - Bindings saved for an action that is absent today are kept.

*Crates:* `core`, `engine`, `platform`, `gui`, `cli`. *Rules:* A6, B1, B2, C3, C4, C5, C6, D2, D6, E1, F1, F3.

*Acceptance:*
- The step 1 goldens pass unchanged, except where the step names the change: the owned labels and the seed.
- Cancelling a preview reaches an entry inside its call, as a unit test shows with a native test entry.
- A registry swapped while a dialog is open leaves that dialog working.
- History entries keep their icon and label after their entry leaves the registry.
- Every new text has a key in all ten catalogs, with the same placeholders.

### Step 3 — The `openpaintr-plugins` crate: packages and sandbox

**Packages:**
- **Reading.** The ZIP archive is read through `openpaintr_engine::files` with limits before anything is allocated (rule D4):
  - total size;
  - file count;
  - the size of each entry;
  - compression ratio.
  
  Paths that escape the archive are refused.
- **Manifest, interface files, and translations** are validated against their schemas, with limits on size and depth.
- **Discovery.**
  - Order: the built-in packages, then the system directory, then the user directory.
  - Precedence and integrity follow decisions D7 and D8.
  - An `OPENPAINTR_PLUGIN_PATH` variable, and the command line's `--plugins`, replace the system and user directories. This keeps tests independent of what a machine has installed.
- **Registration.** Entries register from their interface files alone. Modules compile afterwards (decision D4).

**Sandbox:**
- The engine, imports, limits, and instance pool of decisions D3 and D9.
- An instance that traps is discarded.

**Provider:**
- The provider implements `OperationProvider`. It calls `validate-params`, `plan-render`, `reduce-tile`, `finish-reduction`, and `render-tile`.
- It refuses:
  - a halo above `max_halo_px`;
  - a reduction the manifest did not declare;
  - output of the wrong size.

**Errors:** every load and execution error is an `io::Error` carrying a `Diagnostic`. The diagnostic has a translation key and, as arguments, the package's `id` and the guest's message (rule D2).

**Architecture:**
- The new crate's rule in the architecture test.
- Rule A7's check covers it.

*Crates:* `plugins` (new), `engine`, `platform`, `openpaintr` (architecture test). *Rules:* A1, A2, A3, A4, A5, A6, A7, B1, B2, B3, C4, D2, D4, F3.

*Acceptance:*
- **Parity.** A package of the prototype's Invert Colors registers as an ordinary entry. It produces the same pixels as the native entry, with and without an antialiased selection.
- **Misbehaving packages:**
  - A test package that loops forever is interrupted within the limit, and the editor keeps running.
  - The same holds for one that allocates past the limit and for one that traps.
  - A cancelled preview stops its call within one tick.
- **Refused packages:**
  - Malformed, oversized, path-escaping, and colliding packages are refused, each with its own diagnostic key. The other packages still load.
  - A package that imports outside decision D3 is refused.
  - A package that reads the clock or random bytes gets the stubs' deterministic values.
- **Built-ins.** A built-in package whose bytes differ from the list fails its test.
- **Registration cost.** Registering a package compiles no module.

### Step 4 — `openpdnr-plugin-sdk` and the test packages

- **SDK modules,** as in section 8 of [plugin-architecture.md](plugin-architecture.md):
  - `meta`, `ui`, `params`, `tile`, and `simd`;
  - `math`, on `libm`, following rule A7;
  - an export macro that generates the WIT exports from one `EffectPlugin` trait, reductions included.
  - `gpu` arrives with step 7.
- **Interface files.** The SDK writes the `ui.json` file from the same builder authors use, so the two cannot disagree.
- **Test packages,** in `sdk/test-packages/`:
  - Invert Colors, for parity with the native entry;
  - a box blur with a halo, for borders and halos;
  - a histogram reduction, for `reduce-tile` with coverage;
  - a seeded noise, for determinism;
  - the misbehaving packages of step 3.
- **The [extensibility guide](extensibility.md)** builds as written. A test compiles its CPU examples; the GPU example is compiled in step 7.
- **CI:**
  - Both toolchains install `wasm32-wasip2`.
  - A job builds the SDK and the test packages.
  - The architecture test checks that no workspace crate depends on the SDK.

*Crates:* `openpdnr-plugin-sdk` (new), `plugins` (tests), `openpaintr` (architecture test). *Rules:* A1, A3, A4, A5 and A6 (as decision D10 settles), A7, F3.

*Acceptance:*
- Each test package builds for `wasm32-wasip2` from the SDK alone, and passes its parity or determinism test.
- The seeded noise gives the same pixels on Linux, Windows, and macOS, on `x86_64` and `aarch64`.

### Step 5 — Command line

- **`openpaintr plugin check <package or directory>`.** Validates:
  - the manifest, the interface files, and the translations;
  - the WIT exports and the imports;
  - the WGSL shaders.
  
  It reports each problem with its location.
- **`openpaintr plugin pack <directory> [-o <file>]`.** Builds and checks a package.
  - The default name is `<id>-<version>.openpdnr-plugin`.
  - It refuses to replace an existing file unless given `--force`.
  - It writes atomically through `openpaintr_engine::files`.
- **`openpaintr plugin test <package> [--image <file>] [--seed <n>]`.**
  - Runs every entry at its default parameters on the CPU, with no selection and with an antialiased one.
  - Uses a built-in image or the given file.
  - Reports determinism and the time per tile.
- **`--plugins <directory>`.** Lets `apply` and `operations` run plugin entries, in place of the system and user directories. `operations` gets an argument struct of its own.

*Crates:* `cli`, `plugins`. *Rules:* B1, D3, D5, E1, E2.

*Acceptance:*
- Each command's arguments are one `clap` struct.
- Running an entry from the command line, with the same seed, gives byte for byte the pixels the interface commits.
- `check` refuses each misbehaving test package with a message that names the problem.
- Without the `plugins` feature, the `plugin` commands are absent and the build has no `wasmtime`.

### Step 6 — The interface: menus, dialogs, Repeat, and errors

**Menus:**
- **Loading.** Packages load in the background, so the window opens without waiting. When they are registered, the new registry is swapped in between frames.
- **Effects** has category submenus in Paint.NET 5.2's order:
  1. Artistic
  2. Blurs
  3. Color
  4. Distort
  5. Noise
  6. Object
  7. Photo
  8. Render
  9. Stylize
  
  The nine category keys are added to all ten catalogs. A category outside the nine is shown after them, sorted by its translated name, with the package's own translation.
- **Order and Adjustments.** Within a submenu, entries follow `order`, then their label. **Adjustments** lists plugin entries after a separator.
- **Shortcuts.** Shortcut actions from the interface files join the shortcut system with their profile defaults (step 2). `docs/shortcuts.schema.json` gains a pattern for package actions.

**Dialogs:**
- **Translations.** Labels come from the package's translations through a second, per-package lookup in `i18n`.
- **Host behaviour.** The asynchronous preview, its cancellation, and one history entry per OK come from the existing host (rules C3, C4, C5, C6).

**Repeat Last Effect:** `Ctrl+F` (Paint.NET) or `Ctrl+Alt+F` (Adobe), already registered as `effects.repeat`, repeats plugin entries with the same parameters and seed.

**Errors:**
- **Load errors.** A package that fails to load is reported once in the status bar. The plugin manager's link joins the notice in step 8.
- **Run errors.** An error while an entry runs shows in its dialog, and the document is left unchanged.

*Crates:* `gui`. *Rules:* B1, B4, C3–C7, D1, D2, D6, F1, F3.

*Acceptance:*
- **Preview and history.** An installed test effect appears under its category and previews asynchronously. Cancel leaves the document unchanged, and OK makes one history entry with its memory accounted for.
- **Repeat.** `Ctrl+F` repeats it with the same parameters and seed.
- **Shortcuts.** A package's shortcut action can be rebound. The binding survives a restart and a restart without the package.
- **Failures.** A failing package does not stop the others or the editor.
- **Labels.** No label shows a doubled ellipsis.
- **Translations.** Every new text has a key in all ten catalogs, with the same placeholders.

### Step 7 — GPU passes

- **Engine.** Runs a plan's passes through `GpuExecutor` when:
  - one is present;
  - the entry declares `gpu_wgsl`;
  - Preferences allows it.
  
  Otherwise it renders on the CPU.
- **Interface.** Implements the executor on its own device (decision D2), on a thread of its own, outside the Rayon pool:
  - the bindings and halo handling of section 4;
  - the tiles of one request uploaded, dispatched, and read back in batches, one command encoder per batch, not one submission per tile;
  - error scopes around every submission.
- **Fallback.** A shader that fails to compile, an error scope that reports, or a lost device makes that entry fall back to the CPU for the session. This is recorded in the log and reported once.
- **Preferences** → Performance gains **Use the GPU for effects**. It is on by default and kept in `GlobalSettings`.
- **Whole source.** For an entry that declares `source_regions`, the executor binds the whole source to `@group(0) @binding(5)`, and a 1 × 1 transparent texture otherwise ([contract changes, section 3.4](plugin-contract-changes-design.md#34-gpu-readiness)). A document larger than the device's largest texture renders on the CPU.
- **Validation.** `naga` checks that a shader declares binding 5 only as the contract defines it.
- **SDK.** `openpdnr-plugin-sdk` gains `gpu::PlanBuilder`, and in its `gpu` module the declaration of binding 5 and `source_load`, which applies the border mode as the CPU path does.
  - The box-blur test package gains a two-pass WGSL path.
  - The far-mirror test package gains a WGSL path that reads through `source_load`.
  - The guide's GPU example compiles.

*Crates:* `engine`, `gui`, `plugins` (WGSL validation), `openpdnr-plugin-sdk`. *Rules:* A2, C5, C6, D2, D6, F1, F3.

*Acceptance:*
- **Parity.** The GPU result of the box blur stays within a stated tolerance of the CPU result, with and without a selection, and shows no seams between tiles. So does the far-mirror test package, through binding 5.
- **Large documents.** A document larger than the device's largest texture renders an entry with `source_regions` on the CPU, with no error.
- **No adapter.** Without an adapter (headless CI, the test driver, or the setting off), the same entry renders on the CPU with no error.
- **Broken shader.** A broken shader falls back as described.
- **Device loss.** A shader that hangs loses only the plugin device, and the window keeps drawing. This is checked by hand on the test machines.

### Step 8 — Plugin manager and catalog

- **The list.** A **Plugins** section in Preferences lists every package with:
  - name, version, author, and license;
  - source: built-in, system, or user;
  - state, and the reason for any refusal.
- **Actions:**
  - **Install from file** checks a package, then copies it atomically into the user directory.
  - **Remove** deletes a package, user packages only.
  - **Turn on or off.**
  - **Allow override** lets a newer user package replace a system package with the same id; built-in packages cannot be overridden (decision D8).
  
  The states are kept in `plugins.json` (decision D11).
- **When changes apply.** Every change rebuilds and swaps the registry at once.
  - An open dialog keeps its operation until it closes.
  - Changes wait while a commit is running.
- **Notices.** The status bar notice of a failed load links to this section.
- **Catalog.** A link opens the extension catalog (decision D6).

*Crates:* `gui`, `plugins`. *Rules:* B1, C2, D1, D5, D6, F3.

*Acceptance:*
- Installing, turning off, and removing a test package each change the Effects menu at once.
- Doing so while a dialog of that package is open leaves the dialog working until it closes.
- A refused package shows its reason.
- Settings written before this step keep working (rule D6).

### Step 9 — Documentation and freeze

- **Documents.** [plugin-architecture.md](plugin-architecture.md) and [extensibility.md](extensibility.md) describe what shipped, and the SDK gets a README. The roadmap records the result.
- **Contract.** `openpdnr:plugin@1.0.0` and the two schemas are declared frozen. Any later change is `1.x` and must stay compatible.
- **Memory limit.** Before the freeze, decide with the project owner whether 256 MiB of linear memory per instance (decision D9) is enough, or must grow. Measure it against what the effects need: a strip of a very wide document with a large halo, declared source regions at the budget, and the carry between strips. The owner asked for this review on December 9, 2026.

*Acceptance:* a developer following only the extensibility guide builds, checks, packs, tests, and installs a working effect.

## 8. Acceptance criteria of the item

- **Tests:** every step's acceptance criteria pass, on Linux in CI and on the macOS and Windows test machines for steps 3, 6, and 7.
- **Portability:** the same test package file runs unchanged on Linux, Windows, and macOS, on `x86_64` and `aarch64`, and gives identical CPU pixels everywhere.
- **Isolation:** no package can:
  - read or write files, or reach the network;
  - see the clock or real random bytes;
  - run unbounded or exhaust memory;
  - stop the editor or its window.
- **Registry:** an effect added as a package needs no change to the menus, the host, or the command line.
- **Benchmarks** during sign-off (rule F2):
  - **Startup:** with 0, 10, and 50 installed packages.
  - **Compilation:** time to compile one package, and to compile all 50 in the background.
  - **Previews:** latency for the box blur on the CPU and on the GPU, on the large document.
  - **Overhead:** cost per tile against the prototype's numbers.
  - **Memory:** resident memory with the instance pools full and after they are emptied.
  - **Binary:** the program's size with and without the `plugins` feature.
- **Architecture:** the architecture test, `deny.toml`, and the translation checks pass with the new crates.

## 9. Risks

- **Size and build time.** `wasmtime` with Cranelift adds several megabytes to the program and minutes to a clean build. The `plugins` feature keeps the build without default features lean, and the size is measured at sign-off.
- **Compilation time.** Many packages compile in the background, but a user who opens an effect at once waits for its module. Measured at sign-off. If it is too slow, a safe cache needs a `wasmtime` API that loads without `unsafe`, or an owner-approved exception.
- **GPU differences.** GPU results are not bit-exact across vendors. The CPU path stays the reference, and GPU parity is checked against a tolerance, never by hash.
- **A second GPU device.** It costs memory and start-up time on first use, and some drivers handle two devices poorly. It is checked on the Surface and the macOS VM before step 7 is signed off.
- **`wasmtime` releases.** A new major release comes about once a month. Pin one, and upgrade it deliberately with the step 3 tests as the guard.
- **WASI drift.** The Rust standard library's WASI imports may change between Rust versions. Decision D3's list is kept in one place, checked by `plugin check`, and tested with both CI toolchains.
- **A smaller 1.0.** Authors porting Paint.NET effects may miss float pixels or the richer controls. Each is a compatible `1.x` addition, ordered by what 5B and 5C need.

## 10. Order and size

| Step | Size | Depends on |
| --- | --- | --- |
| 0 — Names, documents, contract | M | — |
| 1 — Goldens | S | 0 |
| 2 — Engine, core, and platform preparation | L | 1 |
| 3 — Packages and sandbox | L | 2 |
| 4 — SDK and test packages | M | 3 |
| 5 — Command line | M | 4 |
| 6 — Interface | L | 4 |
| 7 — GPU passes | L | 6 |
| 8 — Plugin manager and catalog | M | 6 |
| 9 — Documentation and freeze | S | 5, 7, 8 |

Steps 5 and 6 can run in parallel after step 4, and step 8 in parallel with step 7.
