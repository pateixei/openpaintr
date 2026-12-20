# OpenPaintR Roadmap

**Status** — Approved on November 25, 2026. Last updated on December 19, 2026, when partly delivered items were split: what is done is marked complete, and each pending part is an item of its own.

The first GitHub publication uses **OpenPaintR** as the project name and `openpaintr` as the executable. Phases 1 and 2 are complete. Phase 3 tools are implemented. In phase 4, color profiles and most file formats are delivered. In phase 5, the operation registry, 11 of the 13 adjustments, the plugin engine on the CPU, and 38 of the 48 effects are delivered. The items marked `[ ]` are what remains. [GitHub repository](https://github.com/pateixei/openpaintr)

The roadmap starts with a Linux baseline and a layered PDN editing and saving workflow. Human usability (SUS) and broader layout redesign decisions run after phase 5 once adjustments and `.openpdnr-plugin` effects are integrated into the workspace. Later phases cover selection, tools, transforms, color profiles, broader format support, desktop integration, performance, and the 13 adjustments and 48 effects shown in Paint.NET 5.2. Milestones specify dependencies and acceptance criteria.

OpenPaintR creates images, opens PNG and PDN, exports PNG, and supports brush and eraser strokes, zoom, layers, visibility, opacity, and undo and redo. PDN import preserves layer properties, including blend modes. Phase 1 records the Paint.NET 5.2 round-trip and compositing results. [Current capabilities](readme-detailed.md)

**Interoperability.** Store editable documents in interchange formats. Validate PDN exclusively against **Paint.NET 5.2** (relying on Paint.NET's own backward compatibility rather than testing older installations) and PSD with Adobe Photoshop. Record preserved features in the acceptance criteria.

**Antialiasing.** Lines, curves, strokes, fills, and selections support **Analytical / Distance-Field AA** (default, 256-level continuous coverage) and **4×4 SSAA**, selectable in global application settings (**Settings → Antialiasing**) for both previews and pixels committed to the layer.

**Plugins and effects.** Implement all **Effects** menu entries as portable, cross-platform `.openpdnr-plugin` packages with WebAssembly, optional WGSL shaders, and a declarative UI. Use the public API available to third-party authors through the minimal `openpdnr-plugin-sdk`. [Plugin architecture](plugin-architecture.md) · [Extensibility guide](extensibility.md)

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

## Phase 4 — Color, formats, desktop integration, and performance

By the project owner's decision, **Common formats** comes before **Color and metadata**: it builds on the file format registry, and metadata such as EXIF orientation and color profiles stays partial until the latter.

- [x] **File format registry.** Put every file format behind one codec interface and registry in a headless crate, so that adding a format means writing one module and registering it. Formats declare their capabilities and save options; the interface, the command line, and background file work learn about them from the registry; files are recognized by their content; and saving warns about what a format cannot keep. PDN and PNG move behind it without changing their output ([design note](codec-design.md), architecture plan item 6.6). **Common formats**, **Additional formats**, and PSD build on it.
- [x] **Common formats.** Complete PNG options and the read/write matrix for JPEG, BMP/DIB/RLE, GIF, TGA, and TIFF. Test palettes, transparency, quality, compression, and metadata where supported. Define handling for animated formats, including GIF and APNG. Credit the libraries, fonts, and licenses in an **About** window ([approved design](common-formats-design.md)). Offer every format in **Save As**, protecting what a file does not keep.
- [x] **Color and metadata.** Add Color Profile to the Image menu with assignment and conversion for sRGB, Adobe RGB, Display P3, ProPhoto RGB, and imported ICC/ICM profiles. Preserve profiles, print resolution, and metadata in formats that support them. Cover PNG text, EXIF orientation, and CICP. Evaluate HDR-to-SDR conversion on import for relevant codecs. No information in a file is removed ([approved design](color-metadata-design.md)). Steps 1 to 3 signed off by the project owner; step 4 (conversion on paste and import, CICP, HDR evaluation) signed off on December 17, 2026, with the HDR evaluation in the [design](color-metadata-design.md#hdr-evaluation).
- [x] **Saving: responsive file dialogs.** Signed off by the project owner on November 30, 2026. Fixes the [known bug](#known-bugs): no file dialog is awaited on the interface's thread. This covers opening, importing, saving, exporting, and the palette dialogs. While a dialog is open, the document it was opened for cannot be changed or closed, and a second dialog cannot be opened.
- [ ] **Saving: format in the options dialog.** Requested by the project owner and approved on November 29, 2026. The system file dialog does not tell the program when its filter changes, so it offers a single filter of supported formats, used for the name and folder. The save options dialog gains a **Format** choice that changes the extension of the shown path at once, with the options and losses. An extension typed in the name chooses the initial format. A new name that exists asks to confirm replacing it.

  **Acceptance criteria** — Choosing each format changes the extension, options, and listed losses, and the file written has that format. No existing file is replaced without confirmation. Text has keys in every bundled catalog. Tests drive the dialog without the system dialog. *Crates:* `gui`. *Rules:* B3, B4, D1, D5, D7, F1, F3.

- [ ] **Saving: layer alert.** Requested by the project owner and approved on November 29, 2026. In **Save** and **Save As**, saving a document of more than one layer in a format without layers asks first: **Save as Paint.NET file** (same name, `.pdn`, confirming a replacement), **Continue** (the document stays unsaved), or **Cancel**. **Export** shows no alert.

  **Acceptance criteria** — The alert appears only in the cases above, and each of its answers does what it says, also when saving from the prompt shown on closing. No existing file is replaced without confirmation. Text has keys in every bundled catalog. Tests drive the alert without the system dialog. *Crates:* `gui`. *Rules:* B3, B4, D1, D5, D7, F1, F3.

- [x] **Cut and paste with soft edges.** Remove the halo left by cutting a feathered or smoothed selection and pasting it into another layer, with a **Merge** blend mode that adds opacities and a hidden layer of cut edges for programs without it ([design](merge-mode-design.md)). Signed off by the project owner on November 29, 2026, with the [limitations](merge-mode-design.md#known-limitations) listed there.
- [x] **Additional formats: WebP, DDS, JPEG XL, and JPEG XR.** Read and write support through JFLib 0.2.2, with each codec's variants, options, and round-trip criteria in the approved [design](additional-formats-design.md). Signed off by the project owner on December 10, 2026: Paint.NET 5.2 opens its own reference files in OpenPaintR within the stated tolerances, and opened all 50 test files OpenPaintR wrote without a warning. [v5 file formats](https://paint.net/doc/latest/index.html)
- [ ] **Additional formats: AVIF.** Read and write `.avif`. Left out by the project owner's decision of December 10, 2026 ([design, decision 6](additional-formats-design.md#decisions)), because JFLib's AVIF reader pulls in its HEVC decoder. It resumes when JFLib makes HEVC optional or the project owner decides otherwise.
- [ ] **Additional formats: HEIC/HEIF.** Read `.heic`, `.heif`, and `.hif`. Left out by the project owner's decision of December 10, 2026 ([design, decision 3](additional-formats-design.md#decisions)), for HEVC's patent pools and the wrong colors its decoder gives to files without a `colr` box.
- [ ] **Formats: check in Paint.NET 5.2.** Open in Paint.NET 5.2 the files that OpenPaintR writes in each format of **Common formats**, and record the result in the [format support matrix](#format-support-matrix), which has none yet.
- [x] **Desktop and support: what is delivered.** Signed off by the project owner on December 19, 2026. File associations on Linux, through the desktop entry and the `.pdn` MIME type of the `.deb` and `.rpm` packages; opening files dropped on the window; the light and dark themes; the settings window; and **About**, with the credits. Windows and macOS associations belong to those systems' items.
- [ ] **Printing.** Print the document through the Linux desktop's print dialog.
- [ ] **Scanner and camera.** Acquire an image from a scanner or a camera through Linux integrations.
- [ ] **Tool defaults.** Let the user choose the tool and the tool options that the program starts with, and keep them between sessions. Today, of the tool options, only the Text tool's family and rendering style are kept.
- [ ] **Help and support.** Add help, tutorials, and support and feedback links to the **Help** menu, which has only **About**.
- [ ] **Updates.** Deliver updates through a Linux distribution channel. Today each release's packages are downloaded by hand.
- [ ] **Touchscreen gestures.** Interpret raw multi-touch input on the canvas, because the window toolkit does not recognize gestures the way GTK applications do. Currently a single finger acts only as the left mouse button, and the pinch zoom that egui computes is never read. Add two-finger pinch to zoom and two-finger drag to pan, both anchored at the gesture's center; a long press as the secondary (right) button, so Paint.NET profile gestures such as the secondary color and `selection.relocate` work by touch; and two- and three-finger taps for undo and redo. Ignore strokes from additional touch points while a multi-finger gesture is active, and do not commit a stroke that turns into a gesture. Leave three- and four-finger system gestures to the compositor. Register each gesture under a stable identifier in the configurable shortcut system and `shortcuts.schema.json`, keep it distinct from keyboard and mouse identifiers, and map it in the Paint.NET and Adobe profiles. Show touch gestures on the **Mouse** tab with translation keys in every bundled catalog. Treat touchpad pinch (`Event::Zoom`) as canvas zoom when the window toolkit delivers it. Pen pressure and tilt are a separate item. This item is groundwork for future macOS and iPadOS support.

  **Acceptance criteria** — On native Ubuntu with GNOME on Wayland and on X11, with a touchscreen, pinch zooms around the fingers without jumps. Two-finger drag pans, and lifting the fingers in any order does not paint or select. A long press triggers the secondary-button action, and taps undo and redo one history entry. Single-finger painting, selection, and handle dragging behave as with the mouse. Custom touch bindings survive a restart and a schema upgrade. Automated tests feed synthetic touch event sequences and check zoom, pan, history, and the absence of stray strokes.

- [ ] **Brush engine: subpixel input, smoothing, dynamic size, and brush tips.** *Pending detailed evaluation: not approved, scope and order not fixed, and no work starts until the project owner approves it.* Proposed by the project owner on November 30, 2026, from two recommendations for a professional raster brush engine of the kind used by Krita, Clip Studio Paint, and Procreate. The first asks for a smoother stroke pipeline (input → smoothing → sampling → dab placement → geometric coverage → alpha compositing → canvas) for the current round brush. The second widens it into an architecture for many brush types: hard and soft round, airbrush, textured, bitmap, ink, calligraphy, and custom tips, each added without changing the rasterizer or the compositor, with pressure driving size, opacity, flow, rotation, and tilt, and with a future GPU path. Both reject full-canvas post-processing (FXAA, SMAA, MLAA, blur), trained models, and global supersampling: antialiasing must come from the geometric coverage of each dab and from correct alpha compositing.

  *What already meets these recommendations.* Antialiasing is local to each dab or segment, with no full-canvas post-processing or blur. The Analytical mode computes the exact area of each pixel covered by the brush edge (`half_plane_coverage`, `circle_pixel_area` in `stroke_raster.rs`), which is at least as accurate as converting a signed distance to coverage, and 4×4 SSAA samples only edge pixels. Dabs are placed at fractional positions along each segment, with the spacing remainder carried between segments. A stroke keeps the maximum coverage per pixel and always composites from the pixel's original value, so overlapping passes within one stroke do not build up, darken, or leave halos, which matches Paint.NET 5.2. Updates are incremental through dirty rectangles, and history stores only changed pixels.

  *Gaps found in a first reading of the code (not measured).*
  1. Pointer positions reach the engine as whole pixels (`Point = (u32, u32)` from `viewport.to_pixel`), so slow strokes and strokes drawn while zoomed in show steps that the antialiasing cannot remove. Even diameters are shifted by half a pixel to compensate.
  2. Consecutive pointer events are joined by straight capsules, so fast curves become polygons. There is no curve interpolation (for example centripetal Catmull-Rom with one event of latency), no uniform resampling of the path, and no optional stabilizer.
  3. The diameter is a whole number fixed for the whole stroke. There is no fractional or per-sample size, opacity, flow, or rotation, and no entry point for pen pressure.
  4. The round disk is the only tip, computed inline in the rasterizer. There is no brush-tip abstraction, mask cache, or place for textures, so a new tip today means changing the rasterizer.
  5. Spacing up to 15% draws continuous capsules and larger spacing draws dabs; in 4×4 SSAA the capsule also needs 100% hardness. Changing spacing can change the look of the edge. A capsule cannot represent a textured, bitmap, or rotated tip, so a general tip needs dabs.
  6. Soft brushes fade linearly from the hardness radius to the edge (`soft_radial_coverage`). A smoother falloff may look better but would move away from Paint.NET.
  7. Layers store straight alpha and the stroke composites each pixel directly onto the layer. There is no stroke buffer, so there is no separate flow (build-up within a stroke) and opacity (the stroke's ceiling).
  8. The per-stroke record of original pixels and coverage is a `HashMap` entry per pixel, which allocates while drawing and does not map onto a GPU.

  *Assessment of the second recommendation.* Adopt now, as part of this item:
  - **Component boundaries.** Input stays in the interface (rule B2: the engine knows no pointers). The engine receives plain samples (position as `f32`, pressure, tilt, time) and owns smoothing, interpolation, dab placement, tip masks, coverage, and compositing as separate modules (rule B3). Because the engine takes plain samples, a stroke can also be replayed by the command line and by the planned MCP server.
  - **A brush-tip interface.** A tip produces the coverage of one dab at a fractional position, size, and rotation. The round tip keeps its exact analytical coverage. Tips that are not analytical (bitmap, textured, elliptical) sample their mask with area filtering, cached per size, rotation, and subpixel phase (for example quarter-pixel steps), so that slow strokes do not jitter and the cache stays small.
  - **A stroke buffer with flow and opacity.** Dabs build coverage in a tiled stroke buffer with flow, capped at the stroke's opacity, and the buffer is composited onto the original pixels, in premultiplied alpha. The current behavior is the case of 100% flow without build-up, so the Paint.NET look stays available and remains the default in the Paint.NET profile. Tiles replace the per-pixel map and are reused between strokes, so drawing allocates little.

  Adapt:
  - **Textures.** A texture multiplies the tip's coverage and is sampled in canvas coordinates rather than per dab, so it does not slide with the brush. Edge antialiasing comes from the tip's shape, and the texture's own detail (charcoal, chalk, dry brush) is not smoothed.
  - **GPU.** Keep the tip, coverage, and compositing steps as pure functions over tiles so that a later WGSL version is possible, but add no GPU dependency to the engine now: rule A2 keeps rendering crates out of the engine, and rule A3 needs the project owner's approval for any new dependency. The recommendation names OpenGL, Vulkan, DirectX, Metal, and WebGPU; the project already plans `wgpu` for plugins, which covers Vulkan, DirectX 12, and Metal, so a GPU brush path should reuse it rather than target each API.

  Defer to separate items:
  - **Brush types and presets.** Paint.NET 5.2 has only the round brush with hardness. Airbrush, ink, calligraphy, textured, bitmap, and custom brushes go beyond Paint.NET parity, which the roadmap reaches first, and need their own item: a preset format and its storage (rule D6), names with translation keys (rule D1), a brush picker, and shortcuts. Importing brushes from other programs (Photoshop `.abr`, Krita `.gbr`, `.gih`, and `.kpp`) means reading untrusted files (rule D4) and probably new dependencies (rule A3). Whether third-party tips arrive as `.openpdnr-plugin` packages, which would need a new kind in the WIT contract, is a question for that item.
  - **Pen pressure and tilt from the system.** The window toolkit does not appear to deliver tablet pressure or tilt on Linux today; the evaluation confirms this. This item only gives the engine per-sample pressure and tilt; reading them from the pen stays a separate item, as the touchscreen item says.

  *Possible order, to be confirmed by the evaluation.* (1) Golden tests of the current strokes in both antialiasing modes. (2) Floating-point samples from the canvas to the engine and the rasterizers. (3) Curve interpolation and uniform resampling, with an optional stabilizer in the tool options. (4) A tiled stroke buffer in premultiplied alpha, with flow and opacity, whose 100% flow case reproduces the goldens. (5) The brush-tip interface, with the round tip moved behind it and per-sample size, opacity, flow, and rotation. (6) A mask cache with subpixel phases, ready for textured and bitmap tips.

  *Questions for the evaluation.* How far each step may change pixels compared with Paint.NET 5.2, and whether smoothing should be optional or off by default in the Paint.NET profile. Whether the Pencil keeps whole-pixel positions. What latency smoothing may add, measured as stroke-to-display time. Whether the capsule rasterizer stays as a fast path for round tips once dabs handle every tip, and whether both paths can be made to agree. Which subpixel phase step keeps bitmap tips steady without making the cache large. Whether the Photoshop shortcuts that come with flow and opacity (number keys for opacity, `Shift` with number keys for flow, `Shift+[` and `Shift+]` for hardness, and the `Alt` with right-drag gesture for size and hardness) belong in this item or in the brush-types item.

  **Draft acceptance criteria** — to be fixed after the evaluation. Diagonal and curved strokes drawn slowly or while zoomed in show no steps in either antialiasing mode. Fast curves stay smooth, with no visible corners. With smoothing off and 100% flow, strokes stay within stated tolerances of Paint.NET 5.2. Overlapping passes within one stroke do not build up unless flow build-up is chosen, no stroke leaves a halo on transparent pixels, and each stroke is still one history entry with its memory accounted for. A test tip added behind the tip interface paints without changes to the coverage or compositing code. Stroke-to-display latency, frame time, and allocations while drawing are recorded before and after each step and do not regress beyond an agreed limit. Every new option has a translation key in every bundled catalog and lives in `ToolSettings`, and every new action or gesture has a configurable binding in the schema and in the Paint.NET and Adobe profiles. *Crates:* `engine` (sampling, interpolation, tips, coverage, stroke buffer, and compositing) and `gui` (passing floating-point samples and the new options); `core` only if premultiplied pixel helpers are added there. *Rules:* A2, A3, B1, B2, B3, B4, C2, C4, C5, C6, C7, D1, D6, F1 (golden tests of current strokes in both antialiasing modes before any change), F2, F3.

- [ ] **Performance: wider benchmarks.** Extend the interactive benchmarks to compositing, clipboard operations, large layer stacks, and effects. Use the bottlenecks they show to prioritize region updates, caching, and parallelism.
- [ ] **Performance: FP32, SIMD, and GPU compositing.** Assess FP32 compositing, SIMD, and a portable GPU backend using precision comparisons and benchmarks. [Rendering, color, and extension changes in 5.2](https://paint.net/roadmap.html)
- [ ] **Performance: numbers of pull request #4.** Pull request #4 (phase 4D) changed performance-critical paths: parallel `remap`, the SSAA gradient, stroke dirty bounds, the gradient preview, and repaints while dragging. Rule F2 needs before and after numbers, taken only during a sign-off process. None have been measured.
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
- [x] **Command-line editing and batch processing.** Add `info`, `convert`, `flatten`, `resize`, `canvas-size`, `rotate`, `flip`, and `export-layer` commands to `openpaintr`, built on the editing engine and sharing each operation with the matching menu action. Process several files with `--out-dir`, never overwrite an existing file, apply the decode limits, write files atomically, and print errors with a non-zero exit code. Usage, help, and messages stay in English. Each command is accepted when its output is byte-identical to the same engine operation used by the interface, and the README documents it ([architecture plan](architecture-improvement-plan.md), item 5.7).

**Acceptance criteria** — Publish the format and metadata support matrix, test file and clipboard integration on Wayland and X11, and record reproducible interactive benchmarks.

### Formats shown in the Paint.NET 5.2 Open dialog

The screenshot shows 13 format families and 24 extensions. **All Image Types** includes the extensions below. Verify write support and individual format variants separately from the Open dialog filters.

| Family | Extensions shown | OpenPaintR today |
| --- | --- | --- |
| Paint.NET | `.pdn` | Reads and writes layers |
| PNG | `.png` | Reads and writes (see the matrix) |
| JPEG | `.jpg`, `.jpeg`, `.jpe`, `.jfif`, `.exif` | Reads and writes; the `.exif` extension is not offered |
| JPEG XL | `.jxl` | Reads the first frame; writes (see the [design](additional-formats-design.md)) |
| AV1 (AVIF) | `.avif` | Pending: JFLib's reader pulls in HEVC (see the [design](additional-formats-design.md)) |
| HEIC | `.heic`, `.heif`, `.hif` | Pending: HEVC's patent pools (see the [design](additional-formats-design.md)) |
| WebP | `.webp` | Reads the first frame; writes (see the [design](additional-formats-design.md)) |
| DirectDraw Surface (DDS) | `.dds` | Reads the first mipmap level; writes 24 of 30 layouts (see the [design](additional-formats-design.md)) |
| TIFF | `.tiff`, `.tif` | Reads the first page; writes |
| GIF | `.gif` | Reads the first frame; writes |
| BMP | `.bmp`, `.dib`, `.rle` | Reads and writes |
| TGA | `.tga` | Reads and writes |
| JPEG XR | `.jxr`, `.wdp`, `.wmp` | Reads and writes (see the [design](additional-formats-design.md)) |

### Format support matrix

State after step 2 of **Color and metadata** (architecture rules in [architecture.md](architecture.md); library evaluation in the [common formats design](common-formats-design.md), and metadata in the [color and metadata design](color-metadata-design.md)). Every format except PDN holds one image, so a save merges the visible layers. A save keeps what the table lists under metadata and says what it leaves out; color profiles are kept but not yet applied to the view. Image files written in each option were read back with Pillow. The project owner tested and signed off **Common formats**; a check in Paint.NET 5.2 on Windows is **not recorded**.

| Format | Reads | Writes (options) | Resolution | Metadata kept | Reported when opening |
| --- | --- | --- | --- | --- | --- |
| PDN | Layers and their properties | Layers; compression level 1 to 9 | Read and written | Profile; EXIF, XMP, IPTC, and Photoshop resources as EXIF items, as Paint.NET stores fields; other blocks as items of OpenPaintR's. In [trials](color-metadata-trials.md#paintnet-52-trial), Paint.NET 5.2 kept EXIF items, large ones included, the profile, and the resolution, and **removes items of OpenPaintR's** | Nothing |
| PNG (`.png`) | 8-bit and 16-bit, palette, gray, transparency; the first image of an animation | 32 bits, 24 bits over white or black, or a 256-color palette; compression | Read and written | Profile, EXIF, XMP, and its other chunks; those unsafe to copy only while the picture is unchanged | Animation; a gray profile |
| JPEG (`.jpg`, `.jpeg`, `.jpe`, `.jfif`) | RGB, gray, CMYK, progressive; EXIF orientation applied | Quality 1 to 100; chroma 4:2:0 or 4:4:4; background color | Read and written | Profile, EXIF, XMP, IPTC and Photoshop resources, other segments, further pictures, and data after the picture | A gray or CMYK profile |
| BMP (`.bmp`, `.dib`, `.rle`) | Common bit depths, run-length encoding, files without their file header | 32 or 24 bits; background color | Read and written | None | Nothing |
| TGA (`.tga`, by extension) | True color, gray, palette, run-length encoding | 32 or 24 bits; run-length encoding; background color | Not kept | None | Nothing |
| TIFF (`.tif`, `.tiff`) | The first page: RGB, gray, palette, CMYK, 16 bits, fax and common compressions; orientation applied. Floating point is refused | No compression, LZW, Deflate, or PackBits | Read and written | Profile, EXIF fields as tags, XMP, IPTC, Photoshop resources; no thumbnail | Other pages, reduced depth, sub-directories, a gray or CMYK profile |
| GIF (`.gif`) | The first frame, interlace, transparency | 256 colors; dithering level; transparency threshold | Not kept | None | Animation |
| WebP (`.webp`) | Lossy, lossless, transparency; the first frame | Preset; quality 0 to 100; effort 0 to 9; lossless | Not kept | Profile, EXIF, XMP | Animation |
| DDS (`.dds`) | Every layout JFLib reads; the first mipmap level, array element, or a cube map as a cross; float layouts clamped | 24 of Paint.NET's 30 layouts; BC6H/BC7 speed; error metric; cube map from a cross; mipmaps with five filters | Not kept | None | Mipmaps |
| JPEG XL (`.jxl`) | The first frame; depths above 8 bits reduced | Quality 0 to 100; lossless; effort 1 to 9 | Not kept | Profile (lossy files write an sRGB profile as built-in sRGB), EXIF, XMP | Animation, reduced depth |
| JPEG XR (`.jxr`, `.wdp`, `.wmp`) | Every variant JFLib reads; depths above 8 bits reduced | Quality 0 to 100 (100 is lossless); 32 or 24 bits, or chosen from the image | Read and written | Profile, XMP | Reduced depth |

### Photoshop PSD

- [ ] **PSD import in phase 4.** Start with 8-bit-per-channel RGB. Preserve raster-layer pixels, transparency, position, order, names, visibility, and opacity. Map blend modes already represented by OpenPaintR. Validate compositing and properties against files generated in Photoshop. [Adobe PSD specification](https://www.adobe.com/devnet-apps/photoshop/fileformatashtml/)
- [ ] **Additional compatibility.** Warn when editable text, smart objects, masks, groups, adjustment layers, or other content cannot be preserved. Offer a flattened import when an embedded composite is available. Evaluate writing PSD, PSB support, and other bit depths in later compatibility work.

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

  The before and after numbers that rule F2 asks for are pending as **Performance: numbers of pull request #4** in phase 4.

## Phase 5 — Plugin engine, adjustments, effects catalog, and extensibility

- [x] **Operation registry.** Add one registry in `openpaintr-engine`, with no interface dependency, through which every adjustment and effect reaches the menus, the shortcuts, Repeat, and the command line. Each entry has:
  - a **descriptor**: stable identifier, translation key, kind (`adjustment` or `effect`), menu category, and default shortcut;
  - a **parameter schema** (`UiSchema`) that the interface renders without knowing the provider. A native entry may supply its own dialog where the schema cannot express a control, such as the Curves editor or the Levels histogram;
  - an **execution**: an optional global reduction over the source pixels (a histogram, for example), then a per-tile mapping that receives the reduction's result.

  Providers only add entries. The native adjustments are the first provider (5A). The Wasm provider follows with the plugin engine and changes neither the menus nor the host. The interface builds the **Adjustments** and **Effects** menus, the shortcut registrations, and Repeat from the registry, never from a fixed list. The command line lists and runs entries through the same registry. A shared host gives every provider parameter validation, cancelable asynchronous tile previews, reset to defaults, and one history entry per commit.

  Design the registry together with the WIT contract `openpdnr:plugin@1.0.0`, on paper first, in the [plugin architecture](plugin-architecture.md#7-operation-registry). Before freezing the interface, build a minimal prototype that runs Invert Colors through the Wasm path: a module built against the SDK draft, run by `wasmtime`, and reaching the registry as an ordinary entry. Record the findings in the plugin architecture and revise the contract. The prototype stays outside the workspace members, so it adds no dependency to the closed lists; adding `wasmtime` to a workspace crate belongs to the plugin engine item and needs the project owner's approval (rule A3).

  *Crates:* `openpaintr-engine` (registry, descriptors, parameter schema data, execution, previews, and history), `openpaintr-gui` (menus, shortcut registration, Repeat, schema rendering, and native dialogs), `openpaintr-cli` (listing and running entries), and `openpaintr-core` only for pixel helpers that operations share.

  *Architecture rules:* A1–A3 (no `egui` in the engine, no new dependency without approval); B1 (one implementation for the interface and the command line); B2 and D2 (plain data, translation keys, and `Diagnostic` from the engine); B4 (reuse coverage painting and shared helpers); C3 (the operation being adjusted is a session); C4 (one history entry, with its memory accounted for); C5 (previews redraw only changed tiles); C6 (the selection's `TMask` coverage); C7, D1, and D6 (stable shortcut identifiers in [`shortcuts.schema.json`](shortcuts.schema.json) and the Paint.NET and Adobe profiles, keys in every bundled catalog, existing customizations preserved); E1 and E2 (one `clap` struct per command, output compared byte for byte with the engine); F3 (each behavior has a failing-first test).

  *Acceptance criteria:* the registry, the host, and the draft contract are documented. A test entry appears in the menu, the shortcuts, Repeat, and the command line without any code outside its provider naming it. The Invert Colors prototype produces the same pixels through the Wasm path as the native entry. The findings are recorded and the contract revised before the plugin engine starts.

  Signed off by the project owner on November 30, 2026, in four steps recorded in the [adjustments design](adjustments-design.md#delivery): the registry and host in the engine, the Invert Colors prototype through Wasm with its [findings](plugin-architecture.md#75-invert-colors-prototype), the interface, and the command line (`operations` and `apply`).
- [x] **5A — Adjustments: 11 of 13.** Auto-Level, Black and White, Brightness / Contrast, Exposure, Hue / Saturation, Invert Alpha, Invert Colors, Levels, Posterize, Sepia, and Temperature / Tint, as native providers of the operation registry with the Paint.NET 5.2 default shortcuts. The algorithms live in the core or the engine, so the interface and the command line share them. Simple adjustments use the declarative schema; Levels uses a native dialog. All of them share the registry's host for asynchronous previews, Repeat, and a single history entry per edit.

  Signed off by the project owner on November 30, 2026: Black and White, Sepia, Posterize, Brightness / Contrast (refined the same day), Exposure, Hue / Saturation, and Temperature / Tint, each tested pixel by pixel against files that Paint.NET 5.2 wrote ([adjustments design](adjustments-design.md#algorithms-of-group-a)). Adjustments blend truncated at the edge of a selection, as Paint.NET does. The Posterize formula was corrected on December 1, 2026. [Auto-Level](adjustments-design.md#auto-level), signed off the same day, matches Paint.NET within one level; with it, the reduction of the draft plugin contract receives the selection's coverage. [Levels](adjustments-design.md#levels) is signed off too, as are Invert Colors and Invert Alpha, which came with the operation registry.
- [ ] **5A — Curves.** The pixel algorithm is in the engine (`operations/curves.rs`), within one level of eight Paint.NET 5.2 files. Its parameters, registry entry, native dialog, and the Paint.NET 5.2 shortcut are pending ([adjustments design](adjustments-design.md#delivery)).
- [ ] **5A — Highlights / Shadows.** A native provider of the operation registry, like the others of 5A. Its Radius reads neighboring pixels, so it needs a halo, and its Paint.NET 5.2 references are still to be collected ([adjustments design](adjustments-design.md#delivery)).
- [ ] **5A — Comparison on a real photograph.** Requested by the project owner on November 30, 2026, at the end of 5A, so it follows Curves and Highlights / Shadows. A [first run](adjustments-design.md#comparison-on-a-photograph) covered the seven adjustments of group A and Invert Colors. The item: apply every implemented adjustment to a real photograph in OpenPaintR and in Paint.NET 5.2, at representative settings, with and without an antialiased selection, and compare the results pixel by pixel. Record each adjustment's measured difference beside the tolerance its synthetic references set, and investigate any adjustment that exceeds it. Include the differences left open by the [fourth batch of references](adjustments-design.md#fourth-batch-of-references): translucent pixels at a soft selection edge (up to 7 levels), and the one-level differences of Temperature / Tint, Hue / Saturation, and Exposure −80.
- [x] **Shared infrastructure and plugin engine: CPU path.** Signed off by the project owner on December 19, 2026. Steps 0 to 6 of the [engine plan](plugin-engine-plan.md#7-steps): the portable **`.openpdnr-plugin`** package; the sandboxed **`wasmtime`** runtime with `simd128` and a deterministic CPU result; the WIT contract `openpdnr:plugin@1.0.0` as revised by the operation registry prototype; the minimal **`openpdnr-plugin-sdk`**; and the Wasm provider of the operation registry, so that packages of kind `adjustment` or `effect` become entries in the **Adjustments** or **Effects** menu without changes to the menus or the host. Operations receive the layer, the selection's `TMask` coverage, declarative parameters, and seed. The command line verifies packages (`plugin check/pack/test`), Repeat Last Effect (`Ctrl+F`) goes through the registry, and load and execution errors are reported.
  **Contract change: declared source regions, ordered strips, one entry per package** ([design](plugin-contract-changes-design.md)). Signed off by the project owner on December 9, 2026. Manifest `schema_version` 2; packages from 0.4.0-alpha are refused with a request to rebuild. Benchmark against `main` `3f66cec`, release builds, `2560 × 1440` picture, seven alternating rounds on an i7-13700K, `rustc 1.100.0`; medians:

  | Measure | `main` | Branch |
  | --- | --- | --- |
  | `apply openpaintr.hue_saturation` (native, wall time) | 213 ms | 171 ms |
  | `apply` box blur package, radius 8 (wall time) | 1286 ms | 1267 ms |
  | `plugin test` box blur, no selection | 1.787 ms per tile | 1.690 ms per tile |
  | `plugin test` box blur, antialiased selection | 1.327 ms per tile | 1.333 ms per tile |

  The differences are within the run-to-run spread; both builds write identical output files.
- [ ] **Plugin engine: GPU passes.** [Step 7 of the engine plan](plugin-engine-plan.md#step-7--gpu-passes): optional **WGSL** compute shaders through `wgpu` and `naga`, with fallback to the CPU and a Preferences setting. Gaussian Blur gets the first official WGSL pass, which 5B asks for, within a stated tolerance of its CPU result.
- [ ] **Plugin engine: plugin manager and catalog.** [Step 8 of the engine plan](plugin-engine-plan.md#step-8--plugin-manager-and-catalog): a **Plugins** section in Preferences that lists, installs, removes, and turns packages on or off and shows why one was refused, and a link to the extension catalog.
- [ ] **Plugin engine: documentation and 1.0 freeze.** [Step 9 of the engine plan](plugin-engine-plan.md#step-9--documentation-and-freeze). Before the freeze, decide with the project owner whether the 256 MiB of memory per instance must grow, and how the contract exposes pixels of more than 8 bits (see [Paint.NET 6.0 readiness](#paintnet-60-readiness--high-bit-depth-and-layer-folders)). The item also covers the [acceptance criteria of the whole engine](plugin-engine-plan.md#8-acceptance-criteria-of-the-item), benchmarks included.
- [x] **5B — First effect plugins: CPU path.** Official `.openpdnr-plugin` packages that use only the public API and `openpdnr-plugin-sdk`: Gaussian Blur, Square Blur, Sharpen, Pixelate, Add Noise (deterministic `Seed`), and Edge Detect. They cover kernels, halos, borders, antialiased selections, declarative UI, and asynchronous previews. CPU/GPU parity is pending in **Plugin engine: GPU passes**.
  Signed off by the project owner on December 9, 2026: the [effects plan](effects-plan.md)'s foundations and its Gaussian Blur pilot. Gaussian Blur ships built into the program as `sdk/effects/gaussian-blur/`, measured against 90 Paint.NET 5.2 references with per-case tolerances, and gives identical bytes on Linux, macOS, and Windows. Wave 1, signed off on December 10, 2026, adds Square Blur, Sharpen, Edge Detect, Pixelate, and Add Noise, built into the program the same way.
- [x] **5C — Effects catalog: 38 of 48.** Effects delivered as `.openpdnr-plugin` packages, built into the program and loaded through the same registry as external plugins. The catalog has the 48 effects below and includes those of 5B; the ten in italics are pending, each in an item that follows.

| Category | Effects shown in Paint.NET 5.2 |
| --- | --- |
| Artistic (7) | Ink Sketch, *Linocut*, *Mosaic*, Oil Painting, Pencil Sketch, *Pointillism*, *Stained Glass*. |
| Blurs (10) | Bokeh Blur, Fragment Blur, Gaussian Blur, Median Blur, Motion Blur, Radial Blur, *Sketch Blur*, Square Blur, Surface Blur, Zoom Blur. |
| Color (2) | Ordered Dither, Quantize / Dither. |
| Distort (11) | Bulge, *Crystalize*, Dents, Frosted Glass, Morphology, Pixelate, Polar Inversion, Spherize, Tile Reflection, Twist, Waves. |
| Noise (2) | Add Noise, *Reduce Noise*. |
| Object (1) | Drop Shadow. |
| Photo (6) | Glow, *Red Eye Removal*, Sharpen, Soften Portrait, Straighten, Vignette. |
| Render (4) | *Clouds*, Julia Fractal, Mandelbrot Fractal, *Turbulence*. |
| Stylize (5) | Edge Detect, Emboss, Halftone, Outline, Relief. |

  Group D, signed off by the project owner on December 10, 2026, adds Drop Shadow and Straighten. The fourth reference collection and the first half of wave 2, signed off the same day, add Vignette and Ordered Dither and close the options of wave 1 and group D that had no reference. Signed off on December 16, 2026, with the differences listed in the fidelity refinement item below: Motion Blur, Radial Blur, Zoom Blur, Bokeh Blur, Glow, Soften Portrait, Bulge, Twist, Polar Inversion, Spherize, Tile Reflection, Waves, Morphology, Dents, Frosted Glass, Oil Painting, Ink Sketch, Pencil Sketch, Quantize / Dither, Julia Fractal, and Mandelbrot Fractal, and a correction to Vignette, which now uses the longer side of a non-square image, and new versions of Median Blur and Outline, which reproduce Paint.NET's approximate search below Quality 8 and its Thickness cap.

  Signed off by the project owner on December 15, 2026: **Halftone**, **Emboss**, **Relief**, **Outline** (completing the Stylize category), **Surface Blur**, **Fragment Blur**, and **Median Blur** built into `sdk/effects/` with full 10-language catalogs and verified against their Paint.NET 5.2 references (`crates/openpaintr-plugins/tests/effect_*.rs`).

  *Performance, December 16, 2026.* Wall time of `openpaintr apply` in a release build on Linux `x86_64`, one run each, reading and writing PNG included, on `source.png` enlarged to 1024 × 1024 and 4000 × 3000. With default settings, the new effects take at most 2.7 s and 10.3 s, except:

  | Effect | 1024 × 1024 | 4000 × 3000 |
  | --- | --- | --- |
  | Zoom Blur | 7.6 s | 106.8 s |
  | Radial Blur | 1.6 s | 25.6 s |
  | Radial Blur, Angle 360, Quality 8 | 17.2 s | 195.0 s |
  | Quantize / Dither | 1.6 s | 15.7 s |

  Effects that were already in `main` and changed, median of three runs at 4000 × 3000:

  | Effect | Before | After |
  | --- | --- | --- |
  | Median Blur | 1.26 s | 1.10 s |
  | Outline | 1.59 s | 1.29 s |
  | Vignette | 0.86 s | 1.29 s |

  At 1024 × 1024 the three take the same time as before or slightly less.

- [ ] **5C — Mosaic.** Held back by the project owner's decision of December 16, 2026, on the branch `feat/effect-mosaic`, until it has all 21 of Paint.NET's tile shapes; it has 7. It is compared pixel by pixel without jitter, and by statistics where Paint.NET draws at random. It waits for a seventh collection of references, tests 1131 to 1181 ([effects plan](effects-plan.md)).
- [ ] **5C — Red Eye Removal.** Pending by the project owner's decision. The correction of each pixel is measured, but not how Paint.NET detects the pupil. Resuming it needs a collection with a selection around a red eye ([effects plan](effects-plan.md)).
- [ ] **5C — Sketch Blur and Reduce Noise.** Their references are collected, but no model tried so far came close ([effects plan](effects-plan.md)).
- [ ] **5C — Random and procedural effects.** Linocut, Pointillism, Stained Glass, Crystalize, Clouds, and Turbulence. Their random sequences are unknown, so they are compared by look and statistics ([effects plan](effects-plan.md#1-what-the-collection-supports)).
- [ ] **5C — Fidelity refinement of the delivered effects.** Requested by the project owner on December 16, 2026, when accepting the effects below with their differences: bring the effects that still differ from Paint.NET 5.2 closer to it. The target is that of the [effects plan](effects-plan.md#5-acceptance-criteria-of-each-effect), at most 2 levels per channel and a mean of at most 0.5 on each reference. The figures are the tolerance tables of `crates/openpaintr-plugins/tests/effect_*.rs` on December 16, 2026.

  *Group 1 — visible differences.* Large means on at least some settings:

  | Effect | Cases within the target | Largest mean | What differs |
  | --- | --- | --- | --- |
  | Julia Fractal | 0 of 26 | 173.6 (579) | At Zoom 17.33 and 50, Paint.NET shows a smooth area where the model has dust |
  | Mandelbrot Fractal | 0 of 29 | 26.8 (608) | Pixels on the chaotic boundary |
  | Quantize / Dither | 7 of 16 | 22.5 (774) | Error diffusion is a first choice, not fitted; Octree |
  | Waves | 39 of 45 | 18.0 (1005) | The From Edges pattern (1004–1006) |
  | Soften Portrait | 2 of 16 | 9.8 (549) | Warmth on saturated colors |
  | Motion Blur | 17 of 25 | 8.4 (929) | Excess alpha on transparent edges at ±90° not centered and ±180° centered |

  *Group 2 — small differences.* Some means above 0.5, none above 4:

  | Effect | Cases within the target | Largest mean |
  | --- | --- | --- |
  | Gaussian Blur | 72 of 90 | 3.9 (234, Radius 300) |
  | Zoom Blur | 2 of 19 | 2.9 (633, Distance 0.25) |
  | Median Blur | 17 of 28 | 2.0 (452 and 901, Quality 1) |
  | Halftone | 7 of 29 | 1.9 (338, Diamond) |
  | Glow | 1 of 13 | 1.8 (528) |
  | Pixelate | 24 of 26 | 1.8 (786, Bicubic High Quality) |
  | Radial Blur | 3 of 12 | 1.7 (622, 360°) |
  | Oil Painting | 8 of 16 | 1.6 (519, Brush size 50) |
  | Pencil Sketch | 7 of 10 | 1.2 (559, Range 20) |
  | Surface Blur | 6 of 10 | 0.8 (458) |
  | Tile Reflection | 7 of 22 | 0.7 (701, Curvature −200 or 200) |

  *Group 3 — isolated pixels.* Every mean is within the target, but some pixels differ by more than 2 levels: Ink Sketch (1 of 10 cases within the target), Straighten (5 of 11), Twist (10 of 16), Outline (16 of 25), Bokeh Blur (14 of 21), Fragment Blur (9 of 11), Spherize (15 of 18), Edge Detect (23 of 26), Polar Inversion (15 of 16), and Bulge (16 of 17).

  *Speed.* Zoom Blur takes 107 s at 4000 × 3000 with its default settings, and Radial Blur takes 26 s, or 195 s at Angle 360 and Quality 8. The project owner deferred their optimization to this item.

  *To verify.* The fractals' 39 blend modes that no reference covers (46 in all, 7 covered, Overwrite included), and the direction of Fragment Blur's Rotation.

  Frosted Glass and Dents stay compared by statistics, because Paint.NET draws a new seed at each opening. Mosaic has its own branch and criteria.

  *Scope and rules.* The packages in `sdk/effects/`, their tests in `openpaintr-plugins`, and the references in `tests/fixtures/effects/`. No change to the host, the public API, or the menus. Rules A7 (same pixels on every system), B4 (shared helpers), F1 (golden tests first, for effects already signed off), F2, F3, and F4 apply.

  **Acceptance criteria** — Work goes group by group, starting with the visible differences, in batches that the project owner signs off. Each effect either meets the target on every reference, or states per case its remaining difference and the cause found, for the project owner to accept. New references, where the present ones cannot settle a model, come from Paint.NET 5.2. No tolerance of an existing reference is loosened. Output stays identical on Linux, Windows, and macOS, tiles show no seams, and 12-megapixel images still render within the host's limits. Every effect that changes is recorded in the effects plan with its figures before and after. Zoom Blur and Radial Blur are measured again at the settings above, against times that the project owner sets before the work on them starts.
- [ ] **5D — Historical compatibility.** Evaluate Unfocus as a historical blur variant. Document the obsolete blur as a legacy Gaussian implementation and check whether classes such as Color Fill and Color Difference are exposed before adding menu commands. Rotate/Zoom is delivered in phase 2. [v3 effect source](https://github.com/nakijun/OpenPDN-1/tree/cca476b0df2a2f70996e6b9486ec45327631568c/src/Effects)
- [ ] **5E — Advanced extensibility (codecs and pixel formats).** Extend the versioned `openpdnr:plugin@1.x` API and `openpdnr-plugin-sdk` from phase 5 to support third-party file codecs (`FileTypes`) in the same `.openpdnr-plugin` format. Third-party adjustments already arrive with the plugin engine as entries of kind `adjustment`. Evaluate Paint.NET 5.2 framework pixel formats and operations, including channel extraction and replacement, conversion, and interpolation. Support `RGBA16`, `RGBA32Float`, CMYK, and HDR at the import boundary as codecs require. Legacy .NET plugin binary compatibility remains a separate scope decision.

**Acceptance criteria** — Each adjustment and effect exposes parameters or a direct action, respects the selection's `TMask` coverage and alpha, and creates one undo entry. Keep reference images for representative settings and use controlled seeds for noise and procedural effects. Compare against Paint.NET 5.2 to establish operation-specific tolerances. Every adjustment and effect reaches the menus, shortcuts, Repeat, and the command line through the operation registry. Every effect must load from the same `.openpdnr-plugin` file on Windows, macOS, and Linux, include a CPU Wasm reference path, and match WGSL within the documented numerical tolerance. Verify that a third-party plugin can be built from scratch with the SDK and guide. [Extensibility guide](extensibility.md)

## Paint.NET 6.0 readiness — high bit depth and layer folders

*Added at the project owner's request on December 10, 2026, after comparing this roadmap with [Paint.NET's roadmap](https://www.paint.net/roadmap.html). Paint.NET 6.0, planned for 2028, replaces the `.pdn` format with one that supports RGBA64, new blend modes, and new layer types, starting with layer folders. Scope and order are not yet approved.*

- [ ] **High bit depth (RGBA64).** Let a document hold 16 bits per channel from opening to saving, so that a 16-bit PNG or TIFF, and later a Paint.NET 6.0 file, is not reduced to 8 bits.
  - *Before the 1.0 freeze of the plugin contract* (step 9 of the engine plan): decide how `openpdnr:plugin@1.0.0` exposes pixels. Either a package declares the formats it accepts, or the host always gives packages a wide format and converts. Record the decision in the [plugin architecture](plugin-architecture.md) and keep the SDK in step. This is the only part that cannot wait: changing pixel types after the freeze breaks every package.
  - *Then:* the pixel type and layers in `openpaintr-core`, 16-bit reading and writing in the codecs that support it (PNG, TIFF, and later the formats of 5E), compositing, tools, selections, adjustments, history memory accounting, and the display path through color management.
  - *Crates:* `core`, `codecs`, `engine`, `plugins`, `gui`, `cli`, and the SDK. *Rules:* A1, A7, B1, B4, D4, F1, F2 (memory and speed doubled per pixel: measure at sign-off). Golden tests of the current 8-bit results are committed first.
  - *Acceptance criteria:* a 16-bit PNG opens, is edited with every tool, adjustment, and effect, and saves without losing precision. 8-bit documents give byte-identical results to today. Memory and speed are measured on the phase 1 benchmark projects at both depths.
- [ ] **Layer folders.** Group layers in folders that can nest, with a name, visibility, opacity, and blend mode, as Paint.NET 6.0 plans first among its new layer types.
  - *Model:* a tree of layers in the document, compositing each folder as Paint.NET does (pass-through or isolated, to be confirmed against Paint.NET 6.0 once it is released), and history entries for creating, moving into or out of, and deleting a folder.
  - *Interface:* folders in the layers card, with dragging into and out of them, and the equivalent Paint.NET and Photoshop shortcuts and mouse gestures in the shortcut system, the schema, and the profiles.
  - *Files:* until the Paint.NET 6.0 format is published, saving a document with folders as `.pdn` 5.x asks first, as the layer alert does for formats without layers. Reading and writing folders in `.pdn` waits for the 6.0 format, preferably from its public documentation (decision E5).
  - *Crates:* `core`, `engine`, `codecs`, `gui`, `cli`. *Rules:* A1, B1, B2, D1 (all ten catalogs), F1.
  - *Acceptance criteria:* folders nest, move, hide, and change opacity and blend mode with undo; flattening a document with folders matches compositing them; documents without folders are unchanged byte for byte.

## Cross-platform — platform layer, system fonts, Windows, and macOS

*Proposed at the project owner's request and approved by the project owner on December 2, 2026. The first four items are delivered in this order; **Renderer: wgpu**, added and approved for implementation by the project owner on December 2, 2026, has no place in that order yet; the project owner decides it. Their place relative to the rest of phase 5 is for the project owner to set.* A first check on December 2, 2026, found that the program already compiles for `x86_64-pc-windows-gnu` and `aarch64-apple-darwin` (`cargo check --workspace --all-targets`); only three test helpers that use Unix file permissions fail on Windows. Nothing was linked or run on either system. The interface's libraries (egui, eframe, winit, and rfd) already support both systems, so the work lies in what the program assumes about Linux, in each system's conventions, and in packaging. The [plugin engine](#phase-5--plugin-engine-adjustments-effects-catalog-and-extensibility) already targets Windows, macOS, and Linux on `x86_64` and `aarch64`. Test machines available to the project owner: a Windows VM (where Paint.NET 5.2 runs), a Windows on ARM laptop (Surface), and a macOS VM.

- [x] **Platform layer.** Gather everything that differs between operating systems in two places, so that the rest of the code asks questions and never tests which system it runs on. Each system is a file of its own, chosen once where the module is declared; there are no `if`s or `cfg` attributes per system elsewhere, no trait objects, and no generic abstraction beyond one function per question.
  - **`openpaintr-platform`**, a new crate at the bottom of the crate table, used by the engine and the interface, with no windowing or widget dependency. It answers with plain data: the user's directories (configuration, state, cache, data, and translations, honoring portable mode and `OPENPAINTR_DATA_DIR`), the system's font directories, the physical memory, the atomic replacement of a file, and file permissions. Inside it, `linux.rs`, `windows.rs`, and `macos.rs` implement the same functions. Each function takes the environment as an argument where it reads one, so that tests on any system can check every system's answer.
  - **`platform` in `openpaintr-gui`**, for what depends on the window toolkit: the clipboard backend (the current Wayland one on Linux, `arboard` elsewhere) and a `Conventions` value that describes the system's interface conventions as data, such as the primary shortcut modifier (Ctrl or Command), the side of the window buttons, and how keys are labeled. The rest of the interface reads that value; on Linux it holds today's conventions, and the **macOS** item makes the shortcut system store "primary" instead of Ctrl.
  - **A new architecture rule**, checked by the architecture test: `cfg(target_os = …)`, `cfg(unix)`, `cfg(windows)`, and reads of system-specific locations such as `/proc` appear only in those two places. [`architecture.md`](architecture.md), its crate table, rules A1 to A3, and the test change together with the code, with the project owner's approval.

  Today the program has 17 system-specific `cfg` attributes outside these places (10 in the clipboard, 3 in the interface's `lib.rs`, 2 in `storage.rs`, 1 in the engine's `files.rs`, and 1 in a test), and assumptions without `cfg`: `/proc/meminfo` in the history budget, the XDG variables in `storage.rs` and `i18n.rs`, fixed font paths in the Text tool, and `mkfifo` in tests. This item moves them into the layer **without changing the behavior on Linux**, and adds the Windows and macOS answers that need no new dependency; the others come with their items.

  **Acceptance criteria** — The architecture test fails when a system-specific `cfg` or location appears outside the two places, and passes on the result. On Linux, settings, recent files, translations, the history budget, the clipboard, and atomic writes behave as before, by golden and storage tests committed first (rule F1). Each platform function has tests that check the Linux, Windows, and macOS answers from an injected environment, and they run on Linux. The workspace still compiles for `x86_64-pc-windows-gnu` and `aarch64-apple-darwin`, with its tests. *Crates:* `platform` (new), `engine` and `gui` (callers); `core`, `codecs`, and `cli` only if they read a system location. *Rules:* A1, A2, A3 (new crate and its dependencies, with the project owner's approval), A5, B2, B3, B4, D5, D6, F1, F3, F4, and the new rule.

  Signed off by the project owner on December 2, 2026. Delivered as `openpaintr-platform` (standard library only) and `openpaintr-gui/src/platform/`, with rule A6 and its test; Linux answers match the golden ones recorded first, and the workspace and its tests compile for Windows and macOS. Physical memory on Windows and macOS is not read yet, so the history budget falls back to 1 GiB there until their items. The `Conventions` value moves to the **macOS** item, because its only field would have no effect before it.

- [x] **System fonts instead of a fixed list.** The Text tool offers the built-in families plus seven families found only at fixed paths (`FontCatalog::preferring` in `openpaintr-engine/src/text_tool.rs`): four under `/usr/share/fonts/truetype/` and three under `C:\Windows\Fonts\`. Any other installed font cannot be used, a distribution that stores fonts elsewhere offers none, and each file is read whole without a size limit. Depends on **Platform layer**. Replace the list with a discovery of installed fonts:
  - search the font directories that the platform layer reports for each system: on Linux, `fonts/` in `$XDG_DATA_HOME` and each `$XDG_DATA_DIRS` directory, plus `~/.fonts`; on Windows, `%WINDIR%\Fonts` and the per-user `%LOCALAPPDATA%\Microsoft\Windows\Fonts`; on macOS, `/System/Library/Fonts`, `/Library/Fonts`, and `~/Library/Fonts`;
  - read the family, style, and weight from each file's name and OS/2 tables, including each face of a TrueType or OpenType collection (`.ttc`, `.otc`), and pair the regular face with the bold one by weight;
  - list families by name and load a face's file only when it is first used, so that starting the program does not read every font; apply a size limit before reading (rule D4) and skip unreadable or invalid files, recording why;
  - discover in the background, so that a system with thousands of fonts does not delay the first frame;
  - offer the families in the Text tool's options with a search field and a preview in each family's own face; keep the chosen family in `ToolSettings` by name, and when a saved family is missing, fall back to the default family and say so once, without losing the saved choice (rule D6);
  - keep the bundled families first in the list, and the bundled script fonts (Arabic, Chinese, Japanese) as fallbacks for characters a chosen family lacks.

  Reading font tables needs a parser. Prefer the one already in the build through egui (`owned_ttf_parser`, from `ab_glyph`); naming it as a direct dependency of the engine needs the project owner's approval (rule A3), as would a discovery crate such as `fontdb`. Calling `fc-list` or another program is not acceptable, because it does not exist on every system.

  **Acceptance criteria** — On Ubuntu with GNOME, a font installed under `~/.local/share/fonts` and one under `/usr/share/fonts` appear in the list after restarting the program, and text drawn with them in regular and bold matches the font in both antialiasing modes. A collection file contributes each of its families. A file larger than the limit, a truncated file, and a file that is not a font are skipped without stopping discovery. Starting the program with a directory of 2,000 fonts does not delay the first frame, measured before and after (rule F2). A saved family that is no longer installed falls back with one notice and is used again once it is reinstalled. Existing text results with the bundled families stay byte-identical, by golden tests committed first (rule F1). Tests use a temporary font directory, not the machine's fonts. New text has keys in every bundled catalog. *Crates:* `platform` (font directories), `engine` (discovery, parsing, catalog, loading), and `gui` (family list, search, preview, notice). *Rules:* A2, A3, B2, B3, B4, C2, D1, D2, D4, D6, F1, F2, F3, F4.

  Signed off by the project owner on December 17, 2026. Delivered with `fontdb` (approved by the project owner for the engine, with `std` and `fs` only), `openpaintr_engine::installed_fonts`, the family list of the Text tool, and the chosen family saved in `text.json`. **Performance (rule F2, release build, median of 7, this machine):** the work before the first frame that this item touches, `FontCatalog::new`, took **2.03 ms** on `main` (it read the seven fixed fonts that exist here) and **0.04 ms** after, since the installed fonts are now found in a background thread. That search over a directory of **2,000** font files (375 MB) took **55 to 65 ms**, off the interface thread; on this machine's own fonts (233 families) it took 165 ms. The search reads each file once to get its names, without keeping the data; a family's file is read again only when it is first used.

- [ ] **Windows.** Run and ship OpenPaintR on Windows 10 and 11 on `x86_64` and `aarch64`, with the same features as on Linux. Depends on **Platform layer** and **System fonts instead of a fixed list**. Every change below is an answer of the platform layer for Windows, not a condition elsewhere.
  - **User files.** Settings, shortcuts, palette, and language in `%APPDATA%\OpenPaintR\`, and recent files in `%LOCALAPPDATA%\OpenPaintR\`, with portable mode unchanged (`storage.rs`). The platform layer already gives these locations. Builds made from source before it kept every file in `%APPDATA%\openpaintr\` and honored `XDG_CONFIG_HOME`; copy those files to the new locations on first start, as the earlier move from beside the executable did (rule D6). User translations in `%APPDATA%\OpenPaintR\translations\` and beside the executable, in place of the XDG locations (`i18n.rs`).
  - **History memory.** The default history budget reads `/proc/meminfo` and otherwise falls back to the minimum. Read the physical memory through the platform layer, without `unsafe` code (rule A5); a crate for it needs the project owner's approval (rule A3).
  - **Files.** Check that atomic writes (`openpaintr_engine::files` and the interface's `storage`) replace a file that another program has open, or report why they cannot, and that the Unix-only permission branch has a Windows counterpart. Make the tests that use `mkfifo` and Unix permissions portable or limit them to Unix, without weakening what they check on Linux.
  - **Clipboard.** The interface's Wayland clipboard stays Linux-only; on Windows, copy and paste images and selections through `arboard`, including with Paint.NET 5.2 in both directions and with transparency.
  - **Window.** Keep the program's own title bar, with the system's snap behavior when dragging to the screen edges and correct scaling on monitors with different DPI. Check pen and touch input on the Surface.
  - **Console.** `openpaintr.exe` is a windowed program, so the editor opens without a console window; the command line is `openpaintr-console.exe`, installed as `openpaintr.com` beside it, which the command prompt runs for `openpaintr` (approved by the project owner on December 2, 2026, with the matching exception to rule A6).
  - **Package.** An MSI installer for each architecture with a Start menu entry, an uninstaller, and the `.pdn`, `.png`, `.jpg`, `.bmp`, `.tga`, `.tif`, and `.gif` associations offered without taking them over. Whether to sign it, and with which certificate, is the project owner's decision; an unsigned alpha shows a SmartScreen warning, which the release notes explain.
  - **Continuous integration.** Add `windows-latest` (`x86_64`) and a Windows on ARM runner to the CI matrix, running the four verification commands, and build the installers on release tags.

  **Acceptance criteria** — The four verification commands pass on Windows `x86_64` and `aarch64` in CI, and every golden test, including the Paint.NET 5.2 references, gives the same bytes as on Linux. On the Windows VM and on the Surface, the installer installs, starts, and uninstalls the program, leaving no files behind except the user's settings. Opening, editing, saving, and reopening a layered PDN, each other format, file dialogs, copy and paste with Paint.NET 5.2 in both directions, shortcuts in both profiles, every bundled language, and the command line work as on Linux, following a written checklist whose results are recorded. Settings are found in the Windows locations and portable mode keeps everything beside the program. The Linux behavior and packages do not change. *Crates:* `platform` (Windows answers), `gui` (clipboard, window, and installer); `core`, `codecs`, and `cli` only if a test finds a difference. *Rules:* A2, A3, A4, A5, B3, B4, D5, D6, F1, F3, F4.

- [ ] **macOS.** Run and ship OpenPaintR on macOS 13 or later, on Apple silicon and Intel, with the same features as on Linux and the conventions Mac users expect. Depends on **Windows**, which settles the per-system storage, memory, and file questions first. As for Windows, every change below is an answer of the platform layer for macOS or a value of its `Conventions`.
  - **User files.** `~/Library/Application Support/OpenPaintR/` for settings and translations and `~/Library/Caches/OpenPaintR/` only for what can be rebuilt, with portable mode unchanged. The platform layer already gives the first. Builds made from source before it used `~/.config/openpaintr/` and `~/.local/state/openpaintr/`; copy those files on first start (rule D6).
  - **Command key.** Shortcuts that use Ctrl on Windows and Linux use Command on macOS. Make the shortcut system store a "primary" modifier, which the platform layer's `Conventions` turns into Ctrl or Command; map it in the Paint.NET profile and to Photoshop's documented macOS shortcuts in the Adobe profile, and update [`shortcuts.schema.json`](shortcuts.schema.json) so that existing `shortcuts.json` files keep their customizations (rule D6). Mouse gestures that use Ctrl or Alt follow the same mapping, and the shortcut editor shows the macOS symbols.
  - **Window and menus.** The program draws its own title bar. On macOS, leave room for the system's close, minimize, and zoom buttons on the left, or use the system's title bar; the choice is the project owner's, from a mockup. Provide the application menu (About, Settings, Hide, Quit) where macOS expects it, and decide with the project owner whether the program's menus also move to the system menu bar, which needs a new dependency (rule A3).
  - **Trackpad.** Pinch zooms around the pointer and two-finger scrolling pans, as in Preview and Photoshop; register them as configurable gestures in the schema and both profiles.
  - **Rendering.** The interface draws through OpenGL, which macOS still provides but has deprecated. Moving to Metal is the item **Renderer: wgpu** below.
  - **Package.** A universal `.app` bundle in a `.dmg`, with the icon, document types for the supported formats, and the version. Signing and notarization need an Apple Developer account, which is the project owner's decision; an unsigned alpha must be opened with Control-click → Open, which the release notes explain.
  - **Continuous integration.** Add `macos-latest` (Apple silicon) and an Intel macOS runner to the CI matrix; GitHub provides both for public repositories. The macOS VM serves for manual checks and, if the project owner wishes, as a self-hosted runner.

  **Acceptance criteria** — The four verification commands pass on macOS on Apple silicon and Intel in CI, and every golden test gives the same bytes as on Linux. On the macOS VM, the `.dmg` installs a program that starts, opens and saves every supported format, and passes the same written checklist as Windows, with Command in place of Ctrl in both profiles and customized shortcuts from Linux or Windows kept when imported. Pinch and two-finger scrolling work with a trackpad. The window's buttons do not overlap the menu. The Linux and Windows behavior does not change. *Crates:* `platform` (macOS answers), `gui` (`Conventions`, shortcuts, window, menus, gestures, rendering). *Rules:* A2, A3, A4, B3, B4, C7, D1, D6, F1, F3, F4.

- [x] **Renderer: wgpu.** Draw the interface through eframe's `wgpu` renderer, which uses each system's native graphics interface, in place of OpenGL through `glow`. Proposed on December 2, 2026, after a check on the macOS VM: on quitting, Apple's OpenGL-to-Metal layer (`AppleMetalOpenGLRenderer`) printed `setProvokingVertexMode: unsupported!` and the VM's graphics driver printed an `RGFX` notice. Both came from the system, not from the program, but they show that on macOS every frame goes through a deprecated translation layer. No dependency on the other items; doing it before **Windows** lets that item test the final renderer.
  - *Why.* On macOS, Metal directly instead of deprecated OpenGL. On Windows, Direct3D 12 instead of each vendor's OpenGL driver: Windows on ARM (the Surface) has no native OpenGL, and a Windows machine or VM without a GPU offers only OpenGL 1.1, which `glow` cannot use, while `wgpu` can use the WARP software adapter. On Linux, Vulkan, with a small gain. On every system, the plugin engine's `WGSL` shaders can later share the interface's device and textures, so that a GPU effect's preview needs no copy back to memory; that work belongs to the plugin engine, not to this item.
  - *Today.* Nothing in the program calls OpenGL: the interface draws only through egui. The change is the `eframe` features in the workspace's `Cargo.toml` and the renderer chosen in `NativeOptions` (`openpaintr-gui/src/lib.rs`), plus whatever the checks below find.
  - **Backends.** Metal on macOS, Direct3D 12 on Windows, and Vulkan on Linux, with the choice for each system in the interface's `platform` module (rule A6). Where Direct3D 12 cannot give the transparent, undecorated window the workspace needs, use Vulkan there instead and record why.
  - **Fallback.** Build both renderers. When `wgpu` finds no usable adapter or fails to start, start with `glow` instead, record why in the log, and say so once. **Preferences** offers *Automatic* (the default), *Native* (`wgpu`), and *OpenGL*, kept in `GlobalSettings` (rule D6), so that a user with a faulty driver can choose. **About** names the renderer and backend in use. As item 6.4 of the [architecture improvement plan](architecture-improvement-plan.md) asks, *Automatic* starts with OpenGL under WSL, and `OPENPAINTR_RENDERER` (`wgpu` or `glow`) overrides the saved choice for one run.
  - **Workspace.** The transparent window, the Liquid Glass surfaces with their blurred backdrop, the canvas at every zoom, color management of the displayed image, and resizing and moving between monitors with different scaling look and behave as with `glow`.
  - **Dependencies.** `wgpu` and its crates pass `cargo deny` (rule A4), and the Credits list and [`THIRD-PARTY-NOTICES.md`](../THIRD-PARTY-NOTICES.md) are updated.

  **Acceptance criteria** — On Ubuntu with GNOME on Wayland and on X11, the Windows VM, the Surface, and the macOS VM, the program starts with the native backend, and quitting on macOS no longer prints the `AppleMetalOpenGLRenderer` notice. Screenshots of the same session (empty workspace, a layered PDN at 100% and 400%, an open dialog over the image) match those taken with `glow`, apart from differences that are listed and approved. Forcing a failure of `wgpu` starts the program with OpenGL and one notice; each Preferences choice takes effect after restarting and survives it. During sign-off, startup time, frame time while painting and panning, memory in use, and the size of the release binary are recorded before and after on each machine (rule F2); a regression on any of them is the project owner's decision. Interface tests pass unchanged. New text has keys in every bundled catalog. *Crates:* `gui` (renderer, fallback, preference, About), and the workspace `Cargo.toml`; no other crate. *Rules:* A2, A4, A6, B3, C2, D1, D6, F1, F2, F3, F4.

  Implemented on December 2, 2026. Signed off by the project owner on December 2, 2026, who accepted the longer startup and the higher memory on Linux shown in the benchmark below. eframe builds both renderers; `openpaintr-gui/src/renderer.rs` chooses and configures them, and the interface's `platform` module gives each system's graphics interface (Vulkan on Linux; Direct3D 12 through a DirectComposition swap chain, the kind that supports a transparent window, on Windows, not yet run there; Metal on macOS). The device asks for the adapter's largest texture instead of eframe's 8,192 pixels, so the largest image the program opens does not shrink. `renderer::run_native` retries a failed renderer with the other only while the editor has not started, through eframe's reusable event loop rather than a probe before the window, so a failure to create the window's surface is also caught; the window then opens a second time. Preferences → Performance holds the choice, and the Credits window names the interface and the graphics card. *Evidence so far:* the four verification commands pass on Linux, and `cargo clippy` passes for `x86_64-pc-windows-gnu` and `aarch64-apple-darwin`; on Ubuntu 26.04 with GNOME on Wayland and an NVIDIA RTX 3060 Ti, the program loads Vulkan by default, EGL with `OPENPAINTR_RENDERER=glow`, and, with `WGPU_BACKEND=gl` (a backend not built), prints why `wgpu` failed and starts with OpenGL. A startup error, such as an unreadable `shortcuts.json`, replaces the fallback notice in the status bar; the log still has the fallback. On the same machine, the project owner compared release builds with the native renderer and with `OPENPAINTR_RENDERER=glow` on December 2, 2026: the transparent window, the Liquid Glass surfaces, and the canvas looked the same, and About named Vulkan and OpenGL. The project owner then checked X11 on the same machine, the Windows VM, and the Surface (the `x86_64` build, under Windows on ARM's emulation) on December 2, 2026, and found them all as expected. On the macOS VM (macOS 26.7.3, `x86_64`), a release build of the same change started with the native renderer: the running process loaded Metal and not `AppleMetalOpenGLRenderer`, and printed only the VM driver's `RGFX` notice, while the same build with `OPENPAINTR_RENDERER=glow` loaded `AppleMetalOpenGLRenderer` and printed `setProvokingVertexMode: unsupported!`; the window was not inspected by eye there. Benchmark numbers for rule F2 were measured at sign-off.

  **Benchmark (rule F2, December 2, 2026).** Comparing `main` at `a8d512a` (OpenGL) with this change (native renderer, forced with `OPENPAINTR_RENDERER=wgpu` on Linux), both as release builds with a temporary probe that was not committed. The probe starts the program on the default `800 × 600` document, paints a circle with the Brush for 600 frames, sets the zoom to 400%, and pans with the wheel for 600 frames, with vsync off and a repaint requested every frame. Each figure is the middle of the medians of three rounds that alternated both builds. *Startup* is the time from `run()` to the first frame. *Frame* is the wall time between frames. *Update* is the program's own work in a frame. *Memory* is the peak resident set (`/usr/bin/time`). *Binary* is the unstripped `target/release/openpaintr`.

  | Measure | Linux, OpenGL | Linux, Vulkan | macOS VM, OpenGL | macOS VM, Metal |
  | --- | ---: | ---: | ---: | ---: |
  | Startup | `140.8 ms` | `248.2 ms` | `230.2 ms` | `315.0 ms` |
  | Frame while painting | `0.353 ms` | `0.313 ms` | `0.956 ms` | `13.815 ms`¹ |
  | Update while painting | `0.144 ms` | `0.145 ms` | `0.232 ms` | `0.348 ms` |
  | Frame while panning | `0.334 ms` | `0.299 ms` | `0.964 ms` | `13.881 ms`¹ |
  | Update while panning | `0.129 ms` | `0.132 ms` | `0.214 ms` | `0.330 ms` |
  | Peak memory | `153,108 kB` | `444,180 kB` | `87,692 kB` | `74,007 kB` |
  | Binary | `35,960,648 B` | `41,142,296 B` | `28,304,712 B` | `32,647,976 B` |

  Linux: Ubuntu 26.04, GNOME on Wayland, NVIDIA RTX 3060 Ti. macOS: the macOS 26.7.3 VM (`x86_64`, paravirtual graphics). ¹ On the VM, Metal kept presenting at the display's rate although the probe asked for no vsync, so these frames measure the display, not the program; the update times compare the work. The growth of memory on Linux was not traced; the NVIDIA Vulkan driver's allocations are the likely cause, since memory fell on macOS. The Windows VM and the Surface were not measured. The Credits list gained seven Linux packages (`ash`, `gpu-alloc`, `gpu-descriptor`, their types, `ordered-float`, and `spirv`), all under licenses `deny.toml` already allows and without notices to ship; `cargo deny` itself is not installed here and runs in CI. The Debian package recommends `libvulkan1`.

## Post-Phase 5 — Usability study (SUS) and workspace redesign

Once phase 5 adjustments and `.openpdnr-plugin` effects are integrated into the interface, run participant sessions in a controlled Linux environment (recording app version, fixtures, display scale, and input device, with counterbalanced ordering when comparing layouts and explicit start/end/time/help rules across the five core workflows plus adjustments and effects).

- [ ] **Usability.** Record unaided completion, time, and errors per task. Administer the 10-item SUS after the tasks for each version and before discussing the test. The redesign target is a **mean SUS above 80/100**. Interpret the mean with sample size, uncertainty, and task results. Define participants and sample size before the acceptance study. [Original SUS questionnaire](https://germanupa.de/sites/default/files/2021-12/brooke1996sus.pdf) · [Validated Brazilian Portuguese version](https://aquichan.unisabana.edu.co/index.php/aquichan/article/view/16497)
- [ ] **Redesign.** Use the problems that most affect task completion in the SUS sessions and baseline measurements to decide between targeted improvements and a broader workspace redesign. Keep the application's visual identity, preserve document, editing, and history behavior, and repeat comparable evaluation runs on updated builds.

## Future — MCP server for AI agents

Expose the editing engine to AI agents as a local [Model Context Protocol](https://modelcontextprotocol.io) server, alongside the CLI. The server runs as `openpaintr mcp` over stdio, behind an optional `mcp` feature, in its own `openpaintr-mcp` crate built on the official Rust SDK (`rmcp`). It depends on the separate core, engine, and CLI crates and on the CLI commands proposed in the [architecture improvement plan](architecture-improvement-plan.md) (items 5.6 and 5.7). Live control of a running editor window is out of scope.

- [ ] **Stateless tools.** Expose the CLI commands (`info`, `convert`, `flatten`, `resize`, `canvas-size`, `rotate`, `flip`, `export-layer`, and batch processing) as MCP tools with JSON Schema parameters. Define each command once and generate both the CLI arguments and the tool schema from that definition. Tools call the same engine functions as the GUI and the CLI. A `render` tool returns the composite or a single layer as a PNG image, downscaled to a configurable maximum size.
- [ ] **Stateful editing sessions.** Keep documents open between calls through session handles. Create, open, save, and close documents. Add, delete, reorder, and change layers. Select, fill, and erase. Draw gradients, lines and curves, shapes, and text from explicit parameters. Undo, redo, and inspect history. Each tool call creates at most one history entry, as in the GUI. This requires a non-interactive engine API for the tools that the GUI drives with pointer gestures, and editor state that is `Send` (architecture plan item 4.1).
- [ ] **Security.** Read and write only inside directories the user allows (`--allow-dir` or MCP roots). Keep the no-overwrite rule unless overwriting is explicitly allowed. Apply the core decode limits, cap the size of returned images and the memory of each session, and offer stdio only, with no network transport. Treat layer names, metadata, and other file content returned to the model as untrusted data.

**Acceptance criteria** — An MCP client, such as Claude Desktop or the MCP Inspector, lists the tools with their schemas and completes an end-to-end workflow through the server: open a PDN, change a layer's properties, draw, undo, save, and reopen. Results are byte-identical to the corresponding CLI command or GUI action and are checked against the same reference images as the GUI tests. Integration tests cover paths outside the allowed directories, oversized images, and invalid session handles.

## Known bugs

- [x] **The save dialog works out the losses on every frame.** Found by the review of step 2 of **Color and metadata** on November 29, 2026, from the code; not measured.
  - *Effect:* with metadata blocks of tens of megabytes, each frame reads the EXIF block several times and may copy such blocks, so the dialog may respond slowly. It does not hang.
  - *Fix, signed off by the project owner on December 17, 2026:* keep the losses of the dialog until the document, the format, or an option changes, in the interface (`openpaintr-gui/src/dialogs/save_dialog.rs`), refreshing them once per change. Regression tests cover cached frames and updates on format and option changes through the dialog UI.
  - *Evidence:* `cargo test --release --locked -p openpaintr-gui perf_baseline_save_dialog_metadata -- --ignored --nocapture` on commit `7e3153d` (typical `800 × 600`, 4 layers document, PNG save dialog open and estimated, 3 alternating rounds of 10 steady frames): median of round medians `0.144 ms` without metadata and `0.142 ms` with `30 MB` of EXIF metadata (`0.984×`, `−1.6%` within measurement noise, inside the `15%` limit). Environment: `Linux ptlinux 7.0.0-48-generic x86_64`; `13th Gen Intel(R) Core(TM) i7-13700K`, `powersave` governor; `rustc 1.100.0`; desktop session with other applications running.

  **Acceptance criteria** — With a document holding 30 MB of metadata, frame times of the open dialog stay within 15% of those of a document without metadata, with numbers recorded. Changing the format or an option updates the listed losses. *Crates:* `gui`. *Rules:* C5, F2, F3.

- [x] **Wayland warns of proxies left on a queue when the program closes.** Reported by the project owner on November 29, 2026: `queue … destroyed while proxies still attached`, listing 2 to 12 `wl_data_offer` objects.
  - *Cause:* the interface's Wayland clipboard has its own event queue on the window's connection, and handled its events only when copying or pasting. Each offer received meanwhile stayed alive, one or more for every change of focus or selection.
  - *Fix, signed off by the project owner on November 29, 2026:* the queue is handled on every frame, and on closing the clipboard takes in what is on its way and releases its devices.
  - *Evidence:* a temporary build that closed itself after four seconds printed the warning in 3 of 3 runs before the fix and in 0 of 5 after it, on GNOME on Wayland. No automated test covers it, which would need a compositor.

  **Acceptance criteria** — After a session that changes focus several times and copies and pastes images and files, closing prints no warning, and pasting works as before. *Crates:* `gui`. *Rules:* A5, B3.

- [x] **The program stops responding while a file dialog is open.** Reported by the project owner on November 29, 2026.
  - *Steps:* open the save dialog and browse folders.
  - *Observed:* the program stopped responding, and GNOME offered to wait or to force it to close.
  - *Recovery:* after closing the dialog, the program went on normally.
  - *Environment:* Ubuntu 26.04, GNOME on Wayland.
  - *Cause (from reading the code, not reproduced in a test):* the interface calls the synchronous `rfd::FileDialog` on its own thread, so no window event is answered until the dialog closes. Saving and exporting (`file_actions.rs`), opening and importing (`pick_image_file`), and loading and saving palettes (`panels/color_popup.rs`) all do this.
  - *Fix, signed off by the project owner on November 30, 2026:* every file dialog is awaited on a thread of its own (`openpaintr-gui/src/file_dialog.rs`). Meanwhile an invisible layer keeps the documents as they are, with no message, as the project owner asked; a second dialog does not open, and a request to close the window is ignored.
  - *Evidence:* headless tests answer the dialogs in place of the desktop. The project owner tested the build on the desktop and confirmed the program no longer stops responding.

  Delivered with **Saving: responsive file dialogs** in phase 4.

  **Acceptance criteria** — With any file dialog left open for a minute while browsing folders, GNOME on Wayland and on X11 does not report the program as unresponsive, and the window keeps redrawing. While a dialog is open, the document it was opened for cannot be changed or closed, and a second dialog cannot be opened. Canceling and confirming behave as today. *Crates:* `gui`. *Rules:* B3, B4, D1, F3.

## Evidence and scope decisions

- **Roadmap review.** The seven-reviewer synthesis records layout options, the evaluation plan, and decisions that depend on the baseline. [Review brief](../concepts_brief.md)
- **Paint.NET 5.2 screenshots.** The 16 screenshots cover the workspace, Edit, View, Image, Layers, Adjustments, all nine Effects submenus, and the File → Open format filter. Historical source and public documentation supplied additional File, Settings, and Help commands and full tool options. Verify submenus, parameters, and shapes that were closed in the screenshots during each phase.
- **Version 3.** OpenPDN-1 3.36.7 supplies the historical menus, actions, tools, codecs, and effects. Traceability examples include `CopyToClipboardAction`, `PasteInToNewLayerAction`, `CanvasSizeAction`, `CloneStampTool`, `RotateZoomEffect`, and `PdnFileType`. [Reviewed revision](https://github.com/nakijun/OpenPDN-1/tree/cca476b0df2a2f70996e6b9486ec45327631568c)
- **PDN validation.** Fixtures in `tests/fixtures/pdn` (`Untitled`, `Untitled3`, `oldPDN3510`, and `FlattenBlendTest`) are used by `tests/pdn_compat.rs` to verify exact compositing against `oldPDN3510-reference.png` and round-trip all 14 blend layers. Extend coverage in phase 1 against Paint.NET 5.2 references.
- **Scope.** The plan covers the editing features identified in the cited sources. Layer folders and high bit depth are planned in [Paint.NET 6.0 readiness](#paintnet-60-readiness--high-bit-depth-and-layer-folders). Consider text layers, masks, and adjustment layers after the proposed Paint.NET 5.2 parity. [Official roadmap](https://paint.net/roadmap.html)
