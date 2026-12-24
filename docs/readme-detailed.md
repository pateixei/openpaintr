# OpenPaintR: detailed feature reference

This is the detailed history and reference of what OpenPaintR does today, kept from the original README. The [project README](../README.md) gives the short overview.

OpenPaintR is a raster image editor written in Rust for Linux. It has its own interface and workflows inspired by Paint.NET. The graphical editor and command-line interface share the same document and layer engine.

## Graphical editor

Run the editor on Linux with Wayland or X11 and OpenGL.

```sh
cargo run --locked
```

Switch between the light and dark themes with the sun and moon at the right of the title bar. The gear beside them opens **Preferences**, which groups the application's settings in sections (General, Appearance, Canvas, Performance, and Shortcuts) and applies them with **OK**; the Adobe profile opens it with `Ctrl+K`. The horizontal **Color Ribbon** sits below the contextual toolbar. Click the custom, black, or white swatch to select the primary color, then adjust its opacity on the slider beside the hue spectrum. Each swatch keeps its own opacity as you switch colors. Right-click a swatch in the Paint.NET profile or Alt-click it in the Adobe profile to assign it to the secondary color. The chevron opens the floating **Cores** (Colors) panel with an HSVA wheel, brightness and opacity controls, and expandable RGB, HSV, hex, and alpha inputs. It also offers 32 editable swatches, presets, and Paint.NET-compatible palette import and export in `AARRGGBB` text format. The active palette is stored in `palette.txt` in the [configuration directory](#user-files).

Tools are on the left, document tabs and the canvas are in the center, and the **Camadas** (Layers) and **Histórico** (History) panels are on the right. The bottom bar shows image dimensions, coordinates, and zoom. Use **Novo** (New) or the `+` button to create an image, or **Abrir** (Open) to open a Paint.NET document (`.pdn`) or import a PNG. **Arquivo → Abrir recentes** (File → Open Recent) lists recent files. Drag tabs to reorder them or switch with `Ctrl+Tab` and `Ctrl+Shift+Tab`.

The Layers panel lets you add, delete, duplicate, merge down, reorder by dragging, and import layers from files. Edit each layer's name, visibility, opacity, and blend mode. The History panel records strokes, selections, and layer changes. Click a history entry to return to that state, use **Ctrl+Z** to undo, or use **Ctrl+Y** (Paint.NET profile) or **Ctrl+Shift+Z** (Adobe profile) to redo. All open documents share one history memory budget: by default a quarter of physical memory, between 512 MiB and 4 GiB, adjustable under **Preferences → Performance**. When it is exceeded, the oldest entries of the least recently used documents are forgotten first, and each document keeps its latest entry.

After clicking the Layers panel, press **Insert** to create a transparent layer directly above the selected layer or **Delete** to remove the selected layer. The document keeps at least one layer. With focus on the canvas, **Delete** erases the selection.

**Save As** (`Ctrl+Shift+S`) offers every format that can be written, PDN first, and the chosen file becomes the document's. PDN retains RGBA pixels, layer order, names, visibility, opacity, and blend modes; files are written atomically. A document saved in a format that cannot keep all of it, such as several layers as PNG, stays marked as unsaved, and closing it offers to save it as PDN. The detail that JPEG compression discards does not count. **Save** (`Ctrl+S`) writes the document's file: at once for PDN, and for another format when it was saved from here and still keeps everything; otherwise it shows the options first, so an opened image is not replaced without confirmation. A file opened only in part, such as an animation, is not written back. **Export** writes a copy in a format other than PDN, with a preview and the format's options, and changes nothing else. An asterisk marks documents with unsaved changes. Closing a tab or the application prompts for confirmation before discarding changes. File dialogs use the Linux desktop portal.

### Painting and selection

