# Architecture

The rules that every change follows, whether it is a new tool, command, format, or fix. [AGENTS.md](../AGENTS.md) requires them. How the code reached this shape is recorded in the [architecture improvement plan](architecture-improvement-plan.md).

Each rule has a number for reviews to cite, and says what checks it:

- **Test**: [`architecture.rs`](../crates/openpaintr/tests/architecture.rs) or another test fails when the rule is broken.
- **Compiler**: the code does not build.
- **Review**: nothing automatic. The author checks it, and the [reviewer agent](../.claude/agents/plan-reviewer.md) verifies it.

## Crates

| Crate | Contents | May use from the workspace |
| --- | --- | --- |
| `openpaintr-platform` | What differs between operating systems: user and translation directories, the directories of the system's fonts, physical memory, and how files are created and opened ([roadmap item](roadmap.md#cross-platform--platform-layer-system-fonts-windows-and-macos)) | `sysinfo` on Windows only, for the physical memory (approved by the project owner on December 17, 2026) |
| `openpaintr-core` | Documents, pixels, blending, the PDN and PNG codecs, limits, diagnostics, and math that rounds the same on every system | Nothing |
| `openpaintr-codecs` | Every file format behind one codec interface and registry ([design note](codec-design.md)) | `core` |
| `openpaintr-engine` | The editor and its history, selections, rasterizers, tool sessions, geometry, and files | `core`, `codecs`, `platform` |
| `openpaintr-plugins` | Sandboxed Wasm plugin runtime, package validation/packing, and built-in effects provider | `core`, `engine`, `platform` |
| `openpaintr-cli` | The command line | `core`, `codecs`, `engine`, `plugins` |
| `openpaintr-gui` | The editor window, tools' interaction, shortcuts, translations, clipboard, dialogs, and settings | `core`, `codecs`, `engine`, `platform`, `plugins` |
| `openpaintr` | The program, which starts the interface or the command line | `cli`, `gui` |

## Rules

### Boundaries

