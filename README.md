# OpenPaintR

A layered raster image editor written in Rust for Linux, with an interface and workflows inspired by [Paint.NET](https://www.getpaint.net). It opens and saves Paint.NET documents (`.pdn`) with their layers, and the graphical editor and the command line share one document and layer engine.

> **Status: alpha (0.6.0-alpha).** The editor is usable but incomplete; formats, effects, and the plugin system are still being built. Expect rough edges.

## What it does today

- **Layered editing.** Layers with opacity, visibility, and the 14 Paint.NET blend modes, tabs for several documents, and a bounded undo history.
- **Tools.** Brush, Pencil, Eraser, Clone Stamp, Recolor, Paint Bucket, Gradient, Line/Curve, Shapes, Text, Eyedropper, selections (rectangle, ellipse, lasso, magic wand) with feather and tolerance, and move/transform.
- **Antialiasing everywhere.** Distance-field antialiasing (default) or 4×4 supersampling, in previews and in committed pixels.
- **Adjustments.** Black and White, Sepia, Posterize, Brightness / Contrast, Exposure, Hue / Saturation, Temperature / Tint, Invert Colors and Alpha, Auto-Level, and Levels, checked pixel by pixel against Paint.NET 5.2.
- **Effects.** 38 built in, from Gaussian Blur and Drop Shadow to Oil Painting and Halftone, each a sandboxed WebAssembly package made with the [public plugin kit](docs/extensibility.md).
- **Formats.** PDN (layers kept), PNG, JPEG, BMP, TGA, TIFF, GIF, WebP, DDS, JPEG XL, and JPEG XR.
- **Color profiles.** See, assign, and convert the profile of an image: sRGB, Adobe RGB, Display P3, ProPhoto RGB, or an ICC file. The canvas shows the colors converted to sRGB.
- **Your keys.** Paint.NET and Adobe shortcut profiles, both editable, for keyboard and mouse.
- **Ten languages.** English, French, Spanish, German, Brazilian Portuguese, Italian, Russian, Arabic, Simplified Chinese, and Japanese.
- **Command line.** `openpaintr convert`, `resize`, `flatten`, `apply`, and more, for batch work without opening the editor.

The full description of every feature is in the [detailed reference](docs/readme-detailed.md).

## Install

Download the `.deb` (Debian, Ubuntu) or `.rpm` (Fedora, openSUSE) package from the [releases page](https://github.com/pateixei/openpaintr/releases), then:

```sh
sudo apt install ./openpaintr_0.6.0-alpha-1_amd64.deb      # Debian, Ubuntu
sudo dnf install ./openpaintr-0.6.0-0.alpha.x86_64.rpm     # Fedora
```

Run `openpaintr` for the editor, or `openpaintr --help` for the command line. A Wayland or X11 session with Vulkan or OpenGL is required.

Previews for Windows (x64 `.zip`) and macOS (universal `.dmg`, unsigned: the first time, try to open it, then allow it under System Settings → Privacy & Security; before macOS 15, use Control-click → Open) are on the same page. Windows and macOS support is still being completed; see the [roadmap](docs/roadmap.md).

To build from source, use Rust 1.100 or later:

```sh
cargo run --release --locked
```

## Roadmap

The [roadmap](docs/roadmap.md) holds the acceptance criteria for every item. In short:

| Phase | What | State |
| --- | --- | --- |
| 1. Documents and layers | Files, tabs, layers, history, PDN round trip | Done |
| 2. Selection and navigation | Selections, clipboard, zoom, transforms, geometry | Done |
| 3. Tools and colors | Painting tools, color panel, configurable shortcuts, localization | Done |
| 4. Formats and color | Common formats, WebP, DDS, JPEG XL, JPEG XR, and color profiles are done; AVIF, HEIC, PSD, printing, and touch remain | In progress |
| 5A. Adjustments | The 13 Paint.NET adjustments (all but Highlights / Shadows and Curves are done) | In progress |
| 5. Plugins and effects | Portable `.openpdnr-plugin` packages (WebAssembly, WGSL, declarative UI) and the 48 Paint.NET effects (38 are built in) | In progress |
| Usability study | SUS sessions and workspace redesign | Planned |
| MCP server | Let AI agents edit images through the same engine | Planned |

## For contributors

- [Architecture](docs/architecture.md): the crates and the rules every change follows.
- [Plugin architecture](docs/plugin-architecture.md) and [extensibility guide](docs/extensibility.md).
- [Technical references](docs/references.md) and [third-party notices](THIRD-PARTY-NOTICES.md).

```sh
cargo test --locked --workspace
```
