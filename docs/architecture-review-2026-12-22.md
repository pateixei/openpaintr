# Architecture Review — December 22, 2026

**Status:** recommendations only. No code, test, setting, or existing document was changed. Nothing here is part of the [roadmap](roadmap.md) until the project owner approves it there.

**Reviewed:** commit `30857d6` (`main`), OpenPaintR 0.6.0-alpha. Line numbers refer to that commit.

**Measured against:** [`AGENTS.md`](../AGENTS.md) and the rules in [architecture.md](architecture.md), cited by number (A1–F4). Section 8 covers the principles that stand in the way of an improvement and proposes replacements.

## 1. Summary

The architecture is sound. Crate boundaries are enforced by a test, the core knows nothing of the interface, files from outside are size-limited, and plugins run in a strict sandbox. The problems are concentrated at the edges: the newest platform code, the checks around it, and the plugin effects.

Five things matter most:

1. **`main` does not pass its own checks.** CI failed on the last six pushes. The failure stops the Windows and plugin jobs before their tests, so those tests currently run nowhere in CI (P1).
2. **Printing cannot work on Windows or macOS as packaged.** Both need a helper program that no script builds or ships, and the Windows helper's source appears not to compile. The roadmap marks printing as signed off (P2).
3. **macOS is not checked on `main`.** Its only CI jobs run on other branches, and the last ones failed or were cancelled (P3).
4. **Opening and saving block the window.** Large files freeze the interface and cannot be cancelled (F1).
5. **The effects repeat each other.** About 19% of the SDK's 12-line blocks occur more than once, compared with 1.7% in the main crates (R1).

No critical security flaw was found. The main security items are a missing limit on plugin compilation, a Windows plugin folder that ordinary users may be able to write to, unsigned releases, and no coverage-guided fuzzing (section 5).

**Recommended first step:** make `main` green, then fix or withdraw printing on Windows and macOS. Everything else is safer once CI reports the truth.

## 2. Method and limits

### What was run

| Check | Result |
| --- | --- |
| `cargo fmt --all --check` | Pass |
| Clippy, whole workspace, Linux, `-D warnings` | Pass |
| Tests, workspace without `openpaintr-plugins` | 715 passed, 0 failed, 6 ignored |
| Tests, `openpaintr-plugins` | 203 passed, 0 failed, 1 ignored |
| Tests without default features (the four crates in rule F4) | 206 passed, 0 failed |
| Clippy for `x86_64-pc-windows-gnu`, `gui` and `platform`, run from Linux | **Fail**: three dead-code errors, the same as in CI |
| Clippy for `sdk/effects/halftone` | **Fail**: one needless borrow, the same as in CI |
| Clippy for `aarch64-apple-darwin`, run from Linux | Not possible here: `wasmtime` needs Apple's C compiler |

The first full test run stopped when the disk filled up and produced no result. The counts above come from a second run without debug information (see M5).

### What was not checked

- Nothing was run on Windows or macOS. Statements about their behavior come from reading the code and are marked **by reading**.
- The print helpers were not compiled; neither .NET nor Swift is available here.
- `cargo deny` was not run locally. Its CI job passes.
- No benchmark was run, as rule F2 requires. Performance findings describe structure, not measured times.

### Severity and size

**High:** broken for users, or hides breakage. **Medium:** a real risk or a recurring cost. **Low:** worth fixing when the code is next touched. Sizes follow the [improvement plan](architecture-improvement-plan.md): **S** under a day, **M** one to three days, **L** one to two weeks.

## 3. What works well and should be kept

- **Boundaries hold.** Closed dependency lists and the [architecture test](../crates/openpaintr/tests/architecture.rs) enforce rules A1, A2, A3, and A6.
- **Shipped code is disciplined.** Outside tests, there are no `panic!` calls and no TODO comments. The only `unsafe` code is the approved exception in the Wayland clipboard.
- **Untrusted input is limited.** Image side, pixel count, and file size are capped before allocation, and damaged-file tests mutate every codec's samples.
- **The plugin sandbox denies by default.** It gives plugins no files, network, or real clock, and limits memory and time. Packages are checked for size, compression ratio, links, and paths.
- **CI is hardened.** Actions are pinned by commit, tokens are read-only, and `cargo deny` runs on each push.
- **History and layers scale.** Layers are shared and copied on write, and history respects a memory budget.
- **Most of the November improvement plan is delivered.** Asynchronous I/O (item 6.3) is the main item left.

