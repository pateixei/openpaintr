# File format registry: design note

Status: **approved by the project owner** and implemented, with the recommended answers to the four questions below. [What differs](#what-differs-from-this-design) is listed at the end. The item comes before [architecture plan item 6.3](architecture-improvement-plan.md#63-asynchronous-io) (asynchronous I/O), which builds on it.

## Goal

Adding a file format must mean writing one module and registering it. The interface, the command line, the background jobs of item 6.3, and later the MCP server learn about it from the registry, with no change of their own.

The [roadmap](roadmap.md#phase-4--color-formats-desktop-integration-and-performance) plans JPEG, BMP, GIF, TGA, TIFF, DDS, WebP, AVIF, HEIC, JPEG XL, JPEG XR, and PSD, and phase 5E adds third-party codecs as plugins.

## Today

| Where | What it assumes |
| --- | --- |
| `openpaintr-engine/src/files.rs`, reading | A file is PDN if named `.pdn`, and otherwise PNG |
| Same, writing | `SaveFormat` is an enum with two variants and their options |
| Interface | File filters and option controls are written per format. Saving means PDN, and exporting means PNG |
| Command line | Its own `Format` enum and extension rules |
| Clipboard | A second decoding stack (the `image` crate) reads copied PNG and JPEG files |
| `openpaintr-core` | `Document` carries PDN metadata, and layers carry PDN fields. PNG import keeps only the resolution, and PNG export writes neither resolution nor color profile |

## Design

### Where it lives

A new crate, `openpaintr-codecs`, between the core and the engine:

```text
openpaintr-core  ←  openpaintr-codecs  ←  openpaintr-engine  ←  openpaintr-cli, openpaintr-gui
```

- It holds the interface, the registry, and one module per format.
- It never touches the file system: codecs read from a source and write to a sink. Opening files and atomic writes stay in the engine (rule D5), and a codec cannot write where it should not.
- It is headless (rule A2). Each format can sit behind a Cargo feature, so a build can leave formats out.
- The core keeps the document model and does not grow a dependency for every format.

PDN and PNG start as adapters over the core's existing functions, so their bytes cannot change. Moving their implementations into the new crate is optional later work.

### What a format declares

Plain data, with no behavior, so that every front end can describe a format without running it:

```rust
pub struct Format {
    /// Stable identifier, such as `openpaintr.png`. The `openpaintr.` prefix is
    /// reserved for built-in formats; plugins use their package's identifier.
    pub id: FormatId,
    /// Translation key for the interface, and an English name for the command line.
    pub name_key: &'static str,
    pub name: &'static str,
    /// The first extension is the one given to new files.
    pub extensions: &'static [&'static str],
    pub media_type: &'static str,
    pub capabilities: Capabilities,
}

pub struct Capabilities {
    pub read: bool,
    pub write: bool,
    /// What survives a save.
    pub layers: bool,
    pub blend_modes: bool,
    pub alpha: Alpha, // Full, Binary, or None
    pub animation: bool,
    pub lossy: bool,
    pub metadata: MetadataKinds, // resolution, color profile, EXIF, XMP
    /// The largest side the format can store, if below the application's limit.
    pub max_side: Option<u32>,
}
```

### What a codec does

```rust
pub trait Codec: Send + Sync {
    fn format(&self) -> &Format;

    /// How sure the codec is that these first bytes are its format.
    fn probe(&self, head: &[u8]) -> Probe; // No, Possible, Certain

    fn decode(&self, input: &mut dyn Source, job: &mut Job) -> io::Result<Decoded>;

    /// The options of a save, as declarative data.
    fn options(&self) -> &[OptionSpec];

    fn encode(
        &self,
        document: &Document,
        options: &Options,
        output: &mut dyn Write,
        job: &mut Job,
    ) -> io::Result<()>;
}

/// What every read and write receives.
pub struct Job<'a> {
    pub limits: Limits,           // pixels, side, input bytes, decoder memory
    pub cancel: &'a CancelToken,  // checked between rows, tiles, or layers
    pub progress: &'a dyn Progress, // optional: a codec may report nothing
}

pub struct Decoded {
    pub document: Document,
    /// What the file held that the document does not.
    pub notes: Vec<Note>,
}
```

- **Errors** are diagnostics with translation keys (rule D2).
- **Limits** are the core's, passed in and enforced before allocating (rule D4). A codec cannot raise them.
- **Cancellation** is cooperative. The PDN library already accepts a cancel flag in both directions, and the PNG encoder's row loop can check one without changing its bytes. A codec that cannot stop midway finishes and its result is discarded: nothing is written after a cancellation, because the engine checks again before the atomic rename.

### Options

Each format declares its options, and one dialog draws them. The command line accepts them as `--option name=value`, and the MCP server derives its schema from the same list.

```rust
pub struct OptionSpec {
    pub key: &'static str,       // "compression"
    pub label_key: &'static str,
    pub kind: OptionKind,
    pub visible_if: Option<(&'static str, Value)>,
}

pub enum OptionKind {
    Integer { min: i32, max: i32, default: i32 },
    Choice { choices: &'static [Choice], default: &'static str },
    Toggle { default: bool },
    Color { default: [u8; 4] },  // such as the background behind removed alpha
}
```

These are the controls of the plugin [declarative UI](plugin-architecture.md#6-declarative-ui-uischema-and-host-rendering) (`SliderI32`, `Select`, `Checkbox`, `Color`, and its visibility rule), limited to what saving needs. When the operation registry moves `UiSchema` into the engine in phase 5, the two share one set of types; until then these live in the new crate and keep the same names and meanings.

Today's choices become options without changing their effect: PDN's compression level, and PNG's color depth and compression.

### Losses

The registry compares a document with a format's capabilities and returns what would be lost: layers merged, blend modes applied, transparency removed or reduced to one bit, colors or bit depth reduced, frames or metadata dropped, lossy compression, or size over the format's limit. The save dialog shows the list before saving, and the command line prints it as a warning. Decoding reports its own losses in `Decoded::notes`, such as frames or editable content that were not imported.

### Choosing the format

- **Reading:** the content decides. Every codec probes the first bytes; a certain answer wins, and the extension only breaks ties or identifies formats without a signature, such as TGA.
- **Writing:** the chosen format or the extension decides, as today.

This changes behavior in one way: a PNG file named `.pdn` opens as a PNG instead of failing, and a file of no known format reports "unsupported format" instead of "invalid PNG signature". The commands `png` and `pdn` keep naming the input format.

### Saving and exporting

The distinction follows capabilities instead of format names: a format that keeps layers and blend modes can be a project file, which **Save** writes and which tracks unsaved changes; any other format is an **Export**. Today that means PDN saves and PNG exports, unchanged. A format that keeps only part of a document, such as a future PSD writer, is offered as an export with its losses listed.

### Front ends

| Front end | From the registry |
| --- | --- |
| Open and import dialogs | One filter with every readable extension, then one per format |
| Save and export dialogs | The writable formats, their options, size estimate, preview, and losses |
| Command line | Accepted inputs and outputs, `--format` values, `--option`, help text, and a `formats` listing |
| Background jobs (item 6.3) | One job that decodes or encodes with a cancel token and progress, for any format |
| MCP server (later) | Format list and option schema |

### Adding a format

1. A module in `openpaintr-codecs/src/` implementing `Codec`, with its `Format` and options.
2. One line in the built-in registry.
3. Translation keys for its name and options in every catalog.
4. Its tests: round trips, limits, malformed input, cancellation, and reference files from the program that defines the format.
5. A new dependency, if any, approved and added to the architecture test and license policy.

### Plugin codecs (phase 5E)

The registry holds codecs behind the trait, so a provider that wraps `.openpdnr-plugin` packages can add entries at startup, as the operation registry does for effects. The design keeps that possible: identifiers are strings with a reserved prefix, descriptors and options are plain data, and codecs receive bytes rather than paths. The plugin interface itself (WIT, sandbox limits) is not part of this item.

## Checked against future formats

On paper only; no code or library was tried.

| Format | What it asks of the design | Covered by |
| --- | --- | --- |
| JPEG | Lossy, no alpha, EXIF orientation | Capabilities, loss list, background option, metadata |
| GIF | Animation, palette, one-bit alpha | `animation`, `Alpha::Binary`, a decode choice for frames |
| TIFF | Several pages, many compressions, 16 bits | Options, notes for pages and depth |
| TGA | No signature | `Probe::Possible` and the extension |
| PSD | Layers, much content that cannot be kept | Notes on decoding, `read` without `write` |
| AVIF, HEIC, JPEG XL | Slow, high bit depth, color information | Cancel and progress, depth loss, metadata |
| DDS | Block compression, mipmaps | Options, notes |

Two needs are **not** solved here. Choosing a page or frame while opening needs decode options, which would reuse `OptionSpec` when the first such format arrives. Bit depths above 8 are reduced on import until the document model supports them (roadmap, **High bit depth (RGBA64)**).

Metadata beyond what PDN and PNG handle today (color profiles, EXIF, XMP in a format-neutral form) belongs to the roadmap's **Color and metadata** item. The first format outside the core will need a public way to set a document's resolution.

## Libraries for future formats

To be decided by the **Common formats** item, after testing quality, malformed input, and performance. What a search shows today:

- The JFLib family, which already provides PDN, publishes codecs for every planned format, at version 0.2.1, with the same minimum Rust version. Its image options include a cancel flag, and its metadata record includes resolution, color profile, EXIF, XMP, and orientation. Its JPEG and TIFF crates carry the `IJG` and `libtiff` licenses, which [`deny.toml`](../deny.toml) does not allow yet.
- Other candidates exist (`image`, `tiff`, `gif`, `image-webp`, `jpeg-encoder`, `psd`).
- HEIC and AVIF need an evaluation of patents and cost before they are promised.

PNG stays on the `png` crate, so today's files do not change.

## The item

**6.6 File format registry** (before 6.3). Crates: a new `openpaintr-codecs`, plus `engine`, `cli`, and `gui`. Architecture rules A1, A2, A3, B1, D1 to D5, E1, E2, and F1.

| Step | Change |
| --- | --- |
| 1 | Golden tests of every current open, import, save, and export path: file bytes, options, errors, and which format saves or exports (rule F1) |
| 2 | The new crate: interface, registry, PDN and PNG adapters; architecture document and test updated |
| 3 | Engine and command line read and write through the registry; the two-variant `SaveFormat` and the command line's enum go away |
| 4 | The interface builds filters and the save dialog from the registry, with the loss list |

**Acceptance**

- PDN and PNG files are byte-identical to today's for every option, and the golden tests pass.
- A test-only format registered by a test appears in the open filters, the save dialog with its options and losses, and the command line, with no change to the engine, interface, or command line.
- A file is recognized by its content. Limits and cancellation are tested through the interface for both formats.
- New text is translated in every catalog.

The clipboard keeps reading copied files with its current library until the registry has a JPEG codec.

**Out of scope:** new formats, plugin codecs, color management, and moving the PDN and PNG code out of the core.

## Decisions

| # | Question | Decision |
| --- | --- | --- |
| 1 | A new crate, or modules in the core? | New crate: the core's dependencies stay small and formats can be left out of a build |
| 2 | Recognize files by content instead of extension? | Yes, accepting the two changed behaviors above |
| 3 | Keep **Save** for formats that preserve the document and **Export** for the others, or offer every format in **Save As** with its losses? | Keep the distinction: it is today's behavior, and it protects layers from being lost by saving |
| 4 | Add item 6.6 to the plan and a **File format registry** item to phase 4 of the roadmap, before **Common formats**? | Yes |

Question 2 accepts the two behaviors that change.

The project owner later changed the answer to question 3: **Save As** offers every writable format, and what a file does not keep leaves the document unsaved ([common formats design](common-formats-design.md#save-as-in-every-format)).

## What differs from this design

- Options have no visibility rule yet: no format needs one. They gained an optional heading, which the PDN compression level uses, and colors are opaque.
- `Codec` also changes the pixels of the save preview, so that the dialog needs to know no format.
- The clipboard is unchanged, including copied PNG files.
- A PNG save checks for cancellation before every row. A PNG read checks before and after decoding, so a cancelled read finishes decoding and is discarded.
- No codec reports losses on reading yet: PDN and PNG keep everything they read, as far as the document model holds it.

