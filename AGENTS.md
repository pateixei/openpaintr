# OpenPaintR Project Rules

- Rasterize lines, curves, strokes, fills, and selections with the active global antialiasing mode (**Analytical / Distance-Field AA** by default, or **4×4 SSAA** when selected in Settings), both in previews and in pixels committed to a layer.
- Every tool that selects, fills, or replaces pixels based on color similarity must offer **Color Tolerance (0–100%)** in its contextual toolbar. Reuse the reference-color comparison and handle alpha consistently across tools. At 0%, require an exact match under the selected alpha mode. Keep tolerance independent of contiguous or global scope, the sampling source, and the selection's antialiasing coverage.
- Every tool that creates a selection must offer **Feather (0–100%)** in its contextual toolbar. At 0%, preserve the original selection's coverage, as rasterized under the antialiasing mode active when the selection was created. At 100%, the linear outward transition has a radius equal to half the shorter side of the selection's bounding box. Clip the mask to the canvas and use its partial coverage in previews and editing operations.
- When implementing a tool, register its action in the central shortcut system with a stable identifier and a configurable binding. Update the [`shortcuts.json` schema](docs/shortcuts.schema.json) and the applicable Paint.NET and Adobe profile mappings. Preserve existing customizations as the schema evolves.
- For each tool, panel, or action, implement equivalent mouse shortcuts documented for Paint.NET or Adobe Photoshop. Register gestures in the configurable shortcut system, the JSON schema, and the relevant profiles. Record gestures that depend on pending features in the roadmap.
- Implement every effect in the **Effects** menu exclusively as a portable, cross-platform OpenPaintR plugin. A `.openpdnr-plugin` package contains **WebAssembly, optional `WGSL` shaders, and a declarative UI**. Use only the public API available to third-party extensions. Keep the minimal SDK (`openpdnr-plugin-sdk`), [plugin architecture](docs/plugin-architecture.md), and [extensibility guide](docs/extensibility.md) in sync.
- Validate Paint.NET compatibility exclusively against the latest installed release (**Paint.NET 5.2**), relying on Paint.NET's own backward compatibility rather than installing or testing older Paint.NET versions. Existing historical `.pdn` fixtures may still be used as input test cases validated against Paint.NET 5.2.
- Follow the [roadmap](docs/roadmap.md) for acceptance criteria and delivery order.
- When a roadmap item meets its acceptance criteria, summarize the result and verification evidence and request the project owner's explicit sign-off. Keep the item open in the roadmap and hold its GitHub update until sign-off arrives. After approval, mark the item complete in the roadmap and run the sign-off process, in this order:
  1. **Performance tests**, only when the change touches a performance-critical path and numbers are needed (rule F2). Record them in the roadmap.
  2. **Commit** the approved changes in the local repository.
  3. **Merge** the branch into `main`.
  4. **Discard** the worktrees whose work is complete.
  5. **Sync** `main` with the GitHub repository.
  6. **Ask** the project owner whether this is a *major checkpoint*. Create a GitHub release only if the owner approves it.
- Make changes in a git worktree. If none is active, or the session's worktree no longer exists, create a new one from `main` instead of editing the main checkout directly.
- Run performance tests and benchmarks only within the sign-off process, never during development or before requesting sign-off. Integration tests and the other verification commands still run as usual.
- Keep repository documentation and GitHub project descriptions in English.
- Use stable translation keys for every new or changed user-facing text, label, or feature. Update every bundled catalog in `translations/` in the same change. The bundled languages are English, French, Spanish, German, Brazilian Portuguese, Italian, Russian, Arabic, Simplified Chinese, and Japanese. Verify matching keys and placeholders across the catalogs before requesting sign-off. The command-line interface is the exception: its usage, help, and messages stay in English.

## Parallel agents

Several agents (Claude Code, Antigravity, and others) work on this repository at the same time. Git is the shared record of who is doing what.

