# OpenPaintR Roadmap Archive

Completed historical phases and measurement logs moved from [roadmap.md](roadmap.md) to keep the active roadmap concise. Every open item and active cross-document anchor remains in [roadmap.md](roadmap.md).

## Phase 1 — Documents, layers, and persistence

- [x] **Files and workspace.** Provide New, Open, Open Recent and Clear Recent Files, Save, Save As, save options with a preview, Export, Close, Close All, and Exit. Prompt for each document with unsaved changes. Open multiple documents in reorderable tabs with thumbnails, provide next and previous navigation and a document list, and keep history, selection, zoom, and position independent per document.
- [x] **Layers.** Add, delete, duplicate, merge down, toggle visibility, and import layers from a file. Navigate to the first, previous, next, or last layer. Move layers to the top or bottom, move them up or down, or reorder by dragging. Show thumbnails and expose name, visibility, opacity, and blend mode.
- [x] **Compositing.** Validate Normal, Multiply, Additive, Color Burn, Color Dodge, Reflect, Glow, Overlay, Difference, Negation, Lighten, Darken, Screen, and Xor against Paint.NET 5.2 using partial alpha, hidden layers, and overlapping layers, and record any rounding tolerances. [Blend modes](https://paint.net/doc/latest/BlendModes.html)
- [x] **History.** Undo and redo document, layer, and selection operations. Navigate to any state from the panel, group each gesture into one entry, and bound memory use. Evaluate temporary diff storage for large documents.
- [x] **Editable persistence.** Use atomic replacement for Save and Save As. Reopening a PDN must preserve dimensions, RGBA pixels, layer order, names, visibility, opacity, and blend modes, and allow editing to continue. Track the last saved revision independently of undo history. Preserve the open document and last valid save if the operation fails or is canceled. Decide which session state to persist, including zoom, selection, and history.
- [x] **Compatibility and export.** Test PDN import (including existing legacy fixtures) and round-trip compatibility against Paint.NET 5.2, and verify PNG compositing and alpha separately. Preserve the original when using Save As. Reopen generated files in OpenPaintR and in Paint.NET 5.2.
- [x] **Workspace interface.** Define access to the operations delivered in this phase with original icons, Color Ribbon, menus, contextual toolbar, and status bar. Validate the five phase 1 workflows automatically via headless UI tests, and defer broader panel placement and layout redesign evaluation until the post-phase 5 usability study. Expose selection, adjustment, and effect commands as they become available.
- [x] **Borderless window.** Integrate the light and dark theme buttons and the minimize, maximize or restore, and close controls in the menu bar. Keep window dragging, edge and corner resizing, fullscreen, and unsaved-document prompts available. Owner sign-off received on November 26, 2026.
- [x] **Linux baseline.** Pin the `openpaintr` release build (`target/release/openpaintr`) and verify the five phase 1 tasks automatically before human testing. Record CLI and interactive Linux performance baselines below.

**Acceptance criteria** — Open a PDN, reorder, duplicate, and merge layers, then undo the changes. Test Save, Close, and Reopen as a separate workflow and verify pixels and layer properties. Compare a PNG export with Paint.NET reference images. Record the Linux baseline and observed difficulties to guide the redesign scope and timing. [v3 menus and actions](https://github.com/nakijun/OpenPDN-1/tree/cca476b0df2a2f70996e6b9486ec45327631568c/src/Menus) · [v5 documentation](https://paint.net/doc/latest/index.html)

### First phase 1 delivery

The editor writes layered PDN files with `PDNE_BLENDOP` (`UserBlendOps+*BlendOp` + `blendMode`), atomic replacement for Save and Save As, independent `saved_revision` tracking, and original-file preservation. Paint.NET 5.2 opened and re-saved `pdn52_roundtrip_layers.pdn` (`96 × 64`, 4 layers, ~`143.99` DPI, `Multiply`, `Additive`, and hidden layer), preserving all layer names, visibility, opacity, blend modes, DPI, and RGBA pixels (`tests/pdn_compat.rs`), with a `1` LSB composite difference against Paint.NET 5.2's 32-bit PNG export. Automated black-box UI validation ([`scripts/validate_pdn52.ps1`](../scripts/validate_pdn52.ps1)) also exported PNG references from **Paint.NET 5.2** for:
- `FlattenBlendTest.pdn` (14 blend layers, `800 × 600`): **0 differing pixels (`0 / 480,000`, `max_lsb_diff = 0`)**.
- `pdn52_blend_mosaic.pdn` (all 14 blend modes across opaque, semitransparent, and 3-layer partial-opacity `149` stacks + hidden `Difference` trap, `280 × 120`): **`alpha_max = 1` across all 33,600 pixels** (hidden layer never leaked), **`<= 2` LSB across all 14 modes in 2-layer compositing** (`y < 60`), and measured 3-layer cascading FP32-vs-integer rounding tolerances (up to `2–5` LSB for continuous modes, `15` premul LSB for `Glow` near denominator `1`, and `98` premul LSB for bitwise `Xor` carry-flips on `±1` intermediate bytes).

The pinned release executable at `target/release/openpaintr` (`SHA-256` `ebe428359f6b036bb12ccbc0041ede2e5788daaff0102dda522a7ca71b438068`, `rustc 1.99.1`, `Linux 6.18.33.2-microsoft-standard-WSL2`, `13th Gen Intel(R) Core(TM) i7-13700K`) was benchmarked on release CLI conversions (`1` warm-up + `10` runs: `Untitled.pdn` `13.1 ms` median / `14.8 ms` max, `Untitled3.pdn` `13.8 ms` / `14.7 ms`, `oldPDN3510.pdn` `16.5 ms` / `20.3 ms`, `FlattenBlendTest.pdn` `35.7 ms` / `38.4 ms`) and headless GUI interactive workloads (`phase1_interactive_performance_baseline`, `2` warm-ups + `10` timed runs):

| Workload | Open to editable canvas | 4×4 SSAA stroke + frame | Zoom / scroll frame | PNG export | Peak `VmHWM` |
| --- | ---: | ---: | ---: | ---: | ---: |
| Typical (`800 × 600`, 4 layers) | `11.85 ms` med / `12.80 ms` max | `0.14 ms` med / `0.16 ms` max | `0.10 ms` med / `0.11 ms` max | `4.64 ms` med / `4.86 ms` max | `40,348 kB` |
| Large (`2560 × 1440`, 8 layers) | `134.22 ms` med / `137.25 ms` max | `0.18 ms` med / `0.27 ms` max | `0.12 ms` med / `0.16 ms` max | `58.38 ms` med / `62.22 ms` max | `281,608 kB` |

The five phase 1 workflows below, plus `Ctrl+double-click` bottom-right corner resizing and atomic persistence failure/cancel/Save-As checks, are verified automatically by `editable_persistence_atomic_save_as_preserves_original_and_handles_failure_or_cancel`, `phase1_five_workflows_end_to_end`, and `ctrl_double_click_bottom_right_enters_canvas_resize_and_commits_or_cancels` (`crates/openpaintr-gui/src/tests/`).

### Automated workflows and interactive performance

| Workflow | Expected result |
| --- | --- |
| Open and understand a project | Open a PDN, locate the requested layer, and identify the hidden layer. |
| Edit a layer | Change the correct layer's opacity, draw a stroke, and undo the stroke while retaining the opacity change. |
| Navigate and edit a detail | Reach a region with zoom and scrolling, edit it, and return to the overview. |
| Export to PNG | Write a file to the requested destination and verify visible-layer compositing and transparency. |
| Resume an editable project | Save, close, and reopen the project, verify the layers, and continue editing. |

- [x] **Interactive performance.** Measure typical (`800 × 600 × 4`) and large (`2560 × 1440 × 8`) projects on Linux (`target/release/openpaintr`). Record time to an editable canvas, stroke-to-display latency, zoom and scroll frame times, export duration, and peak memory (`VmHWM`). Use the baseline to set performance targets and locate bottlenecks.

## Phase 2 — Selection, clipboard, navigation, and geometry

**Status** — Complete. Owner sign-off received on November 26, 2026.

- [x] **Selection.** Rectangle, ellipse, lasso, and Magic Wand. Support tolerance, layer or composite sampling, contiguous and global selection, Replace, Add, Subtract, Intersect, and XOR. Move or transform the mask separately from the pixels. Move, resize, and rotate selected pixels with handles, constrain proportions, and choose a resampler, including antialiased nearest neighbor.
- [x] **Selection feather.** Share the control across Rectangle Select, Ellipse Select, Lasso, and Magic Wand. At 0%, preserve the original SSAA selection. At 100%, fade coverage linearly to zero outside the selection over half the shorter side of its bounding box. Apply feather to each new gesture before combining it with an existing selection. Show partial coverage and preserve it when filling, erasing, copying, or moving the mask.
- [x] **Editing.** Cut, copy, copy flattened, paste, paste into a new layer or image, copy the selection mask, and paste masks with the applicable combination modes. Erase, fill, invert, select all, and deselect. Expose shortcuts and resolve the `Ctrl+Shift+Z` conflict between Redo and Rotate/Zoom.
- [x] **Viewing and navigation.** Zoom in and out, fit the window or selection, return to actual size, and support continuous zoom and a Zoom tool. Pan with the Hand tool or temporarily with Space. Provide a pixel grid and rulers, using document resolution to switch between pixels, inches, and centimeters.
- [x] **Image operations.** Crop to selection, resize with resampling and optional aspect lock, change canvas size with an anchor, flip horizontally or vertically, rotate 90° clockwise or counterclockwise or 180°, and flatten. Color Profile is planned for phase 4.
- [x] **Layer geometry.** Flip horizontally or vertically, rotate 180°, and provide Rotate/Zoom with preview, translation, scale, and rotation. Validate interpolation, edges, transparency, and the distinction between layer and document operations.

**Validation** — In Linux/X11, a UI test selected an irregular region with the lasso, filled it from the keyboard, copied the composite, and opened it in another tab. A separate X11 client received the clipboard PNG. The flow also verified moving the mask without touching pixels, previewing and applying a pixel transform, undo, rulers, and zoom to selection. Automated tests cover combination modes, Magic Wand, DPI, rotation, anchors, aspect ratio, transparency during resampling and cropping, and independent tab history. Native Wayland clipboard integration remains part of phase 4 platform validation.

**Acceptance criteria** — Select an irregular region, copy the composite into another image, move the mask without changing pixels, transform the pixels separately, and undo each step. Test selection, DPI, anchor, and dimensions at boundaries. [Paint.NET Image menu](https://paint.net/doc/latest/ImageMenu.html) · [v5 tools](https://paint.net/doc/latest/ToolsWindow.html) · [v3 source code](https://github.com/nakijun/OpenPDN-1/tree/cca476b0df2a2f70996e6b9486ec45327631568c/src)

## Phase 3 — Tools and colors

- [x] **Strokes.** Brush, Pencil (default `1 px`), and Eraser with widths from `1..=96 px`. Where applicable, support hardness (`0–100%`), spacing (`1–200%`), fill patterns (solid, stripes, diagonals, checkerboard, dots, and grid), always-on 4×4 SSAA, and Blend or Overwrite. Use primary and secondary mouse buttons for the two colors and offer temporary brush sampling with `Ctrl+Click` in Paint.NET or `Alt+Click` in Adobe.
- [x] **Contiguous Paint Bucket.** Fill edge-connected pixels on the active layer with the same RGBA value as the clicked pixel. Respect selection SSAA coverage and record one history entry. Provide a tool icon and profile shortcuts. The next item covers tolerance and global fill.
- [x] **Fill and sampling.** Paint Bucket supports contiguous or global scope (`Shift+Click` for global in Paint.NET), fill patterns, blend modes, and layer or composite sampling. Gradient provides linear, reflected, diamond, radial, conical, and clockwise and counterclockwise spiral modes, with repetition, color or transparency channels, dithering, 4×4 SSAA, and draggable handles. Eyedropper samples the layer or composite (`Ctrl` or `Alt`) and can remain active or restore the previous tool. Clone Stamp sets the source with `Ctrl+Click` in Paint.NET or `Alt+Click` in Adobe, displays a source marker, and snapshots the source at the start of each stroke. Recolor preserves shading.
- [x] **Color tolerance.** Magic Wand, Paint Bucket, and Recolor share a `0–100%` toolbar control and premultiplied or straight alpha matching. At 0%, require an exact match under the selected alpha mode. Magic Wand and Paint Bucket compare with the clicked sample. Recolor compares pixels under the stroke with the sampled target color (`Ctrl` or `Alt`) or the secondary color. Preserve clean separation across antialiased strokes. [Paint.NET toolbar](https://paint.net/doc/latest/Toolbar.html) · [Paint.NET Recolor](https://paint.net/doc/latest/RecolorTool.html)
- [x] **Geometric drawing.** Line/Curve offers `CubicBezier` and `Spline` with four draggable control points, width, dashes, and end caps including arrows. Shapes offer outline, fill, or both, plus patterns and blending. The 26 presets span basic shapes (including rounded rectangles with an adjustable radius), polygons and stars, arrows, symbols, and callouts. Paint.NET v3-style Freeform is also supported. Shapes use 4×4 SSAA with preview and resize and rotate handles. Commit with `Enter` or click, or cancel with `Esc`.
- [x] **Antialiasing in existing tools.** Brush, Eraser, selections, and elliptical fill or erase always use **4×4 SSAA** and preserve partial alpha in history and PDN saves.
- [x] **Always-on SSAA.** The editor applies 4×4 SSAA to outlines and fills during previews and when committing pixels. SSAA is the only antialiasing mode.
- [x] **Configurable antialiasing.** Support both **Analytical / Distance-Field AA** (default, 256-level continuous coverage) and **4×4 SSAA** across brush/eraser/recolor/clone strokes, lines/curves, shapes, selections, and feathering, selectable in **Settings → Antialiasing** and persisted in global application settings (`settings.json`). Preserve partial alpha in history, PDN saves, and antialiased Paint Bucket edge recovery across both modes. Owner sign-off received on November 26, 2026.
- [x] **Text.** Click to position and drag the anchor. Type directly on the canvas or use the contextual toolbar field. Press `Shift+Enter` for a line break, `Enter` to commit, and `Esc` to cancel. Choose a detected system or bundled font, size (`6..=240 px`), bold, italic, underline, strikethrough, and left, center, or right alignment. Rasterize with 4×4 SSAA and record one history entry. *(Text now rasterizes glyph outlines with the global antialiasing mode, in a Sharp or Smooth style chosen in Settings; architecture plan item 2.5.)*
- [x] **Colors.** Primary and secondary colors, swap (`X`), reset (`D`), HSVA wheel, brightness and opacity controls, and a compact or expanded panel with synchronized RGB, HSV, hex, and alpha fields. Provide 32 editable swatches with `+` to add or right-click to remove, Default, Pastel, and Grayscale presets, Paint.NET-compatible `.txt` import and export (`AARRGGBB`), and automatic saving to `paleta.txt`. *(The palette is now `palette.txt` in the configuration directory.)*
- [x] **Color Ribbon swatches and opacity.** Keep the custom, black, and white swatches visible beside an opacity slider and the hue spectrum. Preserve each swatch's opacity when switching. Use the selected primary swatch's RGBA in painting and keep the alpha controls in sync with the Colors panel. Support configurable primary and secondary swatch gestures in both shortcut profiles.

**Acceptance criteria** — Each tool follows its active-layer and selection rules, maintains a preview during the gesture, and produces one reversible edit on confirmation. Test sampling with hidden layers and strokes containing semitransparent pixels. [Tools and settings](https://paint.net/doc/latest/ToolsWindow.html) · [Paint.NET 5.2 changelog](https://paint.net/roadmap.html)

### Configurable keyboard and mouse shortcuts

- [x] **Command registry.** Centralize shortcuts and assign a stable identifier to each tool and command. Register configurable bindings in the JSON schema whenever a tool is added.
- [x] **Profiles.** Select, create, and edit profiles in **Settings → Keyboard and Mouse Shortcuts**. The default **Paint.NET** profile follows Paint.NET, and the **Adobe** profile follows Photoshop for the equivalent actions implemented here. Show binding conflicts. [Paint.NET](https://paint.net/doc/latest/KeyboardMouseCommands.html) · [Adobe Photoshop](https://helpx.adobe.com/content/dam/help/en/photoshop/using/default-keyboard-shortcuts/photoshop-keyboard-shortcuts.pdf)
- [x] **Local persistence.** Store profiles, bindings, and the active profile in `atalhos.json` next to the executable. Use the [versioned JSON schema](shortcuts.schema.json), preserve custom bindings when tools are added, and report read or write failures in Settings. *(Now `shortcuts.json` in the configuration directory.)*

- [x] **Mouse gestures.** Share the active profile and `atalhos.json` between keyboard and mouse. The **Mouse** tab remaps strokes, selection gestures, the color wheel, navigation, transforms, and layer commands. The schema distinguishes gesture identifiers from keyboard commands. *(The file is now `shortcuts.json`.)*
- [x] **Stroke width via the wheel.** In the Paint.NET and Adobe profiles, `Ctrl+Shift+Wheel` changes width in 1 px steps over the canvas. Offer the configurable gesture for all tools with pixel-width strokes and update the preview of a line, curve, or shape being edited.
- [x] **Stroke-size cursor preview.** While the wheel gesture's key combination is held over the canvas, show a zoom-scaled outline of the current stroke width, with a dot for very small sizes. Apply wheel changes immediately and restore the normal cursor when the keys are released.
- [x] **Reference gesture parity.** The equivalent Paint.NET and Photoshop gestures are configurable in `atalhos.json` and documented in `atalhos.schema.json`. They include marquee zoom (`zoom.marquee` in Paint.NET), scrubby zoom (`zoom.scrubby` in Adobe), repositioning a selection while drawing (`selection.relocate`, right button in Paint.NET or `Space+Left` in Adobe), Eyedropper, temporary Brush sampling, global Paint Bucket, Clone Stamp source, Recolor target, and handles for gradients, curves, shapes, and text. [Paint.NET](https://paint.net/doc/latest/KeyboardMouseCommands.html) · [Adobe Photoshop](https://helpx.adobe.com/photoshop/desktop/get-started/learn-the-basics/zoom-images.html) *(These files are now `shortcuts.json` and `shortcuts.schema.json`.)*

**Shortcut acceptance criteria** — Switch between Paint.NET and Adobe, create a custom profile, change a binding, restart, and verify that the active profile is restored. Add a new action to the schema and verify that existing custom bindings still work.

Switching to Adobe, creating a custom profile, and restoring its binding after a restart were verified in the Linux/X11 interface.

### Interface localization

- [x] **Localized interface before phase 4.** Provide English, French, Spanish, German, Brazilian Portuguese, Italian, Russian, Arabic, Simplified Chinese, and Japanese. Keep one JSON catalog per locale under `translations/` and discover additional catalogs at startup. Allow changing the interface language without restarting, persist the choice, and use English as a fallback. Keep open documents, history, and shortcut bindings usable across a language switch. Verify catalog coverage, placeholders, glyphs, right-to-left Arabic labels, language selection, and file workflows. Owner sign-off received on November 26, 2026.

## Phase 4 — Completed performance logs

- [x] **Performance: per-tool baseline and measured improvements.** The per-tool benchmarks on native Ubuntu, and the numbers of each change measured with them so far.


  **Color and metadata, step 2 (November 29, 2026).** Published commit `513f58b` against `3ee9755`, three alternating runs of the per-tool baseline on the same machine; medians of the three median times. The benchmark documents hold **no metadata**, so reading and writing large blocks is not measured.

  | Large document | Before | After | Change |
  | --- | ---: | ---: | ---: |
  | Open to editable canvas | `47.53 ms` | `46.64 ms` | −1.9% |
  | Stroke + frame | `0.176 ms` | `0.177 ms` | +0.8% |
  | Zoom / scroll frame | `0.122 ms` | `0.122 ms` | +0.2% |
  | PNG export | `20.34 ms` | `20.11 ms` | −1.1% |
  | PDN save | `80.36 ms` | `85.06 ms` | **+5.9%** |

  The runs of the PDN save do not overlap (79.71–80.60 ms before, 84.06–85.90 ms after); its cause is **not established**. On the typical document it changed by −1.5%.

  **Merge blend mode, branch `feature/merge-mode` (November 29, 2026).** `main` at `a7bd75c` against `b9c0430`, three alternating runs of the per-tool baseline; medians of the three median times. The benchmark documents have **no Merge layer**.

  | Large document | Before | After | Change |
  | --- | ---: | ---: | ---: |
  | Open to editable canvas | `48.07 ms` | `47.72 ms` | −0.7% |
  | Stroke + frame | `0.175 ms` | `0.174 ms` | −0.4% |
  | Zoom / scroll frame | `0.123 ms` | `0.123 ms` | 0.0% |
  | PNG export | `20.45 ms` | `20.86 ms` | +2.0% |
  | PDN save | `91.55 ms` | `85.72 ms` | −6.4% |
  | Paint Bucket, global, full refresh | `9.21 ms` | `10.73 ms` | **+16.6%** |

  The runs of the global refresh do not overlap (9.01–10.03 ms before, 10.37–11.01 ms after), while the contiguous one did not change; the cause is **not established**, and the project owner accepted it without further study, as too small to notice. Compositing two `2560 × 1440` layers took a median of `1.15 ms` with the upper one in Normal, `1.97 ms` in Merge, and `1.08 ms` in Multiply (21 runs, a separate measurement): Merge, which the program composites itself, is about 70% slower than the library's Normal.

  **Color and metadata, step 3 (December 17, 2026).** `main` at `9fe7159` against `feat/color-profile-step3` at `b1af604` (before its commits were tidied), three alternating runs of the phase 1 workload on the same machine (`powersave` governor, other applications running); medians of the three median times. "After" documents have **no profile**, so they measure what the color-managed view costs a document in sRGB. "Display P3" is the same document with the built-in Display P3 profile, which the view converts to sRGB; it is the `phase1|p3` case of the benchmark.

  | Large document | Before | After | Change | Display P3 | Change from sRGB |
  | --- | ---: | ---: | ---: | ---: | ---: |
  | Open to editable canvas | `46.33 ms` | `45.94 ms` | −0.8% | `49.89 ms` | **+8.6%** |
  | Stroke + frame | `0.175 ms` | `0.173 ms` | −1.1% | `0.182 ms` | +5.2% |
  | Zoom / scroll frame | `0.099 ms` | `0.100 ms` | +1.0% | `0.100 ms` | 0.0% |
  | PNG export | `21.43 ms` | `21.24 ms` | −0.9% | `20.99 ms` | −1.2% |

  | Typical document | Before | After | Change | Display P3 | Change from sRGB |
  | --- | ---: | ---: | ---: | ---: | ---: |
  | Open to editable canvas | `8.06 ms` | `8.00 ms` | −0.7% | `10.33 ms` | **+29.1%** |
  | Stroke + frame | `0.176 ms` | `0.178 ms` | +1.1% | `0.185 ms` | +3.9% |
  | Zoom / scroll frame | `0.096 ms` | `0.096 ms` | 0.0% | `0.096 ms` | 0.0% |
  | PNG export | `2.93 ms` | `2.86 ms` | −2.4% | `2.89 ms` | +0.9% |

  A document in sRGB is unchanged within the noise of the runs. For a wide-gamut document, drawing and navigating stay within the 15% of the acceptance criteria (at most +5.2%); only opening is slower, since the first frame converts the whole picture, its tab and layer thumbnails (+2.3 ms on the typical document, +3.6 ms on the large one). The conversion of a stroke's region is what the +4% to +5% of the stroke frame holds.

  **Per-tool baseline (November 27, 2026).** Development moved from WSL2 to native Ubuntu 26.04, so these numbers are **not comparable with the phase 1 table**. Compare later measurements only with results from this environment.

  Environment: `Linux ptlinux 7.0.0-44-generic #44-Ubuntu SMP PREEMPT_DYNAMIC Fri Nov  6 02:38:04 UTC 2026 x86_64 GNU/Linux`; `13th Gen Intel(R) Core(TM) i7-13700K`, `powersave` governor; `rustc 1.100.0 (0ef1bc386 2026-11-09)`; commit `f03fc24`; desktop session with other applications running.

  Reproduce with `cargo test --release --locked -p openpaintr-gui perf_baseline -- --ignored --nocapture`, which writes `target/perf/baseline.jsonl`. Keep the filter: other ignored tests rewrite versioned fixtures. Each case runs in its own process with 2 warm-ups and 10 timed runs, on the typical (`800 × 600`, 4 layers) and large (`2560 × 1440`, 8 layers) documents, with Analytical antialiasing. A frame is one headless UI update (UI, preview, compositing, and texture conversion), without tessellation or GPU upload.

  Phase 1 workloads, measured as in phase 1 (median and maximum of per-run means). The stroke now uses the default Analytical antialiasing.

  | Workload | Open to editable canvas | Stroke + frame | Zoom / scroll frame | PNG export | Peak `VmHWM` | Undo bytes per stroke |
  | --- | ---: | ---: | ---: | ---: | ---: | ---: |
  | Typical (`800 × 600`, 4 layers) | `10.17 ms` med / `11.74 ms` max | `0.15 ms` med / `0.31 ms` max | `0.11 ms` med / `0.19 ms` max | `4.48 ms` med / `5.28 ms` max | `38,676 kB` | `4,546` |
  | Large (`2560 × 1440`, 8 layers) | `124.35 ms` med / `125.39 ms` max | `0.18 ms` med / `0.19 ms` max | `0.13 ms` med / `0.13 ms` max | `56.41 ms` med / `57.57 ms` max | `250,408 kB` | `4,546` |

  Per-tool workloads (median and maximum over all timed frames; T = typical, L = large):

  | Workload | Variant | Phase | Samples | T frame ms (med / max) | L frame ms (med / max) | Peak `VmHWM` kB (T / L) | Undo bytes per entry (T / L) |
  | --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
  | `transform_layer` | nearest | preview | 100 | 6.19 / 7.15 | 72.26 / 76.33 | 43,976 / 275,916 | — |
  | `transform_layer` | nearest | commit | 10 | 7.96 / 9.00 | 111.20 / 112.16 | 43,976 / 275,916 | 1,920,128 / 14,745,728 |
  | `transform_floating` | bilinear-64x64 | preview | 100 | 10.08 / 11.08 | 100.20 / 113.15 | 40,632 / 250,540 | — |
  | `transform_floating` | bilinear-64x64 | commit | 10 | 13.10 / 13.45 | 141.51 / 144.57 | 40,632 / 250,540 | 1,920,128 / 14,745,728 |
  | `rotate_zoom` | nearest | preview | 100 | 6.35 / 7.44 | 72.64 / 77.85 | 45,588 / 275,992 | — |
  | `rotate_zoom` | nearest | commit | 10 | 8.31 / 8.98 | 115.22 / 118.73 | 45,588 / 275,992 | 1,920,128 / 14,745,728 |
  | `gradient` | linear | preview | 100 | 24.55 / 26.16 | 211.23 / 227.54 | 47,820 / 250,228 | — |
  | `gradient` | linear | commit | 10 | 28.09 / 28.72 | 279.31 / 289.76 | 47,820 / 250,228 | 7,680,064 / 58,982,464 |
  | `gradient` | conical | preview | 100 | 32.39 / 45.69 | 272.25 / 298.53 | 47,748 / 250,324 | — |
  | `gradient` | conical | commit | 10 | 35.70 / 36.93 | 336.74 / 342.60 | 47,748 / 250,324 | 7,680,064 / 58,982,464 |
  | `shape_star` | star5 | preview | 100 | 3.76 / 6.39 | 54.38 / 75.25 | 41,632 / 250,696 | — |
  | `shape_star` | star5 | commit | 10 | 9.15 / 9.90 | 124.53 / 125.97 | 41,632 / 250,696 | 1,797,536 / 13,509,632 |
  | `shape_freeform` | spiral | preview | 600 | 4.33 / 9.29 | 59.31 / 101.45 | 43,908 / 250,380 | — |
  | `shape_freeform` | spiral | commit | 10 | 11.42 / 12.42 | 151.64 / 158.63 | 43,908 / 250,380 | 2,452,528 / 18,414,576 |
  | `text` | 24px | typing | 140 | 3.29 / 3.77 | 44.92 / 46.88 | 43,172 / 250,960 | — |
  | `text` | 24px | commit | 10 | 5.92 / 6.12 | 86.97 / 87.46 | 43,172 / 250,960 | 20,752 / 21,056 |
  | `text` | 96px | typing | 140 | 11.19 / 17.54 | 53.21 / 70.08 | 55,464 / 250,664 | — |
  | `text` | 96px | commit | 10 | 19.65 / 20.23 | 100.30 / 101.83 | 55,464 / 250,664 | 203,792 / 204,944 |
  | `text` | 240px | typing | 140 | 44.05 / 55.52 | 96.73 / 148.99 | 117,096 / 250,712 | — |
  | `text` | 240px | commit | 10 | 55.40 / 55.86 | 190.56 / 191.64 | 117,096 / 250,712 | 524,832 / 1,156,192 |
  | `bucket` | contiguous | click | 10 | 20.86 / 21.89 | 173.32 / 174.82 | 41,600 / 250,540 | 1,920,128 / 14,745,728 |
  | `bucket` | contiguous | refresh | 10 | 4.92 / 5.05 | 86.13 / 86.32 | 41,600 / 250,540 | — |
  | `bucket` | global | click | 10 | 4.69 / 4.78 | 35.68 / 36.14 | 41,132 / 250,640 | 1,920,128 / 14,745,728 |
  | `bucket` | global | refresh | 10 | 4.62 / 4.93 | 86.15 / 87.44 | 41,132 / 250,640 | — |
  | `magic_wand` | default | click | 10 | 7.88 / 8.09 | 74.32 / 74.73 | 39,924 / 250,800 | 256 / 256 |
  | `magic_wand` | default | refresh | 10 | 0.51 / 0.53 | 0.96 / 0.99 | 39,924 / 250,800 | — |
  | `clone_stamp` | default | start | 10 | 0.19 / 0.24 | 1.04 / 1.11 | 44,880 / 276,292 | — |
  | `clone_stamp` | default | stroke | 100 | 0.14 / 0.22 | 0.27 / 0.39 | 44,880 / 276,292 | — |
  | `clone_stamp` | default | release | 10 | 0.15 / 0.23 | 0.33 / 0.35 | 44,880 / 276,292 | 80,128 / 237,152 |
  | `layer_opacity` | default | drag | 100 | 2.43 / 2.61 | 43.16 / 45.07 | 39,744 / 250,808 | 128 / 128 |
  | `thumbnails` | after-stroke | refresh | 100 | 2.12 / 2.38 | 40.40 / 43.55 | 39,560 / 250,300 | — |
  | `save_dialog` | pdn-1 | encode | 10 | 12.23 / 15.16 | 105.15 / 106.38 | 43,040 / 269,976 | — |
  | `save_dialog` | pdn-5 | encode | 10 | 13.58 / 14.52 | 117.01 / 118.76 | 42,236 / 270,060 | — |
  | `save_dialog` | pdn-9 | encode | 10 | 13.73 / 14.13 | 118.15 / 127.03 | 42,108 / 269,808 | — |
  | `save_dialog` | png-none | encode | 10 | 8.24 / 8.42 | 111.29 / 114.56 | 26,388 / 250,432 | — |
  | `save_dialog` | png-fast | encode | 10 | 5.13 / 5.46 | 82.69 / 88.00 | 26,476 / 250,552 | — |
  | `save_dialog` | png-balanced | encode | 10 | 7.27 / 7.45 | 97.61 / 112.08 | 26,596 / 250,816 | — |
  | `save_dialog` | png-high | encode | 10 | 7.90 / 8.44 | 96.88 / 101.91 | 26,788 / 250,800 | — |
  | `pdn_open` | default | open | 10 | 10.62 / 10.73 | 124.39 / 135.55 | 39,876 / 250,528 | — |
  | `pdn_save` | default | save | 10 | 8.69 / 9.28 | 89.07 / 96.72 | 41,320 / 258,540 | — |
  | `png_export` | default | export | 10 | 4.50 / 4.76 | 56.78 / 59.08 | 25,816 / 250,552 | — |

  Reading the table:

  - Layers are uniform, as in phase 1, so encoding times are favorable. `transform_layer`, `rotate_zoom`, and `clone_stamp` use a patterned top layer.
  - `layer_opacity` and `save_dialog` call the work their control triggers instead of locating the widget. Each `save_dialog` sample is one re-encoding with its preview.
  - Shape previews grow during the drag, so their maximum is well above the median.
  - `VmHWM` includes document setup. Undo bytes are the history's own estimate (plan item 3.2).

  **Zero-copy pixels (plan item 2.1, November 27, 2026).** Same environment and method, comparing commit `07e58e2` with `53c5107`; compare these columns only with each other. Large document unless noted, median milliseconds; output is byte-identical.

  | Measurement | Before | After |
  | --- | ---: | ---: |
  | Open to editable canvas | `125.69` | `111.37` |
  | PNG export | `56.95` | `49.44` |
  | Layer opacity drag frame | `43.90` | `36.69` |
  | Thumbnail refresh after a stroke | `41.21` | `34.02` |
  | Peak `VmHWM`, open case | `249,888 kB` | `250,312 kB` |
  | Importing and exporting an `8000 × 8000` RGBA PNG (CLI) | `870.4` | `578.9` |
  | Peak resident memory of that conversion | `755,232 kB` | `505,616 kB` |

  **Affine resampling (plan item 2.2, November 27, 2026).** Same environment, comparing commit `cfa709b` with `35d85e7`: the middle of the median frame times from three rounds that alternated both builds, in milliseconds (typical / large). Output is byte-identical.

  | Workload | Phase | Before | After |
  | --- | --- | ---: | ---: |
  | Move a whole layer (nearest) | preview | `8.45` / `84.94` | `5.18` / `59.39` |
  | Move a whole layer (nearest) | commit | `9.90` / `118.95` | `6.23` / `91.02` |
  | Move a `64 × 64` floating paste (bilinear) | preview | `14.72` / `133.02` | `2.61` / `39.37` |
  | Move a `64 × 64` floating paste (bilinear) | commit | `16.90` / `167.69` | `5.94` / `86.30` |
  | Rotate/Zoom a layer (nearest) | preview | `8.61` / `86.29` | `5.49` / `62.40` |
  | Rotate/Zoom a layer (nearest) | commit | `10.22` / `123.94` | `7.04` / `100.17` |

  **Gradient row buffer (plan item 2.3, November 27, 2026).** Same environment, comparing commit `a09c138` with `780da0c`: the middle of three alternating rounds of five timed runs, in milliseconds (typical / large). Output is byte-identical.

  | Gradient | Phase | Before | After |
  | --- | --- | ---: | ---: |
  | Linear | preview | `24.51` / `206.65` | `23.73` / `201.56` |
  | Linear | commit | `27.90` / `264.06` | `26.96` / `259.69` |
  | Conical | preview | `31.61` / `264.12` | `31.42` / `262.49` |
  | Conical | commit | `34.63` / `321.67` | `34.44` / `319.00` |

  **Vector coverage mask (plan item 2.4, November 27, 2026).** Same environment, comparing commit `70acebd` with `b461071`: the middle of three alternating rounds of five timed runs, in milliseconds (typical / large). Output is byte-identical.

  | Large shape drag | Phase | Before | After |
  | --- | --- | ---: | ---: |
  | Five-point star | preview | `3.27` / `46.62` | `2.48` / `39.73` |
  | Five-point star | commit | `8.17` / `109.88` | `5.31` / `85.16` |
  | Freeform spiral | preview | `3.89` / `51.14` | `2.60` / `40.64` |
  | Freeform spiral | commit | `10.21` / `142.88` | `5.88` / `89.45` |

  **Outline text (plan item 2.5, November 27, 2026).** Same environment, comparing commit `fa069ba` with both text styles at `e003098`: the middle of two alternating rounds of five timed runs, in milliseconds (typical / large), with Analytical antialiasing. Text edges now follow the antialiasing mode, so pixels differ.

  | Text size | Phase | Before | Sharp | Smooth |
  | --- | --- | ---: | ---: | ---: |
  | `24 px` | typing | `2.81` / `38.22` | `2.07` / `36.24` | `2.11` / `36.32` |
  | `24 px` | commit | `5.09` / `73.29` | `3.95` / `70.91` | `4.01` / `70.81` |
  | `96 px` | typing | `10.87` / `46.40` | `2.20` / `36.50` | `2.58` / `36.94` |
  | `96 px` | commit | `18.96` / `86.92` | `4.18` / `71.60` | `4.83` / `71.40` |
  | `240 px` | typing | `43.74` / `89.96` | `2.41` / `36.87` | `4.14` / `39.05` |
  | `240 px` | commit | `54.53` / `174.07` | `4.43` / `71.89` | `6.10` / `75.35` |

  At `240 px` on the typical document, peak `VmHWM` fell from `117,602 kB` to about `46,500 kB`.

  **Incremental thumbnails (plan item 2.6, November 27, 2026).** Same environment, comparing commit `d097a62` with `cbc77db`: the middle of three alternating rounds of five timed runs, in milliseconds (typical / large).

  | Measurement | Before | After |
  | --- | ---: | ---: |
  | Thumbnail refresh frame after a stroke | `1.84` / `33.58` | `0.12` / `0.14` |
  | Open to editable canvas | `9.54` / `109.22` | `7.81` / `75.54` |
  | Layer opacity drag frame | `1.94` / `35.03` | `1.96` / `34.97` |

  **Save size estimate off the UI thread (plan item 2.7, November 27, 2026).** Same environment, comparing commit `69aa009` with `8a880f6`, large document, five timed runs, in milliseconds. The `save_dialog` case now times opening the dialog and every frame while the estimate runs on a worker thread; before, each change of setting blocked the interface for the whole encoding.

  | Format | Before: blocked per change | After: opening the dialog | After: frame (median / max) |
  | --- | ---: | ---: | ---: |
  | PDN, level 1 | `99.35` | `12.08` | `0.24` / `0.48` |
  | PDN, level 9 | `116.56` | `12.07` | `0.24` / `0.47` |
  | PNG, no compression | `101.09` | `12.02` | `0.21` / `0.38` |
  | PNG, high compression | `83.15` | `11.81` | `0.25` / `0.78` |

  Opening the dialog copies the document, so its peak `VmHWM` on the PDN case rose from `270,304 kB` to `394,460 kB`.

  Plan items 3.1 to 3.4 change what undo history stores. Before and after, three alternating rounds of 5 runs on the same machine (median of the round medians):

  | Case | Undo entry, typical (bytes) | Undo entry, large (bytes) | Time, typical (ms) | Time, large (ms) |
  | --- | --- | --- | --- | --- |
  | Gradient commit | `7,680,064` → `1,920,128` | `58,982,464` → `14,745,728` | `25.07` → `23.81` | `224.98` → `207.01` |
  | Layer transform commit | `1,920,128` → `1,920,128` | `14,745,728` → `14,745,728` | `4.77` → `4.82` | `58.95` → `60.05` |
  | Rotate/Zoom commit | `1,920,128` → `1,920,128` | `14,745,728` → `14,745,728` | `5.54` → `5.68` | `68.01` → `68.97` |
  | Floating paste commit, 64×64 | `1,920,128` → `33,936` | `14,745,728` → `40,256` | `4.25` → `4.42` | `52.76` → `50.87` |
  | Star shape commit | `1,797,536` → `1,351,360` | `13,509,632` → `10,311,928` | `3.54` → `3.41` | `50.86` → `52.97` |
  | Bucket fill, contiguous | `1,920,128` → `1,920,128` | `14,745,728` → `14,745,728` | `21.22` → `20.99` | `176.70` → `173.48` |
  | Bucket fill, global | `1,920,128` → `1,920,128` | `14,745,728` → `14,745,728` | `4.62` → `4.80` | `35.14` → `36.93` |
  | Brush stroke (time per frame) | `4,546` → `2,264` | `4,546` → `2,264` | `0.15` → `0.15` | `0.17` → `0.17` |
  | Clone Stamp, release | `80,128` → `80,128` | `237,152` → `237,152` | `0.16` → `0.13` | `0.34` → `0.28` |
  | Clone Stamp, stroke start | — | — | `0.19` → `0.14` | `1.02` → `0.16` |

  Gradient entries on the large document fall from about 59 MB to 14.7 MB, and the entry for a 64×64 paste from 14.7 MB to about 40 kB. A bucket fill of a uniform layer changes every pixel, so its entry still keeps one copy of the layer; a small fill keeps only its rectangle. All open documents now share one history budget.

  Plan items 4.2 to 4.4, large document (2560×1440, 8 layers), median frame or action time in ms; three alternating rounds of 3 runs on an i7-13700K (8 performance and 8 efficiency cores, 24 threads). "Before" precedes item 4.2; "1 thread" includes 4.2 and 4.3; the other columns add 4.4. The global bucket fill was measured again, in two rounds, after a fix to its parallel loop:

  | Case | Before | 1 thread | 2 | 4 | 8 | All |
  | --- | --- | --- | --- | --- | --- | --- |
  | Open PDN | `76.33` | `76.57` | `60.51` | `52.11` | `48.58` | `46.81` |
  | Export PNG | `48.58` | `48.63` | `33.94` | `24.65` | `21.21` | `19.55` |
  | Transform layer, preview frame | `60.32` | `35.71` | `19.50` | `11.92` | `10.17` | `7.81` |
  | Rotate/Zoom, preview frame | `63.61` | `39.66` | `23.87` | `14.48` | `12.18` | `8.58` |
  | Floating paste 64×64, preview frame | `39.23` | `0.31` | `0.31` | `0.32` | `0.32` | `0.31` |
  | Gradient linear, preview frame | `202.29` | `180.37` | `94.02` | `50.26` | `28.43` | `20.36` |
  | Gradient conical, preview frame | `261.82` | `237.33` | `123.37` | `64.97` | `35.69` | `25.91` |
  | Star shape, preview frame | `39.12` | `3.93` | `3.36` | `2.98` | `2.81` | `2.97` |
  | Freeform shape, preview frame | `40.10` | `4.46` | `3.90` | `3.54` | `3.62` | `4.00` |
  | Text 24 px, typing frame | `37.38` | `0.18` | `0.17` | `0.18` | `0.19` | `0.18` |
  | Transform layer, commit | `60.60` | `59.78` | `33.60` | `20.04` | `15.11` | `15.01` |
  | Gradient linear, commit | `207.44` | `214.97` | `115.19` | `64.89` | `41.53` | `31.40` |
  | Star shape, commit | `52.63` | `50.97` | `35.55` | `26.12` | `22.50` | `20.63` |
  | Bucket global, click | `36.99` | `37.09` | `21.87` | `12.66` | `8.40` | `6.85` |
  | Redraw after a bucket fill | `39.33` | `39.53` | `23.78` | `15.69` | `11.90` | `10.27` |
  | Bucket contiguous, click | `173.08` | `174.20` | `185.87` | `186.22` | `185.59` | `186.53` |
  | Magic Wand, click (contiguous) | `73.05` | `72.62` | `71.25` | `70.92` | `71.37` | `71.08` |

  The same on the typical document (800×600, 4 layers):

  | Case | Before | 1 thread | 2 | 4 | 8 | All |
  | --- | --- | --- | --- | --- | --- | --- |
  | Open PDN | `7.79` | `7.85` | `7.20` | `7.76` | `6.65` | `6.43` |
  | Export PNG | `4.05` | `4.02` | `3.28` | `3.03` | `2.93` | `2.64` |
  | Transform layer, preview frame | `5.27` | `4.68` | `2.56` | `1.53` | `1.55` | `1.42` |
  | Rotate/Zoom, preview frame | `5.63` | `5.16` | `2.77` | `1.67` | `1.21` | `1.37` |
  | Floating paste 64×64, preview frame | `2.70` | `0.28` | `0.30` | `0.29` | `0.30` | `0.29` |
  | Gradient linear, preview frame | `23.62` | `23.39` | `12.46` | `6.97` | `3.83` | `2.67` |
  | Gradient conical, preview frame | `31.34` | `30.65` | `16.36` | `8.74` | `5.05` | `3.29` |
  | Star shape, preview frame | `2.48` | `0.65` | `0.64` | `0.71` | `0.73` | `0.57` |
  | Freeform shape, preview frame | `2.55` | `0.73` | `0.65` | `0.77` | `0.78` | `0.74` |
  | Text 24 px, typing frame | `2.29` | `0.16` | `0.16` | `0.23` | `0.16` | `0.16` |
  | Transform layer, commit | `4.91` | `5.05` | `2.97` | `1.78` | `1.83` | `1.95` |
  | Gradient linear, commit | `23.86` | `24.44` | `13.05` | `7.17` | `4.26` | `2.96` |
  | Star shape, commit | `3.34` | `3.37` | `2.90` | `2.86` | `2.16` | `2.09` |
  | Bucket global, click | `4.83` | `4.82` | `3.08` | `2.04` | `1.36` | `1.10` |
  | Redraw after a bucket fill | `2.26` | `2.23` | `1.66` | `1.29` | `1.48` | `1.11` |
  | Bucket contiguous, click | `20.90` | `21.07` | `22.46` | `22.57` | `22.60` | `22.36` |
  | Magic Wand, click (contiguous) | `7.76` | `7.76` | `7.66` | `7.79` | `7.83` | `7.73` |

  Longest preview frame on the large document, ms (median of the rounds), before → all threads: transform layer `66.8` → `15.6`; rotate/zoom `67.0` → `16.2`; floating paste 64×64 `40.5` → `0.4`; gradient linear `205.8` → `27.5`; gradient conical `263.7` → `30.1`; star shape `43.0` → `9.2`; freeform shape `45.7` → `11.4`; text 24 px `38.6` → `0.3`.

  Peak memory changes by about 1 MB or less on the large document. Magic Wand and contiguous bucket fills run on one thread; the contiguous bucket fill measured about 7% slower (`175` → `187` ms) in the build with item 4.4, although its algorithm did not change, with the same result when pinned to one performance core.

  **Copy-on-write layers** (architecture plan item 6.1). Layers share their pixel buffer with snapshots, duplicates, and other empty layers until one is written. Median of three alternating rounds of the benchmark, both builds compiled with one codegen unit (`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`), large document (`2560 × 1440 × 8`) unless noted, ms:

  | Case | Before | After |
  | --- | --- | --- |
  | Document snapshot | `8.61` | `0.0014` |
  | Duplicate a layer | `2.48` | `0.0006` |
  | Add an empty layer | `2.11` | `0.0002` |
  | Open the save dialog | `11.78` | `0.029` |
  | First stroke on a shared layer, which copies it | `0.30` | `1.36` |
  | Layer opacity, drag frame | `5.98` | `5.92` |
  | Transform layer, preview frame | `7.99` | `7.17` |
  | Gradient linear, preview frame | `19.28` | `19.17` |
  | Text 240 px, commit (`800 × 600 × 4`) | `1.44` | `1.91` |

  Peak memory: `350` → `244` MB with four duplicated and four new layers, and `386` → `302` MB while the PDN save dialog is open. History memory per entry is the same in all 32 cases that report it. Saving a PDN stays about 5 ms (6%) slower with one codegen unit (`79.6` → `84.8` ms). Reading each layer's pixels once while encoding removed the difference in link-time optimized builds (`78.1` → `77.4` ms), which the release profile does not use. The text commit on the typical document stays about 0.4 ms slower, without a layer copy; its cause was not found.

  In the default release profile, which splits each crate into 16 codegen units, the same builds measured some compositing-heavy frames 9% to 30% slower after the change, for example layer opacity `6.99` → `8.22` ms and layer transform preview `7.05` → `9.15` ms. With one codegen unit or link-time optimization the two builds match, so the difference comes from how the compiler lays the code out, not from sharing. The release profile now uses one codegen unit.

  **File format registry** (architecture plan item 6.6). Median of three alternating rounds, large document (`2560 × 1440 × 8`), before → after, ms: open PDN `50.17` → `48.26`, save PDN `85.61` → `80.61`, export PNG `19.74` → `19.63`, open the save dialog `0.03` → `0.03`. On the typical document (`800 × 600 × 4`): `7.40` → `7.22`, `9.16` → `8.93`, and `2.62` → `2.82` (runs from `2.6` to `4.0`). Peak memory changes by 1 MiB or less.
## Phase 4B — Layers card in place of the Layers menu

Requested by the project owner and approved, with its [mockup](mockups/layers-card-4b.png), on November 30, 2026. Signed off by the project owner on November 30, 2026. It closes phase 4 and comes before the post-phase 5 redesign because it only moves existing commands.

- [x] **Layers card.** Remove the **Layers** menu and reach every command it had from the layers card on the right, with the mouse and with the keyboard.
  - *Menus in the card.* A right click on a layer selects it and opens a menu with all the layer commands and their shortcuts, grouped as the old menu was, plus **Rename layer**. The same menu opens from a **⋯** button in the card's header, and with `Shift+F10` while the card has focus; the arrows and `Enter` go through it. The window toolkit has no Menu key, so the project owner accepted the item without it on November 30, 2026. A geometry button in the card's bar opens Flip Horizontal, Flip Vertical, Rotate 180°, and Rotate/Zoom.
  - *Image menu.* The same four layer geometry commands also appear in a **Layer** submenu of the **Image** menu.
  - *Rename.* `Ctrl+click` on a layer's name edits it in place: `Enter` confirms, `Esc` cancels, and a change is one history entry. `F2` does the same while the card has focus. A double click keeps opening Layer Properties, and `Ctrl+click` on the thumbnail stays free for Photoshop's selection from the layer's alpha.
  - *Keyboard.* A click in the card, or `F7` anywhere, gives it focus, shown by an outline. While it has focus, the arrows go to the layer above or below, `Home` and `End` to the top or bottom layer, `Ctrl+↑` and `Ctrl+↓` move the layer, `Ctrl+Shift+↑` and `Ctrl+Shift+↓` move it to the top or bottom, `Space` toggles visibility, `Enter` opens the properties, `Insert` and `Delete` add and delete layers, and `Esc` gives focus back to the canvas. Global shortcuts such as `Ctrl+Z` keep working while the card has focus.
  - *Not in this item.* Photoshop's gestures in the layers panel (`Alt+click` on the eye to show only that layer, `Alt+drag` to duplicate, dragging to the trash to delete, `Ctrl+click` on the thumbnail to select the layer's alpha, which must then offer Feather) are a later item. Dropping a file from the desktop on the card to import it depends on **Desktop and support**.

  **Acceptance criteria** — Each of the 19 commands of the old Layers menu runs from the card with the mouse and with the keyboard, and the four geometry commands also run from **Image → Layer**. Existing global shortcuts and the user's customizations keep working, including while the card has focus. Panel shortcuts and the rename gesture have stable identifiers, can be changed, are in [`shortcuts.schema.json`](shortcuts.schema.json), and are mapped in the Paint.NET and Adobe profiles. Nothing in the card leaves the panel's 246 px. Renaming is one history entry that undo restores. New text has keys in every bundled catalog. Headless tests drive the menus, the keys, and the rename. *Crates:* `gui`. *Rules:* B3, B4, C4, C7, D1, D6, F1, F3, F4.

## Phase 4C — Liquid Glass workspace

Requested by the project owner on December 2, 2026, with a reference image of the three states of the Layers and History dock. It changes only the interface: the canvas becomes the whole window, and everything else floats over it. Signed off by the project owner on December 2, 2026, with the tool golden test recorded again because the larger canvas changes the scroll offsets it records.

- [x] **Liquid Glass workspace.** One material for the window's bars, the dock, menus, popups, and dialogs: a translucent tint (80% over the canvas, 85% for the window's chrome), a lit border brightest at the top (`rgba(255,255,255,0.12)` to `0.18`), a soft shadow (`0 10 30 rgba(0,0,0,0.25)`), and a faint violet glow (`0 0 20 rgba(120,90,255,0.20)`).
  - *Window.* The window's background is a deep gradient, never a flat gray. The title bar is 42 px of glass with the brand at the left. The toolbar, the color ribbon, the tool rail, and the status bar are separate floating bars with a 12 px radius and an 8 px gap from the window's edges. Dialogs have an 18 px radius and menus 12 px. The fixed right-hand inspector is gone: the canvas takes its 246 px. The full Layers panel is 272 px wide, which replaces phase 4B's 246 px limit; on a narrow canvas it shrinks to stay inside it.
  - *Dock.* A bar with the Layers and History buttons floats over the canvas's right side. Hidden by default, only that bar shows. When the pointer enters it, a 52 px content bar grows out of its left side, showing the layers' thumbnails (the active one ringed) or the history's icons (the current state ringed, redo states dimmed), and stays while the pointer is over either bar; 300 ms after the pointer leaves, it collapses. A click on a mode opens its full panel, which grows from the same bar to the left and never moves; a click elsewhere closes it unless it is pinned. A pinned panel stays until its ✕, unpinning, or `Esc` with the pointer over it. The content bar and the mode bar are one outline whose junctions curve inward. Opening takes 180 ms (fade in, slide 12 px, scale 0.98 to 1); closing takes 120 ms.
  - *Through the glass.* Over the image, the dock shows a blurred, 1.3× saturated copy of it, refreshed with the tab thumbnail. The blur is three box passes over a 48-texel copy, an approximation of a 24 px backdrop blur.
  - *Shortcuts.* `F7` (both profiles) opens the Layers panel and gives it focus, as before. **History panel** (`view.history_panel`) toggles the History panel: `F6` in the Paint.NET profile, unbound in the Adobe one, which has no default. Both are also in **View**.
  - *Not in this item.* The operating system's own blur behind the window (Mica on Windows, vibrancy on macOS) needs a new dependency (rule A3) and the project owner's decision; the window's chrome is opaque over its gradient instead. A blurred backdrop for dialogs and menus, which float over the interface rather than the image. Photoshop's mouse gestures on panels (double-click a panel's tab to collapse it, drag to dock) wait for movable panels.

  **Acceptance criteria** — The canvas spans the window between the tool rail and the window's right gap whatever the dock shows, and the dock stays inside the canvas's visible area. Hover opens the minimal bar, leaving collapses it after 300 ms, a click opens the full panel, an outside click closes it unless pinned, and the ✕, unpinning, and `Esc` close it. Clicking a thumbnail selects that layer and clicking a history icon goes to that state, each in one step. Every Layers card command, key, menu, and gesture of phase 4B keeps working in the full panel. New text has keys in every bundled catalog, the new action is in [`shortcuts.schema.json`](shortcuts.schema.json) and both profiles, and headless tests drive the three states. *Crates:* `gui`. *Rules:* B3, B4, C4, C7, D1, D6, F1, F3, F4.

## Phase 4D — Contributions from pull requests #3 and #4

Two pull requests by Marcus Vinicius Soares, accepted by the project owner on December 3, 2026, after their conflicts with `main` were resolved and the parts written for the interface before phase 4C were adapted. Obrigado Shmoo pelos PR's.

- [x] **Safety and hot paths (pull request #4).** Opening a PDN checks `MAX_IMAGE_SIDE` before it allocates. A truncated TIFF/EXIF directory entry no longer reads past the end. JPEG and TIFF decode the bytes they already read instead of reading the file a second time. `Document::remap` (resize, canvas size, orthogonal turns) works row by row in parallel. An affine transform with a zero scale samples nothing instead of the pixel at the origin. Undoing or redoing a layer insertion, removal, or merge checks the total layer limit before it takes the layer from the history entry, so a refused step can be tried again; the refusal is the core's localized `error.total-layer-limit`. Applying an operation swaps the layer's pixels instead of copying them. A 4×4 SSAA gradient evaluates and previews only the selection's bounds. A stroke keeps its dirty bounds without a list of points. Dragging a gradient, line, shape, or canvas corner repaints only when the dragged value changes.
- [x] **Annotation and indicator shapes (pull request #3).** Thirteen shapes join the Shapes tool, which now has 39: *Indicators and pointers* (pointing hand, pointer cursor, location pin, target), *Arrows* (curved, bent, U-turn), and *Annotations and symbols* (X mark, prohibition, warning triangle, thought callout, starburst, curly brace). Their geometry lives once in `openpaintr-engine/src/shape_paths.rs`, behind a `PathSink` that both the rasterizer and the interface's previews trace, and takes its trigonometry from `openpaintr_core::math` (rule A7). A grid picker grouped by family replaces the shape list in the toolbar and also opens from the Shapes button of the tool rail, whose icon follows the chosen shape.
- [x] **Pasting a larger image (pull request #3).** When the clipboard's image is larger than the canvas, **Paste** and **Paste into New Layer** ask whether to expand the canvas, keep its size, or cancel, with a **Don't ask next time** box. **Preferences → Canvas → Paste larger image** keeps the choice (`paste_resize` in `settings.json`, *Ask* by default). Into a new layer, the expansion and the layer are one history entry. A floating paste expands the canvas as its own entry first, as Paint.NET records **Expand Canvas** before **Paste**. An image whose expansion would pass the canvas limit is pasted without expanding, with the `clipboard-image-too-large` notice.
- [x] **Collapsible tool rail (pull request #3).** **View → Tools panel** (`view.tools_panel`: `F5` in the Paint.NET profile, as its Tools window; unbound in the Adobe one, which has no default) collapses the tool rail to a 46 px strip whose only button expands it again. The pull request's collapsible right-hand panel was left out, because phase 4C replaced that panel with the Layers and History dock, which closes on its own; its button inside the open rail was left out too, because the tool golden test's pointer lands on it.
- [x] **Desktop entry on Linux (pull request #3).** The window's application id is `openpaintr`, set by the Linux platform module (rule A6), and the desktop entry declares the same `StartupWMClass`, so GNOME shows the program's icon and can pin it to the dash.
  - *Not in this item.* Photoshop opens a tool group's flyout with a right click on its button whatever the active tool; here the shape flyout opens on a right click or a second click only while Shapes is active. Registering that gesture in the mouse shortcut system waits for tool groups on the rail.

  **Acceptance criteria** — The four verification commands pass. Every earlier shape and tool golden hash is unchanged; the new shapes have golden hashes under both antialiasing modes. New text has keys and placeholders in every bundled catalog, and `view.tools_panel` is in [`shortcuts.schema.json`](shortcuts.schema.json) and both profiles. Headless tests drive the picker, the paste prompt and setting, the canvas limit, undo after an expansion, and the tool rail. *Crates:* `core`, `codecs`, `engine`, `gui`. *Rules:* A6, A7, B1, B3, B4, C4, C7, D1, D6, F1, F2, F3, F4.

  Pull request #4 changed performance-critical paths without the before and after numbers that rule F2 asks for. The project owner waived them on December 19, 2026: later optimizations changed the same code, so a comparison today would say little.

