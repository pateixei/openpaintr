# Effect Plugins — Implementation Plan

**Status: in progress.** Decisions E1, E2, and E4 were approved by the project owner on December 8, 2026. Step 1 is prepared.

This plan delivers roadmap items **5B** and **5C**: the effects of Paint.NET 5.2 as `.openpdnr-plugin` packages. It starts from the [plugin engine plan](plugin-engine-plan.md), whose steps 0–6 are done, and from the collection made in Paint.NET 5.2.1 on December 8, 2026.

## 1. What the collection supports

The collection has one result per effect: one opaque 768 × 512 photo, at the values each dialog opened with. All 48 files were checked for size and format, compared with the input, and looked at.

| Group | Effects | What the result can prove |
| --- | --- | --- |
| **A. Ready (28)** | See section 3. | A pixel comparison, at one setting, on opaque pixels. |
| **B. Whole image (9)** | Radial Blur, Zoom Blur, Bulge, Polar Inversion, Spherize, Tile Reflection, Twist, Waves, Quantize / Dither | The same, but the 1.0 contract cannot express them well (decision E1). |
| **C. Random or procedural (9)** | Linocut, Pointillism, Stained Glass, Crystalize, Dents, Frosted Glass, Add Noise, Clouds, Turbulence | Look and statistics. Their random sequences are unknown, so pixels are not expected to match. |
| **D. No reference (2)** | Drop Shadow, Straighten | Nothing: both results equal the input. The second collection added references for both (see step 4). |

Three gaps apply to every group:

- **Parameters.** `inventario.csv` is not a specification. It has no minimum or maximum, gives one number for centers and colors, and in places takes the dialog's title for a label (`Linocut = Parallel`, `Clouds = 250`). It may also have missed check boxes and lists.
- **Alpha.** The photo is opaque, so nothing shows how an effect treats transparency.
- **Other settings.** One setting does not determine a formula. It cannot show how the result changes with a parameter.

So group A can be *started* now. No effect is *finished* until the second collection (step 1) confirms it.

## 2. Decisions for the project owner

| # | Decision | Recommendation |
| --- | --- | --- |
| E1 | **Effects that read far from the pixel.** A tile sees at most 1024 pixels around it. That breaks group B on larger images, and even at the limit a 256-pixel tile needs a 2304 × 2304 input, 21 MB per tile. A reduction is no way out: it covers only the selection's bounds. | **Accepted.** Let an entry ask the host for source regions. Design it **before step 9 of the engine plan freezes 1.0**, since it changes what a package may import. Group B waits for it. |
| E2 | **One package per effect.** The manifest allows several entries, but no call in the contract says which entry is running, so entries of one package cannot differ. | **Accepted: fix the contract before the freeze.** One package per effect, as `org.openpaintr.effects.<name>`. A package holds exactly one entry (settled on December 9, 2026). |
| E3 | **Shipping the packages.** Decision D7 embeds the official packages in the program, but no code does so yet. Embedding built packages also means deciding where they are built. | Implement D7 in step 2. Settled by the project owner on December 9, 2026: the build script of `openpaintr-plugins` compiles the packages from `sdk/effects/` on every build and embeds them; they are not committed, and a test checks a SHA-256 list of their sources. |
| E4 | **GPU.** 5B asks for a WGSL path, which needs step 7 of the engine plan. | **Accepted.** Deliver the CPU path first; it is the reference anyway. Add WGSL after step 7, starting with Gaussian Blur. 5B stays open until then. |
| E5 | **Sources.** The Paint.NET 5.2 license restricts derivative works. | Use public documentation, our own measurements, and published algorithms. Do not decompile. An excerpt of the 3.36 source follows [references.md](references.md): record file and revision, and keep the notice. |

## 3. The 28 ready effects, in waves

Each wave shares code, so its first effect is the expensive one. 5B effects are in bold.

| Wave | Effects | Shared work |
| --- | --- | --- |
| **1. First six** (5B) | **Gaussian Blur**, **Square Blur**, **Sharpen**, **Pixelate**, **Edge Detect**; and **Add Noise**, from group C | Separable kernels, alpha-weighted sums, seed |
| **2. Point and cell** (5) | Vignette, Red Eye Removal, Ordered Dither, Halftone, Mosaic | Document coordinates independent of tiles |
| **3. Edges** (3) | Emboss, Relief, Outline | Directional kernels, local histograms |
| **4. Blurs** (6) | Motion, Fragment, Median, Surface, Sketch, Bokeh | Wave 1 kernels and wave 3 histograms |
| **5. Compound** (7) | Morphology, Reduce Noise, Oil Painting, Glow, Soften Portrait, Pencil Sketch, Ink Sketch | Combinations of waves 1–4 |
| **6. Fractals** (2) | Julia, Mandelbrot | Supersampling; no source pixels |