### Size

| Crate | Source lines | Test lines |
| --- | ---: | ---: |
| `openpaintr-platform` | 874 | 687 |
| `openpaintr-core` | 5,637 | 2,479 |
| `openpaintr-codecs` | 5,251 | 2,218 |
| `openpaintr-engine` | 18,441 | 3,412 |
| `openpaintr-plugins` | 3,237 | 16,735 |
| `openpaintr-cli` | 1,354 | 1,765 |
| `openpaintr-gui` | 27,631 | 13,940 |
| `openpaintr` | 291 | 1,279 |
| `sdk/` (outside the workspace) | 19,568 | included |

## 4. Issue list

| ID | Severity | Issue | Size | Rules |
| --- | --- | --- | --- | --- |
| [P1](#p1-main-fails-its-own-checks) | High | `main` fails its own checks | S | F4 |
| [P2](#p2-printing-cannot-work-on-windows-or-macos) | High | Printing cannot work on Windows or macOS | M | A5, B1, F3 |
| [P3](#p3-macos-is-not-checked-on-main) | High | macOS is not checked on `main` | S–M | F4 |
| [F1](#f1-opening-and-saving-block-the-window) | High | Opening and saving block the window | M–L | D4, D5, F1 |
| [S1](#s1-plugin-compilation-has-no-limit) | Medium | Plugin compilation has no limit | M | D4 |
| [S2](#s2-the-shared-plugin-folder-on-windows) | Medium | The shared plugin folder on Windows may be writable by any user | S | A6 |
| [S3](#s3-releases-cannot-be-verified) | Medium | Releases cannot be verified, and the Windows build is one CI never tests | M | A4 |
| [S4](#s4-no-coverage-guided-fuzzing) | Medium | No coverage-guided fuzzing | M | D4 |
| [S5](#s5-saving-through-a-symbolic-link) | Medium | Saving through a symbolic link replaces the link | S | D5 |
| [C1](#c1-the-system-language-is-missed-on-windows-and-macos) | Medium | The system language is missed on Windows and macOS | S | A3, A6 |
| [C2](#c2-file-types-differ-between-packages) | Medium | File types differ between packages | S | D7 |
| [R1](#r1-effects-repeat-the-same-helpers) | Medium | Effects repeat the same helpers | L | B4 |
| [R2](#r2-background-tasks-are-written-by-hand-each-time) | Medium | Background tasks are written by hand each time | M | B4 |
| [M1](#m1-app-and-a-few-functions-carry-too-much) | Medium | `App` and a few functions carry too much | L | B3 |
| [M2](#m2-the-required-commands-differ-by-place) | Medium | The required commands differ by place | S | F4 |
| [M3](#m3-main-can-be-pushed-while-red) | Medium | `main` can be pushed while red | S | F4 |
| [M5](#m5-builds-use-too-much-disk-and-time) | Medium | Builds use too much disk and time | M | — |
| [F2](#f2-plugins-are-compiled-again-in-every-session) | Low | Plugins are compiled again in every session | M | A3 |
| [F3](#f3-clipboard-and-print-preparation-run-on-the-window-thread) | Low | Clipboard and print preparation run on the window thread | M | C5 |
| [R3](#r3-platform-files-are-copies-of-each-other) | Low | Platform files are copies of each other | S | A6, B4 |
| [R4](#r4-tool-defaults-mirror-tool-settings-by-hand) | Low | Tool defaults mirror tool settings by hand | M | C2, D6 |
| [S6](#s6-smaller-hardening-items) | Low | Smaller hardening items | S | A3, D5 |
| [C3](#c3-smaller-platform-gaps) | Low | Smaller platform gaps | S–M | A6 |
| [M4](#m4-documents-that-no-longer-match) | Low | Documents that no longer match | S | — |

## 5. Security

The threat model used here: a person opens an image or installs a plugin from a stranger, or downloads a release.

### S1. Plugin compilation has no limit

**Evidence.** Running a plugin is limited by time and memory, but compiling it is not. [`runtime.rs`](../crates/openpaintr-plugins/src/runtime.rs) calls `Component::new` at lines 212 and 537 with no deadline or cancellation. A module may be up to 16 MiB. The epoch limit applies only once code is running.

**Risk.** A hostile or badly built module can occupy a worker thread and memory for a long time. Cancelling does not stop it. The window itself should stay responsive.

**Recommendation.** Set a lower size limit for the module than for the package's other files. Stop waiting after a deadline, report the plugin as failed, and never start a second compilation of the same module. A thread cannot be stopped safely from outside, so full containment needs compilation in a child process. Consider that before the plugin catalog opens to strangers.

### S2. The shared plugin folder on Windows

**Evidence.** `system_plugin_dirs` in [`windows.rs`](../crates/openpaintr-platform/src/windows.rs) (line 60) reads `%ProgramData%\OpenPaintR\plugins`. The [installer](../packaging/windows/openpaintr.wxs) does not create it. By default, Windows lets ordinary users create folders in `%ProgramData%`. *By reading; not tested on Windows.*

**Risk.** One user of a shared computer can place a plugin that loads for everyone. The sandbox limits the damage to what a plugin may do, and built-in effects cannot be replaced.

**Recommendation.** Have the installer create the folder so that only administrators can write to it, or read shared plugins from the installation folder. Also ignore the folder when its owner is not an administrator, for installations made from the zip file.

### S3. Releases cannot be verified

**Evidence.** [`release.sh`](../scripts/release.sh) builds releases on a personal computer.

- Nothing is signed, except for an ad hoc signature on macOS that identifies nobody.
- `SHA256SUMS` sits beside the files it covers, so whoever can replace one can replace both.
- The Linux build image is named by tag, not by digest.
- The Windows zip is built for `x86_64-pc-windows-gnu`. CI tests the MSVC build, so **the published Windows program is one that CI never tests**.
- The script contains a personal default address for the macOS computer.

**Recommendation.** Build releases in GitHub Actions from a tag, with build attestations, which need no paid certificate. Publish the MSVC build that CI tests. Pin the image by digest and make the macOS address a required argument. Paid signing certificates for Windows and macOS remain the owner's decision.

### S4. No coverage-guided fuzzing

**Evidence.** The [damaged-file tests](../crates/openpaintr-codecs/tests/damaged.rs) apply fixed random changes to known samples. That finds shallow faults but does not learn which inputs reach new code. The repository has no fuzz targets.

**Recommendation.** Add fuzz targets outside the workspace for each codec, PDN, ICC profiles, and the plugin manifest and archive. Run them on a schedule, not on each push. Add every failing input to the damaged-file tests.

### S5. Saving through a symbolic link

**Evidence.** Reproduced with the real program. With `link.bin` pointing to `real.bin` (mode `640`), `openpaintr plugin pack … --output link.bin --force` gave:

```text
-rwxrwxr-x link.bin      (a regular file; it was a link)
-rw-r----- real.bin      (still the old contents)
```

`atomic_write_user_file` in [`files.rs`](../crates/openpaintr-engine/src/files.rs) (line 172) reads the link's own permissions and then replaces the link. The interface saves images through the same function.

**Risk.** Someone who keeps an image behind a link loses the link without notice. The real file keeps its old contents, and the new file is executable and may be readable by more people than the original.

**Recommendation.** Follow the link first, then write beside the real file with its permissions. Decide what happens for a broken link. Also synchronize the containing folder after the rename, so that a power failure cannot undo a save that was reported as done. Section 8 proposes the matching text for rule D5.

### S6. Smaller hardening items

- **The macOS print helper is searched for in `PATH`** ([`macos.rs`](../crates/openpaintr-gui/src/platform/macos.rs), line 28). Any program with that name would be run. Accept it only from inside the application bundle.
- **`openpaintr-core` links a large platform library.** It depends on `jflib-plat` and `jflib-rt` only to satisfy the codec library's linker; see `rt::test_main!()` in [`pdn_io.rs`](../crates/openpaintr-core/src/pdn_io.rs), line 18. `jflib-plat` is about 113,000 lines with more than 3,000 uses of `unsafe`, including desktop code that rule A2 means to keep out of the core. Ask upstream for a build without it. Until then, record it as a known exception in [architecture.md](architecture.md).
- **Dependabot security updates are off** in the repository settings. Turning them on costs nothing.

## 6. Correctness, compatibility, and performance

### P1. `main` fails its own checks

**Evidence.** The last successful CI run on `main` was on December 20 (`45b7a15`). All six since then failed. There are two causes:

- **Windows, both architectures:** Clippy reports unused code in [`printing.rs`](../crates/openpaintr-gui/src/printing.rs) (lines 49 and 226) and [`storage.rs`](../crates/openpaintr-gui/src/storage.rs) (line 168).
- **Plugin SDK:** Clippy reports a needless borrow in [`halftone`](../sdk/effects/halftone/src/lib.rs) (line 766).

Clippy runs before the tests in both jobs, so the Windows tests and the plugin tests have not run in CI since then.

**Recommendation.** The unmerged branch `fix/windows-ci-clippy` (`47c4f05`) addresses all of them. Its halftone fix is right. For printing and storage it adds `allow(dead_code)`, which turns CI green but adds to the five such lines already hiding per-system code. Merging it first is reasonable. Then move each system's print format into its own platform file, so that unused code does not exist, and remove the `allow` lines.

Run the tests even when Clippy fails (`if: ${{ !cancelled() }}`), so that one lint cannot hide them.

### P2. Printing cannot work on Windows or macOS

**Evidence.**

- Both systems start `openpaintr-print-helper`. No script, workflow, or installer builds or includes it. Only the helper's sources, its [README](../packaging/README-print-helpers.md), and the two platform files mention it. Without it, printing always reports an error.
- The Windows helper appears not to compile (*by reading*). [`Program.cs`](../packaging/windows/print-helper/Program.cs) uses `PrintDocument` without importing `System.Drawing.Printing` (line 64), and passes `double` values where `RectangleF` takes `float` (line 97).
- The Windows helper also needs the .NET 8 desktop runtime, which many computers do not have.
- The helper calculates the page layout again in C#, duplicating the Rust layout (rule B1).
- On every system, `poll_print_job` ([`printing.rs`](../crates/openpaintr-gui/src/printing.rs), line 338) ignores a print thread that has died. The job never ends, so **printing stays blocked until the program restarts**. The other background tasks handle this case.

The roadmap records printing as signed off on December 21, 2026, for all three systems. The released 0.6.0-alpha predates it, so no published version is affected.

**Recommendation.** Fix the blocked job now, with a test. For Windows and macOS, choose one:

1. **Preferred:** call the system's print interface from Rust through a small approved exception to rule A5 (section 8), with no helper to ship.
2. Build, sign, and ship both helpers in the installer and the application bundle, and check them in CI. The Windows helper should receive a finished page.
3. Until either is ready, hide Print on those systems and reopen the roadmap item for them.

### P3. macOS is not checked on `main`

**Evidence.** [`ci.yml`](../.github/workflows/ci.yml) has Linux and Windows jobs only. macOS runs only in [`preview-builds.yml`](../.github/workflows/preview-builds.yml), which ignores `main`. Its last run (December 18) failed on Apple silicon and was cancelled on Intel at 45 minutes. macOS printing reached `main` on December 22 without any macOS run.

**Recommendation.** Add an Apple silicon job to `ci.yml` and to `CI passed`: Clippy and tests, with the same cache as the other jobs. Run Intel on a schedule and before a release. The open **macOS** roadmap item already asks for this; do it before that item's other work.

### Compatibility by system

| Area | Linux | Windows | macOS |
| --- | --- | --- | --- |
| Checked in CI on `main` | Yes, passes | Yes, **fails** (P1) | **No** (P3) |
| Tests in CI today | Run | Not reached | None |
| Printing | Through the desktop's dialog | **Helper missing** (P2) | **Helper missing** (P2) |
| Language on first start | Detected | Usually English (C1) | Usually English from Finder (C1) |
| Paste a copied image file | Yes | No (C3) | No (C3) |
| Automatic history budget | From memory | From memory | Fixed 1 GiB (C3) |
| File types offered | All formats | 9 extensions (C2) | None (C2) |
| Shortcut key | Ctrl | Ctrl | Ctrl shown; Command pending on the roadmap |
| Release package | `.deb`, `.rpm`, `x86_64` only | Zip, `x86_64`; installer not published | Universal `.dmg`, unsigned |

### C1. The system language is missed on Windows and macOS

**Evidence.** `system_locale` in [`sys/windows.rs`](../crates/openpaintr-platform/src/sys/windows.rs) (line 30) and [`sys/macos.rs`](../crates/openpaintr-platform/src/sys/macos.rs) (line 26) reads only `LC_ALL`, `LC_MESSAGES`, and `LANG`. Windows does not normally set these, nor does macOS for programs opened from Finder. The program then starts in English, whatever the system's language. *By reading.*

**Recommendation.** Ask the system. A small crate such as `sys-locale` does this through a safe interface; it needs approval under rule A3. Keep the variables as an override.

### C2. File types differ between packages

**Evidence.** The formats are listed by hand in several places, and the lists disagree with the codecs:

- The [Windows installer](../packaging/windows/openpaintr.wxs) lists nine extensions, twice. It lacks `.webp`, `.dds`, `.jxl`, and `.jxr`, and variants such as `.jfif` and `.dib`.
- The macOS bundle declares none.
- The [Linux desktop file](../packaging/openpaintr.desktop) covers every format.

**Recommendation.** Rule D7 already makes the codec registry the source. Add a test that compares each package's list with it, or generate the lists from it.

### C3. Smaller platform gaps

- **Pasting an image file** works only on Linux, though the clipboard crate can list files on all three systems. Move the Linux code to a shared place.
- **History budget on macOS:** `physical_memory` returns nothing, so the automatic budget is always 1 GiB. The roadmap covers this; the approval of `sysinfo` would need to include macOS.
- **Minimum macOS version:** the bundle says 11.0, while the roadmap and the print helper say 13. Align them and set the same value when building.
- **ARM:** Windows on ARM is tested in CI but not published. Linux on ARM is neither.

### F1. Opening and saving block the window

**Evidence.** In [`file_actions.rs`](../crates/openpaintr-gui/src/file_actions.rs), opening (line 508), importing a file as a layer (line 552), and saving (line 617) decode or encode on the window's thread. `encode` creates its own cancellation token that nothing can trigger. The save dialog does the same when the user confirms before the size estimate is ready ([`save_dialog.rs`](../crates/openpaintr-gui/src/dialogs/save_dialog.rs), line 514). With files up to 256 MiB and images up to 64 million pixels, the window can stop responding long enough for the system to offer to close it, with unsaved work in the other tabs.

**Recommendation.** Resume item 6.3 of the [improvement plan](architecture-improvement-plan.md). The owner deferred it until the additional formats, which have since arrived. Most parts exist: layers are cheap to snapshot, codecs accept a cancellation token, and the size estimate already runs in the background. Add progress and Cancel, keep one save per tab at a time, mark the tab saved only if the document has not changed since the snapshot, and wait for a running save on exit. Cover each case with a test first (rule F1).

### F2. Plugins are compiled again in every session

**Evidence.** Each effect is compiled on first use and kept only in memory, so the first use of each effect in each session pays for it.

**Recommendation.** Measure first, at a sign-off. If it is noticeable, keep compiled effects in the user's cache folder, keyed by module contents, `wasmtime` version, and processor. Compiled code must be treated as trusted: the cache must be writable only by the user and never read from a package.

### F3. Clipboard and print preparation run on the window thread

**Evidence.** Copy and paste compare whole images pixel by pixel ([`clipboard.rs`](../crates/openpaintr-gui/src/clipboard.rs), lines 133–164). Printing flattens and converts the whole document before its thread starts.

**Recommendation.** Compare sizes and a stored hash before pixels. Send printing a document snapshot and do the conversion in its thread. Both follow easily from R2.

## 7. Organization, redundancy, and maintainability

### R1. Effects repeat the same helpers

**Evidence.** 38 effects each carry their own helpers, although they share an SDK:

| Helper | Copies |
| --- | ---: |
| `json_object_keys` (test) | 36 |
| `linear_to_srgb_u8` | 14, two of them private to the SDK |
| sRGB-to-linear table | 13, under several names |
| `halo` | 6 |
| `kernel` | 5 |
| `half_widths` | 3 |
| `Histogram` | 2 |

Some pairs share larger parts, such as Median Blur and Outline, or Pixelate and Straighten. The effects' tests in `crates/openpaintr-plugins/tests/` repeat their setup in the same way (`params` 25 times, `map_params` and `context` 15 times each).

**Risk.** A correction to color conversion must be made in 14 places. A missed one makes an effect differ slightly from Paint.NET, and only that effect's reference would show it.

**Recommendation.** Add `color`, `kernel`, `sample`, and `histogram` modules to the SDK, and a `testing` module for the shared test helpers. They are ordinary Rust code and do not change the plugin contract. Move one helper at a time; every reference image must stay byte-identical (rule F1).

### R2. Background tasks are written by hand each time

**Evidence.** The type that repaints the window when a task ends (`RepaintOnDrop`) is defined six times, and the engine has a seventh variant. Each user writes its own channel, thread, and handling of a dead thread. The printing fault in P2 is one that got it wrong.

**Recommendation.** One `background` module in the interface: start a named task with a cancellation token, repaint when it ends, and return `Running`, `Done`, `Cancelled`, or `Failed`. "Thread died" then becomes a case the compiler makes each caller handle. Do this before F1, which needs it.

### R3. Platform files are copies of each other

**Evidence.** In [`platform/`](../crates/openpaintr-gui/src/platform), the files for Windows, macOS, and other systems repeat the clipboard stub, and the first two also repeat `run_print` and `print_document`.

**Recommendation.** Put what the systems share in `platform/desktop.rs` and leave only real differences in each file. Section 8 suggests a clarification of rule A6 to make this clearly allowed.

### R4. Tool defaults mirror tool settings by hand

**Evidence.** [`tool_defaults.rs`](../crates/openpaintr-gui/src/tool_defaults.rs) is 1,160 lines, much of it reading and writing by hand the fields that `ToolSettings` already has. The text family is stored in its own file as well. A new option must be added in both places, and forgetting one raises no error.

**Recommendation.** Derive the reading and writing with `serde`, keeping today's behavior: a bad field falls back alone, and unknown keys survive (rule D6). Commit files saved by the current version as fixtures first.

### M1. `App` and a few functions carry too much

**Evidence.** `App` has 57 fields, and 30 files add methods to it, so any of them can change any state. Of 2,221 shipped functions, 43 exceed 100 lines and 13 exceed 200. The longest are:

| Function | Lines | Suggested split |
| --- | ---: | --- |
| `trace_shape_geometry` ([`shape_paths.rs`](../crates/openpaintr-engine/src/shape_paths.rs)) | 464 | One function per shape family |
| `layers` ([`layers/mod.rs`](../crates/openpaintr-gui/src/panels/layers/mod.rs)) | 445 | Header, row, drag, and footer |
| `picker` ([`colors/ui.rs`](../crates/openpaintr-gui/src/colors/ui.rs)) | 355 | Wheel, sliders, and fields |
| `apply` ([`history.rs`](../crates/openpaintr-engine/src/editor/history.rs)) | 249 | One method per kind of entry |
| `canvas_resize` ([`resize.rs`](../crates/openpaintr-gui/src/canvas/resize.rs)) | 244 | Input, preview, and commit |
| `execute_command` ([`commands.rs`](../crates/openpaintr-gui/src/commands.rs)) | 231 | Group by menu |

The largest file is [`host.rs`](../crates/openpaintr-engine/src/operations/host.rs), with 2,313 lines including its tests.

**Recommendation.** Group `App`'s fields by purpose, starting with two low-risk groups: all open dialogs in one `Dialogs` value, and all background tasks in one `Tasks` value. Split long functions only when they are next changed, in separate commits that change no behavior. Length alone is not a fault: a long `match` that lists commands is easy to read.

### M2. The required commands differ by place

**Evidence.** Rule F4 and `AGENTS.md` test four crates without default features; CI tests six. The [quality gate](../scripts/quality-gate.sh) checks only Linux and only the effects that changed. No required local command lints for Windows or lints all effects. That is how P1 reached `main`.

**Recommendation.** One script, `scripts/verify.sh`, run by both CI and people, with F4 naming the script instead of listing commands. Include Clippy for `x86_64-pc-windows-gnu`: **run from Linux during this review, it found every Windows error that CI reports.**

### M3. `main` can be pushed while red

**Evidence.** `CI passed` is a required check, but it does not apply to administrators, and sign-off merges are pushed directly. Six pushes in a row went out on a failing `main`.

**Recommendation.** Push the merge to a branch first, let CI pass, then move `main` to the same commit. This keeps the current sign-off order and needs no pull request. If the owner prefers enforcement, apply branch protection to administrators too.

### M4. Documents that no longer match

- Rule A3's text omits `openpaintr-plugins`, although the test does enforce a closed list for it.
- The roadmap is 751 lines and mixes open work with long evidence for finished work. Move finished items to a `roadmap-archive.md`, so that people and agents read less to find what is next.
- The [improvement plan](architecture-improvement-plan.md) is almost entirely delivered. Mark it as historical once item 6.3 has a place in the roadmap.

### M5. Builds use too much disk and time

**Evidence.** The standard commands filled 22 GB in this worktree before running out of disk space. The same tests, with debug information and incremental builds off, needed 5 GB in total. The plugin crate has about 50 test programs, and each links `wasmtime`. The effects have separate lockfiles and are built one after another. Several agents, each with a worktree, multiply all of this.

**Recommendation.** In order of effect for effort:

1. Set `debug = "line-tables-only"` for development builds. Stack traces keep their line numbers.
2. Combine the effects' test files into one test program with a module per effect.
3. Put the effects in one workspace under `sdk/`, with one lockfile (section 8).

## 8. Principles that limit improvements

Most principles help. The ones below block or complicate a recommendation. Each replacement needs the owner's approval, and the document and its test change together.

### A5: no `unsafe` code

**Why it limits.** Printing, locale, and signing checks on Windows and macOS are reached through system interfaces that need `unsafe`. To avoid it, printing moved into C# and Swift programs. That did not remove the risk. It moved it to code that the compiler, Clippy, the tests, and CI do not check, and that is not shipped.

**Proposed replacement.**

> `unsafe` code is forbidden outside approved platform modules. Prefer a maintained crate with a safe interface. Where none exists, the owner may approve one small module in the interface's `platform` folder that wraps one system interface behind a safe function. Each `unsafe` block states why it is sound, the test lists the approved files, and CI builds them on their system. Helper programs in other languages need the same approval, and must be built, tested, and shipped by CI.

**What stays the same.** The core, codecs, engine, plugins, and command line remain free of `unsafe`.

### Effects are plugins that use only the public API, each built alone

**Why it limits.** The first part is valuable: it proves that the public API is enough. The limit comes from reading "minimal SDK" as "no shared helpers", and from building each effect as its own project with its own lockfile. That causes R1 and part of M5.

**Proposed replacement.**

> Every effect is a portable plugin that uses only the public plugin contract. The contract stays minimal. The SDK may offer optional helper modules on top of it, available equally to third parties, and a helper used by two or more effects belongs there. The bundled effects share one workspace and lockfile under `sdk/`, and each still produces an independent package.

### F2: benchmarks only during sign-off

**Why it limits.** Official numbers belong at sign-off. But an author working on speed cannot measure while choosing between approaches, so a regression appears only after the work is presented as finished.

**Proposed replacement.**

> Numbers recorded in the roadmap are measured only during sign-off. For an item whose purpose is performance, its author may run the benchmark for the affected path during development, on an idle computer, and must mark the results as provisional. Other work does not run benchmarks.

### F4: a fixed list of commands

**Why it limits.** The list exists in several copies that already differ, and it covers only Linux. A change can follow the rule exactly and still break `main`, as P1 shows.

**Proposed replacement.**

> `scripts/verify.sh` is the only definition of the required checks, and CI runs the same script. It covers the workspace, every effect, and lint for Windows. A change is offered for sign-off when it passes. `main` is always green: while a check fails there, the only change merged is the one that fixes it.

### A6: one file per system

**Why it limits.** Only slightly. Read strictly, it leads to copying code that two systems share (R3).

**Proposed addition.**

> Code shared by some systems lives once, in a module of the same platform folder, and each system's file uses it.

### B3: one purpose per module

**Why it limits.** It does not block anything, but nothing measures it, so slow growth goes unnoticed (M1).

**Proposed addition.**

> The architecture test records the functions longer than 200 lines and the number of fields in `App`. The record may shrink but not grow without the owner's approval.

### D5: files appear complete or not at all

**Why it limits.** It says nothing about links, permissions, or power failure, so S5 breaks no rule.

**Proposed addition.**

> Replacing a file through a link updates the file it points to and keeps that file's permissions. A save is reported as done only after the file and its folder have been synchronized, where the system allows it.

### Principles reviewed and kept

**A3 (closed dependency lists)** adds a step to C1 and C3, but that step is the point of the rule. **A7 (identical pixels on every system)**, **C4 (one history entry per action)**, **D1 (translation keys)**, and **golden tests before risky changes** should also stay as they are.

## 9. Suggested order

Each stage can be approved on its own.

| Stage | Items | Done when |
| --- | --- | --- |
| **0. Trust the checks** | P1, P3, M2, M3 | CI on `main` is green on Linux, Windows, and Apple silicon, with tests run on each, and one script defines the checks |
| **1. Repair what is broken** | P2, S5, S6 (helper path) | A test proves that a dead print thread does not block printing. Print works on, or is hidden from, each system. Saving through a link updates the real file |
| **2. Keep the window responsive** | R2, F1, F3 | Opening and saving the largest allowed image leaves the window usable, and Cancel works |
| **3. Prepare for third-party plugins** | S1, S2, S4 | A module that never finishes compiling is reported as failed. The shared folder is protected. Fuzzing runs on a schedule |
| **4. Remove repetition** | R1, R3, R4, M5 | Each helper in R1 exists once, with every reference image byte-identical |
| **5. Release and platform polish** | S3, C1, C2, C3 | Releases are built and attested in CI. The first start uses the system's language. File types match the codec registry |
| **Ongoing** | M1, M4, F2, rest of S6 | Done with nearby work |

Stage 3 should be finished before the plugin manager and catalog on the roadmap. Stage 0 should come before any other merge.

## 10. Decisions for the project owner

1. **Printing on Windows and macOS:** a native Rust module (needs the A5 change), shipped helpers, or hidden until ready? *Recommended: hide it now, then the native module.*
2. **Roadmap status of printing:** reopen it for Windows and macOS? *Recommended: yes.*
3. **`fix/windows-ci-clippy`:** merge now and clean up later, or wait for the cleaner fix? *Recommended: merge now.*
4. **Principles in section 8:** approve, change, or reject each. A5, F4, and the effects principle matter most.
5. **Asynchronous opening and saving:** resume the deferred item? *Recommended: yes, in stage 2.*
6. **New dependency** for the system language (rule A3).
7. **Releases built in CI,** and whether to pay for signing certificates.