| # | Rule | Checked by |
| --- | --- | --- |
| A1 | Dependencies between crates follow the table above. A new crate gets a row there and a rule in the test. | Test |
| A2 | The platform layer, core, codecs, engine, plugins, and command line reach no windowing, widget, rendering, or desktop crate, even indirectly. The engine uses `emath` and `epaint` for math and text layout only. | Test |
| A3 | The platform layer, core, codecs, engine, command line, and program have closed lists of external dependencies. Adding one needs the project owner's approval and an entry in the test. | Test |
| A4 | Dependencies pass the license, advisory, and source checks of [`deny.toml`](../deny.toml). The Credits list matches them, and notices that a license requires are in [`THIRD-PARTY-NOTICES.md`](../THIRD-PARTY-NOTICES.md). | CI (`cargo deny`), Test (list), Review (notices) |
| A5 | `unsafe` code is forbidden. The one exception is in the interface's Wayland clipboard, with its reason and safety comment. | Compiler, Test |
| A6 | Code that depends on the operating system lives in `openpaintr-platform` or in the interface's `platform` module (`openpaintr-gui/src/platform/`), each with one file per system chosen once. Elsewhere, including tests, nothing tests which system runs (`cfg` on `target_os`, `unix`, or `windows`), uses a system's own API (`std::os::unix`, `std::os::windows`), or names a system location (`/proc`, `/usr/share`, XDG or Windows variables, `C:\`); it asks the platform layer, and tests use `openpaintr_platform::testing`. Two exceptions are approved: the line of the program's `main.rs` that makes it a windowed program on Windows, where only a crate root can say so (the command line ships there as the console program `openpaintr-console`), and the line of the program's `build.rs` that embeds the icon only when building for Windows, since a build script runs on the host and must read the target from Cargo. | Test |
| A7 | Pixels are the same on every system. The core, codecs, and engine take trigonometric, exponential, logarithmic, power, and `hypot` functions from `openpaintr_core::math`, computed by `libm`, never from the standard library's methods or `emath`'s vector lengths and angles, which call the system's math library and round some results differently on Linux, Windows, and macOS. | Test |

### Where code goes

| # | Rule | Checked by |
| --- | --- | --- |
| B1 | An operation that reads or changes a document lives in the core or the engine. The interface and the command line call it and never keep a copy of the algorithm. | Review |
| B2 | The core and engine take and return plain data. They know nothing of pointers, keys, widgets, or the active language. The interface turns gestures into engine calls. | Test (A2), Review |
| B3 | One purpose per module. Extend an existing module or add one; do not grow `lib.rs` of the interface or a catch-all file. | Review |
| B4 | Reuse the shared helpers (painting through coverage masks, color tolerance, rasterizers, handle drags, widgets, storage) before writing new ones. | Review |

### Tools and editing

| # | Rule | Checked by |
| --- | --- | --- |
| C1 | Each tool has a `ToolController` that handles its pointer input, overlay, cursor, and options, returned by `tools::controller`. The canvas handles only what tools share. | Compiler (every `Tool` needs a controller), Review |
| C2 | Tool options live in `ToolSettings`; application preferences live in `GlobalSettings`. No loose option fields in `App`. | Review |
| C3 | Content that is adjusted before it is committed is a session: its data and rendering in the engine, its handles in the interface (`SessionHandles`), and a variant of `ActiveSession`. | Compiler, Review |
| C4 | One user action makes one history entry. Every entry accounts for the memory it holds, so that the history budget applies. | Review |
| C5 | Previews render, composite, and upload only what changed (`PreviewState`, dirty regions). They do not copy whole layers on each frame. | Review, benchmark |
| C6 | Previews and committed pixels use the active antialiasing mode and respect the selection's coverage. | Golden tests, Review |
| C7 | The product rules of [AGENTS.md](../AGENTS.md) apply: color tolerance, feather, shortcuts, mouse gestures, and effects as plugins. | Review |

### Text, errors, and files

| # | Rule | Checked by |
| --- | --- | --- |
| D1 | The interface shows text only through translation keys, present in every bundled catalog with the same placeholders. | Test (catalogs), Review (keys used) |
| D2 | The core and engine report errors as `Diagnostic` and name things with keys (`label_key`). Their English text matches the English catalog. | Test, Review |
| D3 | The command line's usage, help, and messages stay in English. | Review |
| D4 | Content from files is untrusted: apply the size limits before allocating, and read with a limit. | Test (whole-file reads), Review |
| D5 | Files appear complete or not at all, through `openpaintr_engine::files` or the interface's `storage`. The command line never overwrites. Codecs read and write streams, never files. | Test |
| D6 | Saved settings keep the user's customizations when their format changes. | Review |
| D7 | A file format is a codec in `openpaintr-codecs`, registered in its registry. Other crates ask the registry and its capabilities, and name a format only where a command is defined by it (`png`, `pdn`, `demo-png`, and the default of `export-layer`). | Review |

### Command line

| # | Rule | Checked by |
| --- | --- | --- |
| E1 | Each command's arguments are one `clap` struct, so that other front ends can describe them. | Review |
| E2 | Each command's output is compared byte for byte with the engine operation that the interface uses. | Test (the list of commands is fixed), Review |

### Verification

| # | Rule | Checked by |
| --- | --- | --- |
| F1 | A risky change to existing behavior (history, preview, rasterization, file contents, tool interaction, parallel code, moving code between crates) first commits golden tests of the current behavior, then changes the code with those tests unchanged. Expected differences are stated and approved. | Review |
| F2 | A change to a performance-critical path records numbers from the benchmark before and after it in the [roadmap](roadmap.md). The benchmark runs only during the sign-off process in [`AGENTS.md`](../AGENTS.md), after the owner approves the change. | Review |
| F3 | New behavior has a test that fails without it. | Review |
| F4 | The commands below pass before a change is offered for sign-off. | CI |

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace
cargo test --locked --no-default-features -p openpaintr -p openpaintr-cli -p openpaintr-codecs -p openpaintr-core
```

Always pass `--workspace`: at the root, Cargo otherwise checks only the program's crate. During active iteration, run targeted crate tests (`cargo test --locked -p <crate> --lib`) for fast feedback, and run the full Rule F4 suite once before requesting sign-off. The benchmark is `cargo test --release --locked -p openpaintr-gui perf_baseline -- --ignored --nocapture`; keep its filter, because other ignored tests rewrite versioned fixtures.

## Recipes

Paths start at `crates/`.

### A new tool

1. **Engine:** the pixel work, in a module of its own, taking plain data and the antialiasing mode. Add its history entry through the `Editor`.
2. **Interface:** a `Tool` variant, its icon and place in the tool rail, and a `ToolController` in `openpaintr-gui/src/tools/`.
3. **Options:** fields in `ToolSettings`, drawn by `options_ui`, with tolerance or feather where the product rules ask for them.
4. **Session**, if the content is adjusted before committing (rule C3).
5. **Shortcuts:** a stable identifier and defaults in `openpaintr-gui/src/shortcuts.rs`, mouse gestures in `mouse_shortcuts.rs`, and [`shortcuts.schema.json`](shortcuts.schema.json).
6. **Text:** keys in every catalog in `translations/`.
7. **Tests:** engine results in both antialiasing modes, and one interaction through the headless driver in `openpaintr-gui/src/tests/`.

### A new image or layer operation

1. A function in the engine (or core) from a document to a result.
2. The menu action calls it and installs the result as one history entry; register its command and translation keys.
3. Offer it on the command line where it makes sense without a window.

### A new file format

1. A module in `openpaintr-codecs/src/` implementing `Codec`, with its `Format` and options, and one line in `Registry::builtin`.
2. Translation keys for its name and options in every catalog in `translations/`.
3. Reference images from another implementation in `tests/fixtures/images/<extension>/` (see [`make_image_fixtures.py`](../scripts/make_image_fixtures.py)), which the codec tests open and damage at random, and tests of its options, losses, limits, and cancellation.
4. A new dependency, if any, approved and added to the architecture test and license policy.

Nothing changes in the interface or command line.

### A new command

1. An arguments struct and a variant in `openpaintr-cli/src/args.rs`.
2. Call the engine; add the function there first if the interface does not have it.
3. Add the command to the tests in `openpaintr-cli/tests/commands.rs`, and document it in the [detailed reference](readme-detailed.md).

### A new setting

Add it to `ToolSettings` or `GlobalSettings`. A saved setting needs a default for files written earlier (rule D6).

## Changing the architecture

A rule that gets in the way is discussed, not worked around. Propose the change to the project owner with its reason. Once approved, update this document and the test in the same commit as the code.