That is 5 + 5 + 3 + 6 + 7 + 2 = 28, plus Add Noise: it belongs to 5B, and only needs a statistical test.

**Afterwards:** group B once E1 is settled, the other eight of group C; group D now has references and is implemented (step 4).

## 4. Steps

### Step 1 — Second collection, and a specification per effect

Prepared here and run by Opencode in the Windows VM. Wave 1 first; later waves can follow while wave 1 is written.

- **Dialogs:** a screenshot of each, with every control, and limits found by typing values out of range.
- **Inputs:** the committed `source.png` (with transparency) and `cube.png` of `tests/fixtures/adjustments`, plus the photo. Small test patterns for kernels: one white pixel, an edge, and a transparent border.
- **Settings:** the default, the minimum, the maximum, and one value per parameter changed alone.
- **Random effects:** two runs at the same setting, to learn whether Paint.NET repeats its own result.
- **Drop Shadow and Straighten:** a transparent input and an angle other than zero.

*Acceptance:* each wave 1 effect has a complete parameter table and references. Only generated inputs and their results enter the repository; the photo stays out unless its license is confirmed.

*Result of the first batch (2026-12-09, Paint.NET 5.2.1):*

- **Dialogs:** all 48, with 212 controls, their defaults, and their limits. Six controls had unconfirmed limits: the minimum of Fragment Blur's Rotation and of Emboss's Angle, and both limits of Waves' Lobes, Damping, Center X, and Center Y. None is in wave 1. *All confirmed on December 10, 2026:* Rotation and Angle run from 0 to 360 and wrap around; Lobes 1–64, Damping 0–100, Center X and Y −2 to 2. Those four Waves controls are enabled only with Pattern = Spiral. The SDK's `center_offset` control accepts only −1 to 1, so Waves' centers need a wider control before its wave.
- **Tests:** 134 of 134. Every output is 32-bit and has the input's size.
- **Sharpen** leaves the isolated pixel and the hard edges unchanged at every setting, and the photo unchanged at the minimum Amount. Those references are kept: the plugin must reproduce the absence of change too.
- **Add Noise** does not repeat itself. Two runs at the same setting differ by up to 255 per channel, because Paint.NET draws a new seed on each run. Its references are statistical, as section 5 says for random effects.

### Step 2 — Foundations ✓

- **Built-in packages** (E3), and a `sdk/effects/` folder built by CI like `sdk/test-packages/`.
- **SDK:** `sin`, `cos`, `atan2`, and `pow` from `libm`; alpha-weighted accumulation; kernels; bilinear sampling. Private to the effects until a second one needs it.
- **Reference test:** runs a package on an input through the engine's host and reports the maximum and mean difference per channel against Paint.NET's file.

*Crates:* `plugins`, `gui`, `cli`, and the SDK outside the workspace. *Rules:* A1, A5, A7, D1, D2, F1.

*Acceptance:* one trivial built-in package appears in the menu and in `openpaintr operations` with nothing installed.

*Signed off by the project owner on December 9, 2026:* the reference fixtures and comparison harness, the SDK's `libm` functions, and built-in packages compiled by the build script of `openpaintr-plugins` (decisions D7 and D8 as revised that day). Bilinear sampling and shared kernel helpers wait for the first effect that needs them.

### Step 3 — Pilot: Gaussian Blur ✓

One effect from start to end, to fix the pattern and the tolerances before copying it.

*Acceptance:* section 5, plus the owner's review of the pattern.

*Progress, December 9, 2026.* The package is `sdk/effects/gaussian-blur/`, built into the program by step 2. Paint.NET's model, fitted to 90 references (tests 1–23 and 201–272 of `tests/fixtures/effects/`): linear light, premultiplied alpha, separable passes, mirror border; Quality 1–3 use a half-width equal to the largest odd integer not above `ceil(radius)` with `σ = radius / 3`; Quality 4 uses `ceil(radius)` with `σ² = (radius / 3)² + 1/6`. 60 of 90 cases meet the proposed target. The owner accepted the measured per-case tolerances, and the comparison of color only where the expected alpha is at least 32, and asked to **investigate before wave 1** the remaining differences: Quality 1 and 2 from radius 5 (a faster, lower-resolution path in Paint.NET), Quality 3 from radius 7 on semi-transparent edges, radius 300, and the Quality 4 residual. The owner checked the effect in the Effects menu, on a selection and on the whole picture. The eight cases of `tests/fixtures/effects/determinism-cases.txt` give identical bytes on Linux, macOS (x86_64), and Windows 11 (x86_64, an executable cross-compiled from Linux). A performance measurement, to look for optimizations, comes later. *Signed off by the project owner on December 9, 2026; benchmarks deferred by the owner.*