The toolbox includes Brush, Pencil, Eraser, Eyedropper, Clone Stamp, Recolor, Paint Bucket, Gradient, Line/Curve, Shapes (26 presets and Freeform), Text, Rectangle and Ellipse Select, Lasso, Magic Wand, Hand, Zoom, and Move/Transform Pixels. The contextual toolbar exposes the options for the active tool, including hardness, spacing, fill patterns, and blend or overwrite modes where applicable.

Rectangle Select, Ellipse Select, Lasso, and Magic Wand support Replace, Add, Subtract, Intersect, and XOR, plus **Feather (0–100%)**. Hold `Shift` to constrain a rectangle or ellipse to a square or circle, and use `Ctrl` or `Alt` to combine selections. While drawing a rectangle or ellipse, hold the right mouse button in the Paint.NET profile or `Space+Click` in the Adobe profile to move the outline. The **Seleção** (Selection) menu offers Select All (`Ctrl+A`), Deselect (`Ctrl+D` or `Enter`), Invert (`Ctrl+I`), Fill with the current color (`Backspace`), and Erase (`Delete`). Click outside the selection or press **Esc** to clear it.

Magic Wand, Paint Bucket, and Recolor share **Color Tolerance (0–100%)** and premultiplied or straight alpha matching. The Paint Bucket fills contiguous or global matches (`Shift+Click` for global fill in the Paint.NET profile), samples the active layer or the composite, and recomposes supported antialiased edge transitions. It respects the selection's coverage. Set the Clone Stamp source with `Ctrl+Click` (Paint.NET) or `Alt+Click` (Adobe). Gradient supports seven shapes, including linear, reflected, diamond, radial, conical, and two spiral directions, plus repetition, color or transparency modes, and dithering. Text supports direct entry, font, size, style, and alignment, with one history entry per confirmed edit.

Over the canvas, **Ctrl+Shift+wheel up** increases stroke width and **Ctrl+Shift+wheel down** decreases it by 1 px per notch. The gesture applies to Brush, Pencil, Eraser, Clone Stamp, Recolor, Line/Curve, and Shapes. Lines, curves, and shapes update in the preview. The Pencil starts at 1 px and has its own width setting. The editor applies **4×4 SSAA** to strokes, selections, and fill edges in previews and when committing pixels to a layer.

### Editing and navigation

In **Editar** (Edit), copy the active layer or the flattened composition. Paste to the active layer, a new layer, or a new image. A paste into the active layer can be positioned or transformed with handles before you commit it. Pasting into a new image opens a separate tab and preserves the source. You can copy and combine selection masks within the application. Pasting or importing a layer from a document in another color space converts its colors to the document's profile and says so. A PNG that states Display P3 by `cICP` opens with that profile, and a file for HDR opens with a warning that it is shown without tone mapping.

Use **Mover/transformar máscara** (Move/Transform Mask) or **Mover/transformar pixels** (Move/Transform Pixels) to transform them separately. The handles support copying or resizing from the center with `Ctrl` or `Alt`, and aspect-ratio or 15° angle constraints with `Shift`. When transforming pixels or a mask, or editing a gradient, line, curve, shape, or text, drag the handles or nudge with the arrow keys. Press **Enter** to commit or **Esc** to cancel and restore the layer.

The **Exibir** (View) menu controls zoom, the pixel grid, and rulers. Zoom with `Ctrl+wheel` in the Paint.NET profile or `Alt+wheel` in the Adobe profile. The Zoom tool (`Z`) supports drag-to-region zoom in the Paint.NET profile and scrubby zoom in the Adobe profile. Pan with the Hand tool, middle mouse button, or `Space` while dragging. In the Adobe profile, double-click the Hand icon to fit the window or the Zoom icon to return to actual size. Rulers and coordinates can show pixels, inches, or centimeters. Documents without a valid physical resolution use 96 DPI.

