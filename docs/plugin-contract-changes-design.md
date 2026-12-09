# Plugin contract changes before the 1.0 freeze

**Status: decided by the project owner on December 9, 2026; implemented and signed off on December 9, 2026.** It designs decisions E1 and E2 of the [effects plan](effects-plan.md), accepted on December 8, 2026. The changes land before step 9 of the [plugin engine plan](plugin-engine-plan.md) declares `openpdnr:plugin@1.0.0` frozen. The decisions are listed in [section 7](#7-decisions).

## 1. Problems

**E1. Effects that read far from the pixel.** Today a tile sees its own pixels plus a halo of at most `MAX_HALO` (1024) pixels, and a reduction sees only the selection's bounds. Nine Paint.NET effects need more:

| Effect | What an output pixel reads |
| --- | --- |
| Radial Blur, Zoom Blur | Samples along an arc or a ray toward a center that may lie outside the image (Center X and Y go from −2 to 2). |
| Bulge, Spherize, Twist, Waves | One sample, through an inverse mapping, possibly far from the pixel. |
| Polar Inversion | One sample through `1/r`: pixels near the center read from anywhere in the image. |
| Tile Reflection | Samples within a tile of up to 1600 pixels, plus curvature. |
| Quantize / Dither | A palette from the whole selection, then error diffusion (Dithering level 0–8), where each pixel depends on the pixels processed before it. |

Even where a halo would do, it costs too much: a 256-pixel tile with a 1024-pixel halo is a 2304 × 2304 input, 21 MB per tile.

**E2. Several entries in one package.** The manifest allows several `entries`, but no call in the contract says which entry is running. A package cannot tell its entries apart.

## 2. Options for E1

| Option | How it works | Verdict |
| --- | --- | --- |
| A. Read source on demand | The package imports a host function that returns a rectangle of the source. | Rejected. It adds the first call from a package into the program, and the sandbox would have to guard it. |
| **B. Declared regions** | A new export returns, for each tile, the rectangles it needs; the host passes their pixels to `render-tile`. | **Chosen.** Calls stay pure: a package only receives data and returns pixels, and the import list does not change. The host knows in advance what each tile reads, which also suits the GPU. |
| C. Whole image | One call gets the whole source and returns the whole result. | Rejected. Fails above about 30 megapixels within 256 MiB, and has no parallelism or partial preview. |

Option B alone would fail on Polar Inversion: a tile near the center reads from the whole image, so a 48-megapixel photo would need 192 MB for one tile. Two rules remove that limit ([section 3.1](#31-declared-source-regions)): a tile may declare **many small rectangles** instead of one large one, and **the host splits a tile** whose regions exceed the budget.

Error diffusion needs something else: an order. Each pixel depends on **output** pixels already computed, which no reading of the source can give. A tile could recompute everything above it, but the bottom tile of an 8000-pixel image would redo 31 strips of work and read the whole width above it. So E1 has two parts: **declared regions** and **ordered strips**.

## 3. Design

### 3.1. Declared source regions

```wit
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

/// The rectangles of the source that rendering `region` reads, in document
/// coordinates. Called only when the manifest declares
/// `capabilities.source_regions`; the SDK's default returns an empty list.
export source-regions: func(
    ctx: operation-context,
    params: list<param-entry>,
    region: tile-region,
) -> result<list<source-rect>, string>;
```

`render-tile` and `render-strip` receive the blocks in the order the package declared them, as a new argument `sources: list<source-block>`. Entries without the capability receive an empty list.

- **Source.** The layer as it was before the operation: an immutable snapshot that the host already holds. Every tile reads the same pixels, so results do not depend on tile order, and CPU pixels stay identical on every system.
- **Borders.** Pixels of a rectangle outside the document follow the plan's border mode, as the halo does.
- **Capability.** A new manifest field, `capabilities.source_regions` (`bool`, required in schema version 2; see [section 5](#5-versioning)). Effects that only need a halo keep the halo.
- **Budget.** At most `MAX_SOURCE_PX` = 4,194,304 pixels (16 MiB) in all the rectangles of one call, and at most 4096 rectangles. Overlapping rectangles count each time.
- **Splitting.** When a tile's regions exceed the budget, the host splits the tile into four and asks again for each quarter, down to one pixel. Only a single pixel that still exceeds the budget fails, with a diagnostic. Splitting happens only where the reading is concentrated, such as the center of Polar Inversion, and the result does not depend on it.
- **Helpers.** The SDK merges nearby rectangles and gives a sample function that reads from the blocks, so a package does not search them by hand.
- **Cancellation and limits.** Unchanged: the epoch stops a call, and the 256 MiB instance limit holds.
- **Import rule.** Unchanged. No new import.

### 3.2. Ordered strips

`plan-render` chooses how tiles run:

```wit
enum schedule {
    /// Tiles in any order, in parallel: today's behavior.
    parallel-tiles,
    /// Strips as wide as the selection's bounds and 256 pixels high, one
    /// after another from top to bottom, each receiving the previous strip's carry.
    ordered-strips,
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

export render-strip: func(
    ctx: operation-context,
    params: list<param-entry>,
    region: tile-region,
    src-pixels: list<u8>,
    sources: list<source-block>,
    reduction: option<list<u8>>,
    carry: option<list<u8>>,
) -> result<strip-output, string>;
```

- **Carry.** Opaque bytes, at most 64 MiB, such as the error row that diffusion pushes into the next strip. The first strip receives `none`.
- **Like the reduction.** A component cannot have optional exports, so every package exports `render-strip`. The SDK's default returns an error, as it does for `reduce-tile`. With `ordered-strips`, the host calls `render-strip` and never `render-tile`.
- **Regions.** A strip may declare source regions too. The host does not split a strip, since its height is part of the schedule; a strip over the budget fails.
- **Previews.** One strip depends on all the strips above it, so a preview renders from the top of the selection's bounds down to the visible area, and the change of a parameter restarts it from the top. Rule C5 still holds for compositing and upload. Only the rendering of this schedule cannot be limited to the changed tiles. The progress bar shows the strips.
- **GPU.** None, by design: each strip waits for the one above it, and error diffusion is serial within a row. A plan with `ordered-strips` and a non-empty `passes` list is refused.

### 3.3. One effect per package (E2)

A package holds exactly one entry. The manifest keeps the `entries` array, limited to one item, so that a later version can allow more without changing the format ([section 5](#5-versioning)). The contract needs no entry key.

A developer who publishes several effects distributes several packages, and may bundle them in a ZIP of their own. How such a bundle is installed is the plugin manager's concern (step 8 of the engine plan), not the contract's.

### 3.4. GPU readiness

The GPU executor is still step 7 of the engine plan, after the Gaussian Blur pilot, as the roadmap orders it. This section only fixes now what step 7 will need from the contract, so that nothing in it changes after the freeze.

**A new reserved binding**, next to the five of [section 5.2 of the architecture document](plugin-architecture.md#52-gpu-pipeline-with-wgsl-shaders-gpupasses):

| Binding | WGSL declaration | Contents |
| --- | --- | --- |
| `@group(0) @binding(5)` | `var source: texture_2d<f32>` | The whole source at document size, `rgba8unorm`, read with `textureLoad` only. For an entry without `source_regions`, a 1 × 1 transparent texture. |

- **Why the whole source.** On the GPU, one upload of the source serves every tile, and the declared regions are not needed. They still serve the CPU path and decide whether the source fits the device.
- **Borders.** 1.0 has no sampler, so the shader applies the border mode itself to coordinates outside the document. The SDK's `gpu` module provides `source_load(p: vec2<i32>, border: u32) -> vec4<f32>` with the four modes of `border-mode`, numbered in their WIT order, so every package handles edges as the CPU path does.
- **`HostUniforms` unchanged.** The shader takes the document size from `doc_size` and the tile from `tile_origin`. It stays 80 bytes.
- **Device limits.** When the document is larger than the device's largest texture (often 8192 or 16384 pixels per side), the host renders the entry on the CPU, as it does without a device. The CPU path stays required for every entry.
- **Validation.** `gpu_wgsl: true` together with `source_regions: true` is allowed. Checking with `naga` that a shader declares binding 5 only as above belongs to step 7, which brings `naga` (already approved in decision D1).
- **Fidelity.** GPU pixels are compared with the entry's own CPU pixels, within a tolerance the entry states, because results may differ slightly between GPU vendors and drivers. The comparison with Paint.NET uses the CPU path, which is identical on every system.

## 4. Impact

| Crate or file | Change |
| --- | --- |
| `openpaintr-plugins` | The WIT; calling `source-regions` and `render-strip`; manifest schema version 2, with `source_regions` and one entry; a clear error for packages built for the earlier draft. |
| `openpaintr-engine` | `RenderPlan` gets `schedule`; the host gathers the declared regions within the budget, splits tiles, runs ordered strips, and keeps the carry. Native entries are unchanged: they return `parallel-tiles` and declare no regions. |
| `openpaintr-gui` | Only the preview's progress for ordered strips, with an existing translation key if one fits. |
| `openpaintr-cli` | `plugin check` validates the new manifest fields; `plugin test` runs both schedules. |
| `sdk/openpdnr-plugin-sdk` | The WIT; `source_regions` and `render_strip` with defaults; merging rectangles and sampling from blocks; in the `gpu` module, binding 5 and `source_load`. |
| `prototypes/operation-registry` | The WIT copy, which must stay identical. |
| Documents | [plugin-architecture.md](plugin-architecture.md) sections 3.1, 4, 5 (with binding 5 in the table of section 5.2), and 7; step 7 of [plugin-engine-plan.md](plugin-engine-plan.md), which gains binding 5, `source_load`, and the device-size fallback; [extensibility.md](extensibility.md); [plugin-manifest.schema.json](plugin-manifest.schema.json). |
| Test packages | Rebuilt with one entry each, plus two new ones: one that reads far regions, and one that diffuses error across strips. |

No crate gets a new external dependency (rules A1 and A3).

**Architecture rules.** A2 and B2, since the engine passes plain bytes and rectangles. A7: the source is the same snapshot on every system, so pixels do not depend on the system, the tile order, or the splitting. C5, with the exception for ordered strips stated in [section 3.2](#32-ordered-strips). D2: new errors are `Diagnostic` with translation keys. D4: the budget and the carry limit apply before allocating. F1: golden tests of today's test packages are committed first and stay unchanged. F3: each new test package fails without its change.

## 5. Versioning

**This change.** The contract keeps its name, `openpdnr:plugin@1.0.0`: it is not frozen until step 9. Version 0.4.0-alpha shipped the earlier draft, so:

- Packages built for 0.4.0-alpha fail to instantiate. The host recognizes the missing `render-strip` export and reports "built for an earlier draft of the 1.0 contract; rebuild it with the current SDK" instead of a linker error.
- The manifest moves to `schema_version` 2, because it gains `source_regions` and allows one entry. The host refuses version 1 with the same message. No package outside this repository is known to exist, so there is no migration path.

**After the freeze: incremental evolution.** The owner set this rule for every later change:

- **The contract is extended, never edited.** A `1.x` adds what it needs in a new interface or a new world, and a field of a frozen record keeps its type and meaning. A frozen schema gains optional fields only, under a new `schema_version`.
- **The engine keeps every earlier contract.** A package built for `1.0` still loads and runs after `1.1`, `1.2`, or `2.0`. The host links each package to the world it was built for and fills new inputs with neutral values.
- **Packages are tested by version.** Each frozen version keeps a test package built for it, and every later release runs it with its golden pixels.

The freeze in step 9 writes this rule into section 4 of the architecture document.

## 6. Acceptance criteria

- The three copies of the WIT are identical, and match section 4 of the architecture document.
- Today's test packages, rebuilt, give pixels identical to their golden tests.
- The far-reading test package gives identical pixels with 1, 4, and 16 workers, and with a budget small enough to force splitting. A single pixel over the budget fails with its diagnostic.
- The error-diffusion test package gives a result identical to a native single-threaded reference, and its preview matches the committed pixels.
- A manifest with two entries is refused with a diagnostic.
- A package from 0.4.0-alpha fails with the message of section 5.
- Binding 5 and `source_load` are written in the architecture document and the SDK's `gpu` module. Validating and running them is step 7's acceptance, which this proposal adds to the engine plan.
- The verification commands of [architecture.md](architecture.md) pass.

## 7. Decisions

Settled by the project owner on December 9, 2026:

1. **E1: declared regions** (option B), so that packages never call into the program, with many rectangles per tile and tiles split by the host.
2. **Ordered strips** in 1.0, for Quantize / Dither.
3. **E2: one effect per package.** A developer distributes several packages, bundled as they choose.
4. **The limits:** 4,194,304 pixels of declared regions per call, and 64 MiB of carry.
5. **The name `1.0.0`**, with packages from 0.4.0-alpha refused and asked to be rebuilt; after the freeze, the contract evolves incrementally and the engine keeps every earlier contract ([section 5](#5-versioning)).
6. **GPU:** the contract is ready for it now ([section 3.4](#34-gpu-readiness)), and the executor follows the roadmap, in step 7 of the engine plan.