### Contract change (E1 and E2)

Runs beside steps 2 and 3, and must land before step 9 of the engine plan freezes 1.0. The design comes first, for the owner's approval, because it touches the sandbox's import rule and the golden tests. It is proposed in [plugin-contract-changes-design.md](plugin-contract-changes-design.md).

*Acceptance:* a test package reads a pixel more than 1024 pixels away, and cancellation and the limits still hold. A package with two entries is refused. The owner settled the design on December 9, 2026, and signed off the implementation the same day.

### Steps 4–9 — Waves 1 to 6

The rest of wave 1, then one step per wave. Each is signed off on its own.

*Progress of wave 1, December 10, 2026.* The other five effects are packages in `sdk/effects/`, each with its own reference test in `crates/openpaintr-plugins/tests/`, a tiles test, and a selection test:

| Effect | Package | Model fitted to the references | Cases within the target |
| --- | --- | --- | --- |
| Square Blur | `square-blur` | Gaussian Blur's pipeline with a box kernel; half-width `ceil(radius)`, the two outer taps weighted by the radius's fraction | 14 of 14 |
| Sharpen | `sharpen` | Unsharp mask on Rec. 601 luminance (5-tap kernel, clamp border), with a soft threshold; impulses and hard edges saturate and do not change | 18 of 18 |
| Edge Detect | `edge-detect` | Sobel on straight sRGB, response `strength · (gx² + gy²)`, opaque output; Blurring is a Gaussian pre-blur with `σ = Blurring` | 18 of 18 |
| Pixelate | `pixelate` | Cells anchored to the document through declared source regions; the default down-scale averages four bilinear taps at Direct3D's standard 4× multisample positions, in linear light | 15 of 15 |
| Add Noise | `add-noise` | Gaussian noise with `σ = Intensity² / 64`, Color Saturation blending each channel's draw with their Rec. 601 luminance; a stateless hash of the seed and the document coordinates | 14 of 15, by statistics |

Edge Detect lacks Paint.NET's fourth control, **Overlay Edges** (a check box, unchecked by default), which has no reference yet; it waits for the next collection. Not covered by a reference yet: Edge Detect's Prewitt, Pixelate's anchor and its other down- and up-scaling modes. Add Noise's test 111 misses the mean by 1.35 levels, within the spread of two identical Paint.NET runs (tests 118 and 119).

The investigation of Gaussian Blur that the owner asked for found that, from radius 5 at Quality 1 and 2 and from radius 7 at Quality 3, Paint.NET keeps each pass only at even coordinates and interpolates the odd ones; Quality 4 never does. With that rule, 72 of its 90 cases meet the target, up from 60. Open: Quality 1 and 2 from radius 10, Quality 3 from radius 20 on the semi-transparent edge, radius 300, and the Quality 4 residual.