The **Imagem** (Image) menu crops to a selection, resizes images or the canvas, flips, rotates, and flattens. **Color Profile…** assigns a profile (the pixel values stay and the colors change) or converts the pixels to one (the colors stay), for sRGB, Adobe RGB, Display P3, ProPhoto RGB, or an ICC profile file. Documents in another space are shown converted to sRGB. Canvas Size supports an anchor. You can also enter canvas resizing with `Ctrl+double-click` at the bottom-right corner, drag the boundary, and press `Enter` or `Ctrl` to confirm or `Esc` to cancel. The **Camadas** (Layers) menu includes **Girar/Zoom** (Rotate/Zoom) with a preview. In the Paint.NET profile, `Ctrl+Shift+Z` opens Rotate/Zoom and `Ctrl+Y` redoes an edit. In the Adobe profile, `Ctrl+Shift+Z` redoes an edit and `Ctrl+T` opens Free Transform.

### Shortcut profiles

Open **Preferences → Shortcuts → Keyboard and Mouse Shortcuts**. Select **Paint.NET** (the default) or **Adobe**, or duplicate a profile to customize keyboard and mouse bindings. Enter combinations such as `Ctrl+Shift+B` or `Ctrl+Wheel`, separate alternatives with `;`, and leave a field empty to remove its binding. Select **Salvar perfis** (Save Profiles) to apply changes. Profiles and the active profile are stored in `shortcuts.json` in the [configuration directory](#user-files). If it can't be written, the application reports the save error. [JSON Schema](shortcuts.schema.json)

### Text rendering

Text follows the antialiasing mode chosen under **Preferences → Canvas**. **Preferences → Appearance → Text rendering** selects one of two styles. **Sharp** (the default) draws heavier edges, rounds baselines to pixel rows up to 48 px, and uses the font's bold file when it exists (DejaVu and Liberation, among others). **Smooth** draws lighter edges at the exact position and simulates bold. Fonts without a separate bold file, such as the built-in ones, have simulated bold in both styles.

The family list of the Text tool holds the built-in families first and then every font installed on the system: in `~/.fonts`, `fonts/` under `$XDG_DATA_HOME` and each `$XDG_DATA_DIRS` entry on Linux; `%WINDIR%\Fonts` and `%LOCALAPPDATA%\Microsoft\Windows\Fonts` on Windows; `~/Library/Fonts`, `/Library/Fonts`, and `/System/Library/Fonts` on macOS. The fonts are found in the background after the window opens, so the list fills in a moment later; a font file is read again only when its family is first used. Collections (`.ttc`, `.otc`) give each of their families, and the bold face is the family's face nearest weight 700. Files over 128 MiB, damaged files, and files that are not fonts are skipped. A search field narrows the list, and the family under the pointer is previewed in its own face. The results of a search are kept until the search, the list, or the interface language changes, and at most 64 previews are kept drawn, the least recently shown going first. The chosen family is saved by name in `text.json` in the settings folder; if it is not installed when the program starts, the default font is drawn, a message says so once, and the choice is kept for when the font returns.

### Interface language

Choose a language under **Preferences → General**. The change takes effect when you confirm with **OK** and is saved in `language.json` in the [configuration directory](#user-files). The first launch uses a supported system language or falls back to English. The bundled catalogs cover English, French, Spanish, German, Brazilian Portuguese, Italian, Russian, Arabic, Simplified Chinese, and Japanese. Arabic labels read right to left within the existing editor layout. System file-picker controls use the desktop's language.

At startup, OpenPaintR adds to or overrides its bundled catalogs from these locations, each one taking precedence over the previous ones:

1. `openpaintr/translations/` in each directory of `$XDG_DATA_DIRS` (defaults to `/usr/local/share` and `/usr/share`; the first listed directory wins);
2. `translations/` beside the executable;
3. `$XDG_DATA_HOME/openpaintr/translations/` (defaults to `~/.local/share/openpaintr/translations/`). In portable mode, or with `OPENPAINTR_DATA_DIR`, `translations/` in the data directory replaces this one.

The working directory is not searched. Only regular files of up to 1 MiB are loaded. To add a language, save a flat JSON object under a lowercase locale filename such as `nl-nl.json` and restart. Use `language-name` to set its name in the language menu. Use [`en-us.json`](../translations/en-us.json) as the key reference and keep numbered placeholders such as `{0}` intact. Missing messages in an additional language fall back to English.

### User files

| Files | Location |
| --- | --- |
| `settings.json`, `language.json`, `shortcuts.json`, `palette.txt` | `$XDG_CONFIG_HOME/openpaintr/` (defaults to `~/.config/openpaintr/`) |
| `recent.json` | `$XDG_STATE_HOME/openpaintr/` (defaults to `~/.local/state/openpaintr/`) |

**Portable mode.** When a file named `portable` exists beside the executable, all of these files and your translations are kept in a `data/` directory beside it. If that directory can't be written, saving reports an error; nothing is written elsewhere. For development and tests, set `OPENPAINTR_DATA_DIR` to an absolute path to use that directory in any mode.

**Upgrading.** Earlier versions kept `atalhos.json`, `paleta.txt`, and `recentes.json` beside the executable. When the corresponding new file doesn't exist yet, OpenPaintR copies the old one to its new name and location, and leaves the old file untouched.

### Window controls

The menu bar includes light and dark theme buttons and controls to minimize, maximize or restore, and close the window. Drag the empty part of the menu bar to move the window, double-click it to maximize or restore, and drag an edge or corner to resize. Closing the window prompts you about unsaved documents.

## Core and command line

The core provides an 8-bit-per-channel RGBA canvas, canvas-sized layers, pixel editing, and bottom-to-top compositing across all 14 Paint.NET blend modes, accelerated by SIMD kernels from `jflib-gfx`. Each layer has a name, visibility, opacity, and a blend mode. The demo generates a 320 × 240 image with two overlapping shapes on a transparent background.

The code is a Cargo workspace. Each crate depends only on those listed before it, and only the interface depends on egui and the windowing libraries.

| Crate | Contents |
| --- | --- |
| `crates/openpaintr-core` | Documents, pixels, blending, the PDN and PNG codecs, limits, and diagnostics |
| `crates/openpaintr-codecs` | Every file format behind one codec interface and registry |
| `crates/openpaintr-engine` | The editor and its history, selections, rasterizers, and tool sessions |
| `crates/openpaintr-cli` | The command line, on the engine |
| `crates/openpaintr-gui` | The editor window, shortcuts, translations, clipboard, and dialogs |
| `crates/openpaintr` | The `openpaintr` program, which starts the interface or the command line |

Use Rust 1.100 or later and Cargo. After downloading dependencies with `cargo fetch --locked`, you can run the commands offline.

```sh
cargo test --locked --offline --workspace
cargo run --locked --offline --no-default-features --features parallel -- demo openpaintr-demo.pam
cargo run --locked --offline --no-default-features --features parallel -- demo-png openpaintr-demo.png
cargo run --locked --offline --no-default-features --features parallel -- convert input.png output.pdn
```

Use a new output path for each run. The CLI preserves existing files.

### Command line

The commands inspect and edit images without opening the editor. They run the same operations as the interface. An input is recognized by its contents, whatever its name, and the extension of an output chooses its format. A PDN output keeps the layers; other formats merge the visible ones. Run `openpaintr --help` or `openpaintr <command> --help` for every option.

| Command | What it does |
| --- | --- |
| `info [--json] <input>` | Shows the dimensions, resolution (DPI), and each layer's name, visibility, opacity (0 to 255), and blend mode, from bottom to top; the text report also shows the number of hidden layers when there are any |
| `convert <input> <output>` | Converts between the supported formats |
| `flatten <input> <output>` | Merges the visible layers into one |
| `assign-profile --profile <name\|file> <input> <output>` | Gives the image a color profile and keeps its pixel values, so the colors look different. The profile is `srgb`, `adobe-rgb`, `display-p3`, `prophoto-rgb`, or the path of an ICC profile (`.icc` or `.icm`) Naming the space the image already has (no profile counts as sRGB) changes nothing, unless the file's `cICP` chunk states another space, which is then rewritten. |
| `convert-profile --profile <name\|file> [--black-point-compensation] <input> <output>` | Converts the pixels of every layer from the image's profile to another, so the colors look the same |
| `resize --width <px> --height <px> [--method nearest\|antialiased\|bilinear] <input> <output>` | Scales the image. With one of the two sizes, it keeps the proportions. The default method is `antialiased` |
| `canvas-size --width <px> --height <px> [--anchor <anchor>] <input> <output>` | Changes the canvas without scaling. A missing size stays. Anchors are `top-left`, `top`, `top-right`, `left`, `center` (default), `right`, `bottom-left`, `bottom`, and `bottom-right` |
| `rotate --degrees 90\|180\|270 <input> <output>` | Rotates clockwise |
| `flip --direction horizontal\|vertical <input> <output>` | Mirrors the image |
| `export-layer <index> <input> <output>` | Saves the pixels of one layer, counted from 0 at the bottom, without applying its visibility, opacity, or blend mode |
| `png <input.png> <output.png>` and `pdn <input.pdn> <output.png>` | Convert to PNG, reading the named format whatever the extension |
| `demo <file.pam>` and `demo-png <file.png>` | Write the demonstration image |
| `formats` | Lists the file formats and their save options |
| `operations` | Lists the adjustments and effects, each by its identifier, with its parameters, their values, and their defaults |
| `apply <id> [--param <name>=<value>]... [--layer <index>] <input> <output>` | Applies an adjustment or effect, as `operations` lists them, to every layer or to the one given, counted from 0 at the bottom. Parameters not given keep their default; the primary color is black and the secondary white |

Save options follow `--option name=value`, once for each, as `formats` lists them, for example `--option compression=high`. When an input or an output cannot keep something, such as the layers or further frames, a warning says so on the standard error output; `png` and `pdn` give none.

To process several files, replace the output with `--out-dir <directory>` and list the inputs. Each output takes the name of its input and its format, or the one given with `--format`; `export-layer` writes PNG by default. The directory must exist. A file that fails is reported, and the others are still processed.

```sh
openpaintr resize --width 800 --out-dir small photos/*.png
```

Each output is written in one step, so it appears complete or not at all, and the limits on image sizes apply as in the editor. Errors go to the standard error output. The exit code is 0 on success, 1 if a command or any of its files failed, and 2 for wrong arguments.

Image rows are processed on several threads through the default `parallel` feature. Results do not depend on the number of threads; set `RAYON_NUM_THREADS` to limit it.

PNG goes through the `png` crate, and JPEG, BMP, TGA, TIFF, and GIF through the JFLib codecs, pinned to one version. These formats hold one image: opening them creates one 8-bit RGBA layer, and exporting them merges the visible layers. The [support matrix](roadmap.md#format-support-matrix) lists what each reads, writes, and cannot keep. Run `openpaintr formats` for the save options.

The `jflib-img-pdn` crate reads and writes layered Paint.NET documents. OpenPaintR preserves layer order, names, visibility, opacity, blend modes, and the ICC profile, resolution, and document and layer metadata supported by the codec. PSD support is planned, with Adobe Photoshop as the compatibility reference.

## Project documentation

- [Roadmap and acceptance criteria](roadmap.md)
- [Technical references and compatibility experiments](references.md)
- [Third-party notices](../THIRD-PARTY-NOTICES.md): the credits and notices that accompany distributions. **Help → About** lists every library and license in the program.
- [Architecture](architecture.md): the crates, the rules every change follows, and what checks them.
- [Plugin architecture](plugin-architecture.md) and [extensibility guide](extensibility.md) for the planned cross-platform `.openpdnr-plugin` format. The plan requires all effects to use WebAssembly, optional WGSL shaders, and a declarative UI.