- **Look first.** At the start of a session, run `git worktree list --verbose` and `git branch --no-merged main`. Do not start work that another branch already has in progress; ask the project owner when it overlaps.
- **Commit before stopping.** Commit work in progress to its own branch, with a message starting with `WIP:`, at the end of each step and before any pause. The project owner authorizes these commits in advance, only on work branches and only locally: merging into `main`, pushing, and releasing still require sign-off. Tidy the `WIP:` commits during the sign-off process.
- **Lock worktrees in use.** Right after creating a worktree, run `git worktree lock --reason "<agent>: <task>, unmerged" <path>`. Unlock it only when its work is merged or the project owner discards it.
- **Remove only your own work.** Before removing another agent's worktree or branch, show the project owner its uncommitted files (`git status --short`) and unmerged commits (`git log main..<branch>`), then wait for explicit approval. Never force the removal (`worktree remove --force`, `branch -D`) without that approval, and never describe a worktree as obsolete without checking both.
- **Free disk space from build output.** Delete a worktree's `target/` directory, which can be rebuilt, instead of the worktree. Check first that no build is running there.
- **Keep nothing important only in temporary folders.** Commit specifications, fitted models, and notes that later work depends on to the work branch.

## Architecture

Every change, including new roadmap items and tools, follows [docs/architecture.md](docs/architecture.md). Read it before designing or writing code. In short:

- **Crates:** `openpaintr-core` ← `openpaintr-codecs` ← `openpaintr-engine` ← `openpaintr-cli` and `openpaintr-gui` ← `openpaintr`, with `openpaintr-platform`, which holds what differs between operating systems, below the engine and the interface. The core, codecs, engine, and command line never reach egui, eframe, winit, rfd, or any other windowing or widget crate.
- **One implementation:** document operations live in the core or the engine. The interface and the command line call them and never copy an algorithm.
- **Tools:** each has a `ToolController`, keeps its options in `ToolSettings`, previews only what changed, and records one history entry per action with its memory accounted for.
- **Operating systems:** code that depends on the system lives only in `openpaintr-platform` and the interface's `platform` module (rule A6).
- **Text, errors, and files:** the core and engine report diagnostics and translation keys; files from outside are size-limited; writes are atomic; `unsafe` code is forbidden.
- **Risky and performance changes:** commit golden tests of the current behavior first; record benchmark numbers before and after during the sign-off process.
- **Verification:** during active development, iterate with targeted crate tests (`cargo test --locked -p <crate> --lib`) for fast feedback; before requesting sign-off, `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`, `cargo test --locked --workspace`, and `cargo test --locked --no-default-features -p openpaintr -p openpaintr-cli -p openpaintr-codecs -p openpaintr-core` all pass.
- **Local Qwen delegation:** `scripts/qwen.sh` manages the optional local Qwen (`Polystrata` at `http://localhost:8091`) switch (`auto` tracks whether Polystrata is running; `on`/`off` override). When enabled, repetitive scoped tasks (`i18n`, `scaffold-effect`, `unit-tests`, `docs`, `pr-triage`) may be delegated locally via `scripts/qwen.sh agent <task>` (which runs `freehand` pinned to Polystrata `http://localhost:8091/v1` with up to 2 automatic `scripts/quality-gate.sh --task <task>` self-repair retries before escalating) or `scripts/qwen.sh run <task>`. For long or uncertain tasks, `scripts/qwen.sh session <task>` runs the same work over ACP (`freehand acp`), prints each step, and accepts `scripts/qwen.sh steer` to correct the running session without losing its context and `scripts/qwen.sh stop` to cancel it. In both modes the delegated agent must not commit, and the quality gate also checks any commit it makes during the task.
- **Roadmap items:** when proposing or planning an item, state which crates it touches and which architecture rules apply, as part of its acceptance criteria. Before requesting sign-off, review the change with the [reviewer agent](.claude/agents/plan-reviewer.md) or against the same checklist, and report any rule it does not meet.
- **Exceptions:** never weaken [the architecture test](crates/openpaintr/tests/architecture.rs), a golden test, or a rule to make a change pass. Ask the project owner first; once approved, the document and the test change together with the code.