`tests/fixtures/effects/determinism-cases.txt` now lists 20 cases over the six effects, as `<package> <input> <parameters>`. On December 10, 2026, all 20 gave identical bytes on Linux, Windows (cross-compiled build), and macOS (native build, Rust 1.100.1). The owner checked the effects in the program. *Wave 1 signed off by the project owner on December 10, 2026; benchmarks deferred.* Its open points (Overlay Edges, Prewitt, Pixelate's other modes and anchor, and the remaining Gaussian Blur differences) are covered by the next collection.

*Group D, December 10, 2026.* Drop Shadow and Straighten are packages too, fitted to tests 120–134:

| Effect | Package | Model fitted to the references | Cases within the target |
| --- | --- | --- | --- |
| Drop Shadow | `drop-shadow` | The input's alpha blurred with Gaussian Blur's Quality 3 model (transparent border), then sampled bilinearly at the offset (−45° points down and right), times Opacity and the color's alpha, drawn under the input in linear light | 6 of 6 |
| Straighten | `straighten` | Rotation about the document center (positive is counter-clockwise), zoomed by `\|cos θ\| + max(W/H, H/W) · \|sin θ\|` so no corner is empty; Catmull-Rom bicubic in linear light, premultiplied, through declared source regions | 3 of 6 |

Straighten's three other cases differ by 4 to 7 levels on one or two pixels of a black-to-white step, where a difference of 0.002 in linear light becomes several sRGB levels; their mean differences stay below 0.01. Its dialog limits Angle to ±45°, as Paint.NET does, with a number control: the SDK's angle control has no limits. Not covered by a reference yet, and part of the next collection: Drop Shadow's color and Only draw shadow, Straighten's Bilinear and Nearest Neighbor. Four more determinism cases cover both effects; all 24 give identical bytes on Linux, Windows, and macOS. *Group D signed off by the project owner on December 10, 2026, with Straighten's own tolerance; benchmarks deferred.*

*Fourth collection and wave 2, signed off by the project owner on December 10, 2026.* Tests 301–805 (see `tests/fixtures/effects/README.md`) cover waves 2 to 6, group B, and the options of wave 1 and group D that had none. With them:

- **Edge Detect** gains Paint.NET's Overlay Edges: the edges are subtracted from the source in sRGB, keeping its alpha. Prewitt meets the target as implemented. Three overlay cases (777, 778, 784) miss the max target by 11 to 23 levels on a few pixels beside the strongest edges (means at most 0.15).
- **Pixelate:** Anisotropic is trilinear filtering, at `log2(cell size)`, of a mip chain whose levels span the whole document (`size >> level` texels each); it misses the max target by 6 levels on a few border cells (785, means at most 0.14); Bicubic, Bilinear, Nearest Neighbor, both up-scaling modes, and the anchor meet the target as implemented. Bicubic (High Quality) stays an approximation (mean 1.8): Direct2D's high-quality cubic downscale is not reproduced.
- **Drop Shadow:** Only draw shadow, a colored shadow, and the largest radius and distance meet the target. Paint.NET's Color control has no alpha field.
- **Straighten:** Bilinear meets the target. Nearest Neighbor (802) differs on a handful of pixels whose sample point falls between two source pixels (max 149, means at most 0.01), and 803 and 805 miss the max target by 3 and 6 levels on hard edges, as 127 and 130 do; 6 of 11 cases miss on max only, all means at most 0.07.
- **Vignette** (`vignette`): `cos(t² · π/2)⁴` falloff in linear light over `Radius · min(W, H)`, centered by the offset; 11 of 11. Every reference input is square, so `min(W, H)` and the circular shape on non-square images are not yet verified, nor are centers relative to a selection.
- **Ordered Dither** (`ordered-dither`): per-channel sRGB quantization with a centered threshold anchored to the document, rounding ties to even; 15 of 15 bit-exact (Bayer, Spiral, Dual Spiral). Blue Noise and White Noise have no reference; a Blue Noise matrix is built once per instance and seed, not per tile.
- **Red Eye Removal: pending, by the owner's decision.** The correction is per pixel: red loses `2.2 t` and green and blue gain `t`, with `t ≈ k · (R − max(G, B))` and `k` about 0.15, 0.26–0.29, and 0.28 at Strength 1, 3, and 5. But Paint.NET first detects a single disc, a "pupil", and corrects only inside it (apparently Windows GDI+'s `RedEyeCorrection`, whose detection is not public, and E5 rules out decompiling). Proposed when it resumes: the measured correction on red pixels inside the selection, measured only where Paint.NET corrects, plus a collection with a selection around a red eye. A draft package is kept outside the repository.

## 5. Acceptance criteria of each effect

- **Fidelity:** within a tolerance stated before sign-off, on every reference. Proposed start: at most 2 levels per channel, and a mean of at most 0.5. An effect that cannot meet it states its own value and why. Random effects compare mean, variance, and coverage.
- **Tiles:** no seams. The result is the same whether computed in one tile or many.
- **Selection and alpha:** respects the antialiased and feathered mask, and transparent pixels do not bleed color.
- **Determinism:** identical bytes on Linux, Windows, and macOS.
- **Interface:** Paint.NET's parameters, defaults, category, and order; labels in all ten languages, in the package's own catalogs.
- **Shortcuts:** a stable `plugin.*` action, configurable.
- **Public API only:** no change to the menus or the host. `plugin check` and `plugin test` pass.
- **Project checks:** the verification commands of [architecture.md](architecture.md) and the plan reviewer. Benchmarks only at sign-off.

## 6. Risks

- **CPU cost of wide blurs.** Wasm on bytes, with a wide halo per tile, may be slow to preview. The pilot shows it early; GPU passes and running sums are the answers.
- **Formulas that do not reveal themselves.** Pencil Sketch, Ink Sketch, Soften Portrait, and Sketch Blur combine several steps. They are last for that reason, and may settle for a wider tolerance.
- **Fifty packages at startup.** Each compiles in the background. Measured at sign-off, as the engine plan already asks.
