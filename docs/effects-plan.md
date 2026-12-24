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

*Progress of wave 1, December 10, 2026.* The other five effects are packages in `sdk/effects/`, each with its own reference test in `crates/openpaintr-plugins/tests/effects/`, a tiles test, and a selection test:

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
- **Vignette** (`vignette`): `cos(t² · π/2)⁴` falloff in linear light over `Radius · max(W, H)`, centered by the offset; 12 of 12. Test 1015, on a 200 × 160 image, shows that the longer side counts. Centers relative to a selection are not yet verified.
- **Ordered Dither** (`ordered-dither`): per-channel sRGB quantization with a centered threshold anchored to the document, rounding ties to even; 15 of 15 bit-exact (Bayer, Spiral, Dual Spiral). Blue Noise and White Noise have no reference; a Blue Noise matrix is built once per instance and seed, not per tile.
- **Red Eye Removal: pending, by the owner's decision.** The correction is per pixel: red loses `2.2 t` and green and blue gain `t`, with `t ≈ k · (R − max(G, B))` and `k` about 0.15, 0.26–0.29, and 0.28 at Strength 1, 3, and 5. But Paint.NET first detects a single disc, a "pupil", and corrects only inside it (apparently Windows GDI+'s `RedEyeCorrection`, whose detection is not public, and E5 rules out decompiling). Proposed when it resumes: the measured correction on red pixels inside the selection, measured only where Paint.NET corrects, plus a collection with a selection around a red eye. A draft package is kept outside the repository.

*Kernel effects, December 10, 2026.* Emboss, Relief, Outline, Median Blur, and Motion Blur are packages too, fitted to the fourth collection and to tests 901–937 of a fifth (see `tests/fixtures/effects/README.md`):

| Effect | Package | Model fitted to the references | Cases within the target |
| --- | --- | --- | --- |
| Emboss | `emboss` | Each neighbor's Rec. 601 luma divided by the square of its alpha fraction, summed over a 3×3 kernel of the angle's cosine with a zero center, scaled by the center's alpha fraction and shifted by 128; the gray carries the source alpha, and a fully transparent pixel becomes `[128, 128, 128, 0]`; clamp border | 5 of 5 |
| Relief | `relief` | The same kernel with a center weight of 1, applied to each of the four straight channels, alpha included, each sum rounded and clamped to `[0, 255]` | 7 of 7, bit-exact |
| Outline | `outline` | Per-channel local histogram on a disk of radius `Thickness + 0.5`; ranks `area · (100 ∓ Intensity) / 200`; color `255 − (high − low)`, alpha the high rank; Thickness capped at 50 | 16 of 25 |
| Median Blur | `median-blur` | Per-channel local histogram on a disk of radius `Radius + 0.5`, rank `area · Percentile / 100`, clamp border | 17 of 28 |
| Motion Blur | `motion-blur` | 1D Gaussian sampled every `1/8` pixel (capped at 501 taps) along `(cos θ, −sin θ)` in `f64`, splatted bilinearly onto a sparse 2D integer kernel in premultiplied linear light (`σ = Distance / 6` over `±Distance / 2` when Centered, `σ = Distance / 3` over `[−Distance, 0]` when not); the unnormalized double weight is enabled only at exact ±180° Centered and ±90° trailing on negative sample coordinates, while other angle/Centered combinations keep unit weight; border from Edge Behavior | 25 of 25 measured (was 17 of 25) |

- **Quality below 8** (Outline and Median Blur): Paint.NET does not search the histogram exactly. It bisects `Quality` times between the window's minimum and maximum, keeping the half whose count holds the rank, and outputs the rounded middle. The model reproduces this; the remaining misses are single pixels where the bisection lands on the other side of a level (Median means up to 1.97, Outline up to 0.41). Quality 8 and 9 are exact within 1 level.
- **Outline's Thickness** stops growing at 50: on a 256 × 256 input, Thickness 70 gives Paint.NET's Thickness 50 to within 1 level. On a 1024 × 1024 input at Thickness 50, the interior matches (mean 0.03), but a band along the document border differs by up to 229, unexplained.
- **Motion Blur's Centered** is checked by default. The fourth collection's default cases had been labeled unchecked; the fifth showed the box checked and the pixels agree, so tests 416–430 are relabeled and `dialogs.csv` corrected.

  *Cause, December 24, 2026.* Paint.NET 5.2 samples the 1D Gaussian every `1/8` pixel along `(cos θ, −sin θ)` in `f64` and splats each tap bilinearly onto a 2D integer kernel before dividing RGB by the unclamped accumulated alpha and clamping output alpha to `[0, 1]`. At the evidenced exact settings, a negative sample coordinate `v` slightly below zero has `f = v − floor(v) = 1 − 2⁻⁵³` (`0x3fefffffffffffff`); the model drops the `floor(v)` tap and gives `floor(v) + 1` weight `2.0`, without renormalizing. This is enabled only at exact ±180° when Centered and ±90° when not, and only for `v < 0`. The same fractional part can occur on positive coordinates and at other angles, including 30°, but no reference establishes the artifact there; those cases keep ordinary bilinear weights and unit kernel weight.

  *Evidence.* In IEEE-754 `f64`, `sin(±π) = ±1.2246467991473532e-16` and `cos(±π/2) = +6.123233995736766e-17`. Because `|sin(±π)|` is twice `|cos(±π/2)|`, the rule doubles `t ∈ [0.5, 1.25]` (`i = 4..=10`, excess `+0.1814`) on opposite sides of `−180°` and `+180°` Centered (420, 421) and `t ∈ [1.0, 2.625]` (`i = 8..=21`, excess `+0.3540`) on `±90°` trailing (929, 930, 936). It reproduces 935 and 936 bit-for-bit (`[34, 57, 50, 40, 29, 20, 12, 7, 4, 2, 0]` and `[34, 89, 98, 51, 29, 20, 12, 7, 4, 2, 0]`) and all 1,536 RGB bytes on row `y = 255` (`alpha = 0`) of 420 and 421 from `i = 11..=40`. Unit tests also cover 30°, −30°, 60°, −60°, 120°, −120°, 150°, and −150° with Centered both on and off, plus the non-matching cardinal combinations.

  *Results.* Before the fix, 17 of 25 references met the target and the largest mean was 8.4 (8.35 on 929): exact ±180° when Centered (420, 421) and ±90° when not (929, 930, 936) left excess alpha on transparent edges (up to 39, 39, 67, 66, and 49 levels), and 45°, 135°, and 0° trailing (931, 933, 935) differed by up to 8 levels. After the fix, all **25 of 25** references measure within the target (`max ≤ 1` per channel across all 25; largest measured mean **0.011** on 424 and 425): `max = [1, 1, 1, 1]` / `mean = [0.000, 0.000, 0.001, 0.004]` on 420, `[1, 1, 1, 1]` / `[0.000, 0.001, 0.000, 0.004]` on 421, `[1, 1, 1, 0]` / `[0.001, 0.001, 0.001, 0.000]` on 929, `[1, 1, 1, 0]` / `[0.001, 0.001, 0.000, 0.000]` on 930, and `[0, 0, 0, 0]` / `[0.000, 0.000, 0.000, 0.000]` on 936. In `effect_motion_blur.rs`, `TOLERANCES` is narrowed only for 420, 421, 929, 930, and 936; the other 20 entries (including 931, 933, and 935, which measure `max ≤ 1` / `mean ≤ 0.002` and bit-exact on 935) remain unchanged.
- **Recollection.** The second to fourth collections clicked OK without waiting for the preview to finish. Twenty-seven suspect references (Motion Blur, Outline's cap, the open Gaussian Blur and Straighten cases) were collected again, waiting for it: all are byte-identical to the committed ones, so the differences above are the models'. Only a 1024 × 1024 Outline of a separate collection was a partial render.
- **Determinism:** eleven new cases, 43 in all; identical bytes on Linux, Windows, and macOS.
- **Morphology's Linked** box is checked by default, as the fifth collection showed; `dialogs.csv` is corrected. Its pixels confirm it: see the distortions below.

*Distortions, December 11, 2026 (in progress).* Bulge, Twist, Polar Inversion, Spherize, Tile Reflection, and Waves are packages that read their source through declared regions (E1), fitted to tests 644–763 of the fourth collection. They share one pipeline, kept as an identical `warp.rs` in each package (a test checks the copies): each output pixel averages `Quality²` bilinear samples, in premultiplied linear light, with the fractional weights rounded to 1/256 as a GPU sampler does. The samples sit on a `Quality × Quality` grid rotated by `atan(1 / Quality)` and stretched by `√(Quality² + 1) / Quality`. That pattern was found by fitting sample positions to Quality 3 and 8 references; it makes those cases exact to 1 level. Edge Behavior folds texel coordinates (Reflect repeats the edge pixel), and a sample at a position that is not a number reads transparency.

| Effect | Package | Map fitted to the references | Cases within the target |
| --- | --- | --- | --- |
| Bulge | `bulge` | Paint.NET 3.36's: radius scaled by `1 − Bulge · t²`, `t = 1 − r / R`, `R` half the shorter side | 14 of 15 |
| Twist | `twist` | Angle turned by `−Amount · \|Amount\| / 100 · t³` radians within Size times `R`; the exact center reads transparency | 9 of 15 |
| Polar Inversion | `polar-inversion` | Paint.NET 3.36's: `(u, v) · (1 + (R² / r² − 1) · Scale)` | 14 of 15 |
| Spherize | `spherize` | Relative radius `r + (g(r) − r) · \|Amount\| / 100`, with `g = 2 asin(r) / π` for a positive Amount and `sin(π r / 2)` for a negative one, within Radius percent of `R` | 14 of 17 |
| Tile Reflection | `tile-reflection` | Paint.NET 3.36's, in single precision: rotated coordinates `s + k · tan(π s / Tile size)`, `k = Curvature · \|Curvature\| / 10`, angle negated | 7 of 21 |
| Waves | `waves` | Amplitude and Wavelength in percent of the shorter side; each pattern's coordinate `t` and direction (Linear, Linear squeeze, Crossed, Radial, Tangential, Square rings `max(\|a\|, \|b\|)`, Diamond rings `(\|a\| + \|b\|) / √2`, Spiral `r + Lobes · φ / 2π · λ` damped by `(1 − Damping / 100)^(r / λ)`), angle negated; seven waveforms, Harmonics being `(sin 2πp + sin 4πp / 2 + sin 8πp / 4) / 3` | 34 of 37 |

Every mean of Bulge, Twist, Polar Inversion, and Spherize meets the target. Their misses are a few dark pixels of `cube.png` (up to 14 levels) and the tightest turns of Twist (up to 6). Tile Reflection misses wherever a tile is curved enough to reach a pole of the tangent: a sample's position grows without bound there, and the last bits of Paint.NET's single-precision tangent decide which texel it reads, so single pixels differ by up to 255 levels; its means stay below 0.1 except at Curvature ±200 (701, 702: up to 0.71). Bulge's center uses the `center_offset` control; Twist's, Spherize's, and Waves' centers and Polar Inversion's offset run from −2 to 2, past that control's limits, so they are two number controls each. A 3000 × 2400 image renders in 2.4 s at Quality 1; at Quality 8, a 1024 × 1024 image takes 3 to 12 s on the CPU. Waves misses on single pixels by 3 or 4 levels at Amplitude 50 and on two Spirals. The sixth collection (tests 1001–1040 and onward, see below) settled the rest. Angular moves each point along the radius by `Amplitude · f(Lobes · φ / 2π)`, exactly (1001, 1002); Paint.NET disables Angle, Wavelength, and Damping for it, so test 1003 (Angle 60) could not be made. From Edges is approximate: the distance to the nearest edge, moved toward the center, is within means of 5 to 7 levels on `source.png` (1004, 1006) and 18 on `object.png` (1005). On the 200 × 160 `object.png`, every other distortion and pattern matches exactly (1002, 1007–1014, 1016), which confirms the shorter side for the percentages and radii; Vignette, however, scales its radius by the longer side (1015), so its package now uses the longer side, a change that leaves every square reference as it was. Morphology's six cases (1035–1040) match within 1 level. Dents and Frosted Glass remain: their dialogs pick a new random seed on every opening and do not show it (1017 and 1018, and 1027 and 1028, differ), so no reference can be matched pixel by pixel.

**Morphology** (`morphology`), in the Distort menu though the plan lists it with wave 5, is bit-exact on 12 of its 13 references (491–503) and within 1 level on the last. Each premultiplied channel, alpha included, becomes its maximum (Dilate) or minimum (Erode) over a Width × Height rectangle from `−⌊n / 2⌋` to `n − 1 − ⌊n / 2⌋`; outside the image is transparent, so Erode eats in from the edges. Linked, checked by default, makes the rectangle square: the references that change Width or Height alone (495–500) show squares, so tests 491–494 are relabeled Linked=checked. Paint.NET's dialog makes either value follow the other; the declarative interface cannot link two controls, so with Linked checked this package reads Width for both.

*Blurs, December 11, 2026 (in progress).* **Fragment Blur** (`fragment-blur`) meets its measured target on all 11 references (431–441): Fragment Count copies sit at the whole-pixel offsets `(round(Distance · cos θᵢ), −round(Distance · sin θᵢ))`, `θᵢ` = Rotation + `360° · i / count`, counter-clockwise from the +x axis, and are averaged in premultiplied linear light over a transparent border. A copy whose offset leaves the document is dropped rather than clamped: the accumulated alpha is the mean of the copies that stayed inside, and the color is the alpha-weighted mean of their linear-light channels divided by that alpha. Five references are bit-exact (432, 433, 438, 439, 440) and 9 of the 11 meet the target of section 5; the two largest Fragment Count values (436 at 200 and 437 at 69) differ by up to 7 levels, means at most 0.19. The direction of Rotation is unconfirmed: the references use 0° and 180° only.

The rest of the batch was written first and measured once at the end, as the owner asked on December 11, 2026; each package is a first model, to be refined in smaller batches. Measured means, worst channel:

| Effect | Package | First model | Means |
| --- | --- | --- | --- |
| Surface Blur | `surface-blur` | Each of the four channels averaged on its own over the disk `4 · (kx² + ky²) ≤ (2 · Radius + 1)²`, the exact square of Paint.NET's `hypot ≤ Radius + 0.5`, weighted by `max(0, 1 − \|v − c\| / (2.5 · Threshold))` on that channel in both sums; pixels outside the document take part in neither | ≤ 0.78 on all 10 |
| Glow | `glow` | Gaussian with `σ = Radius / 2` in premultiplied sRGB, then Brightness / Contrast, then screened over the image (Paint.NET 3.36's recipe) | ≤ 0.77 on 11 of 13; 1.14 at Radius 20 and 1.82 at 528 |
| Radial Blur | `radial-blur` | Bilinear samples rotated about the center over `±Angle / 2`, premultiplied linear light, texels outside the image left out | ≤ 0.08 on 9 of 12; 0.73 (623), 0.80 (620), and 1.7 at 360° |
| Zoom Blur | `zoom-blur` | Samples scaled by `Distance^(−t)`, `t` from 0 to 1, weighted by `exp(−(k t)² / 2)` with `k = 1.07 (Focus + 1) Distance^(−1/3)`, same sampler with the edge texels repeated | ≤ 1.2 on 13 of 15; 1.9 on `cube.png` (632) and 2.9 at Distance 0.25 (refined) |
| Bokeh Blur | `bokeh-blur` | Complex Gaussian disk (Garcia's separable components: 1, 3 or 5 by Quality), linear colors raised to `1 + Gamma Boost` before alpha, mirrored border | ≤ 0.19 on all 13 (refined) |
| Oil Painting | `oil-painting` | Rec. 601 intensity in linear light split into 3 to 255 levels by Granularity; mean linear color of the fullest level | ≤ 1.6 on all 11 (refined) |

Radial Blur and Zoom Blur share `sweep.rs`, identical copies that a test compares; both declare the 32-pixel cells that their paths cross instead of a halo, so a 12-megapixel image stays within the host's limit. A path takes at most 256 samples per pixel: 1024 exceeded the host's time limit for one call. Outside the image, Zoom Blur repeats the edge texels while Radial Blur leaves them out; repeating them made Radial Blur worse (622 rose from 1.7 to 4.4).

*Refinement, December 11, 2026.* The sixth collection (tests 1001–1130, on synthetic inputs such as a single white pixel, a step, a gray ramp, and seeded noise) fixed three models (their 22 new cases are in the fixtures too):

- **Bokeh Blur.** The single pixel shows a flat disk with a soft edge and faint rings outside it, the signature of a sum of complex Gaussians. Kleber Garcia's published tables for 1 to 5 components fit with the taps spanning `±⌊Radius⌋` at `x = 1.2 d / Radius`: Quality 3 uses three components, Quality 5 and 10 five, and Quality 1 one, with `x = 1.385 d / Radius`. Quality 2 and 4 are not measured. Gamma Boost raises the straight linear color, not the premultiplied one, and the border is mirrored, which brought Radius 300 (483) from a mean of 50 to 0.01.
- **Zoom Blur.** Outside the image the edge texels repeat, which fixed the single pixel at Distance 0.25 exactly. The weight's width falls with Distance, fitted as `Distance^(−1/3)`; the shape is still approximate at Distance 0.25 (633, mean 2.9).
- **Oil Painting.** The gray ramp shows the level boundaries evenly spaced in linear light, not in sRGB; the noise input shows Rec. 601 weights. The level count is 3, 11, 50, and 255 at Granularity 0.01, 0.05, 0.2, and 1, with no simple formula found, so the package interpolates between them.

The same collection also gives models for work not yet written, recorded here until it is:

- **Curves** (a native adjustment, not a plugin). The points pass through a natural cubic spline. In RGB mode each checked channel maps through the spline's table, exactly (1071–1073). In Luminosity mode the spline maps the luma `0.299 R + 0.587 G + 0.114 B` of straight sRGB values, evaluated without rounding; the difference is added to the three channels, and a color pushed out of range is pulled back toward its luma as the W3C blend modes' `SetLum` and `ClipColor` do. Alpha is untouched. This matches within 1 level on `cube.png` and `alpha.png` (1067–1070, 1074).
- **Highlights / Shadows.** Its controls and the Radius default of 1.25 are Direct2D's Highlights and Shadows effect's. On the gray ramp at Radius 0 (1041–1053), Shadows lifts the dark half by an amount close to linear in the setting, Highlights bends the bright half strongly in both directions, and Clarity does nothing without a radius; no formula fits yet.

*First models, December 11, 2026.* More effects are written as first models, fitted on the same collection and measured against every reference they have (tolerances in each package's host test):

- **Halftone** (`sdk/effects/halftone/`). A CMYK screen anchored to the document: its origin is the document's center, cells are `Cell size` wide, and each plate's axes are the Angle setting plus the base angle of that plate (Cyan 15°, Magenta 75°, Yellow 0°, Black 45°), so every tile screens the same document region and no tile boundary shows. Each pixel is composited over white paper in linear light and split into plates, with Black generation taking `(1 − max(R, G, B)) · Black generation` into K and the three inks divided by `1 − K`; Monochrome screens one black plate carrying `1 −` Rec. 709 luma instead. The six patterns are Dots, Diamond, Ellipse, Square, Crosshatch, and Lines; every one takes its threshold from an inverse cell-area function, so a dot's area equals its coverage, and `Quality²` supersamples on a rotated N-rooks pattern give each pixel's coverage. Softness blurs the plates with a Gaussian of `σ = (Softness / 100)^0.84 · Cell size / 8 · 0.98`, and the plates recombine under each pixel's own alpha. All 29 references (334–359, 1122–1124) keep the alpha bit-for-bit and seven are bit-exact (335, 336, 346, 353, 1122–1124); 7 of the 29 meet the target of section 5. The largest mean is 1.86 (338, Diamond) and 1.71 at Angle −180 (348), both from single pixels where a dot's edge flips.
- **Mosaic** is held back, by the owner's decision of December 16, 2026, on the branch `feat/effect-mosaic`. It offers 7 of Paint.NET's 21 tile shapes, and only its square tiles without jitter are close (means of at most 0.93). The goal is all 21 shapes, compared pixel by pixel without jitter and by statistics where Paint.NET draws at random. It waits for a seventh collection (tests 1131–1181). Its references 360–390 stay in the fixtures, without a package that uses them yet.
- **Soften Portrait** (`sdk/effects/soften-portrait/`). In sRGB values, a copy blurred with `σ = 1.4 · Softness` (premultiplied), its red raised and blue lowered by `Warmth`%, and `Lighting · 0.0045` added, is laid over the Rec. 601 luma of the original with the Overlay blend, composited as a layer, so the alpha grows where the blur spreads it. Warmth 0 matches within 0.4 (548), the ramps within 0.05 (1110, 1112); Warmth on saturated colors is approximate (means up to 10).
- **Quantize / Dither** (`sdk/effects/quantize-dither/`). A reduction counts the colors at or above the transparency threshold, and the palette comes from the fully opaque ones (or from all kept pixels when none is opaque; 766 and 773 are exact); its palette entries are means in linear light, and pixels take the nearest entry in sRGB (the ramp's boundaries fall at 68, 130, and 194; 1128 is exact). Octree merges, at the deepest level, the nodes with the fewest pixels first (771, mean 6.5); Median Cut keeps a three-color image exactly (1130). Error diffusion runs in ordered strips with Floyd–Steinberg at `level / 8`, diffusing the error from the clamped value; it is a first choice not fitted yet (dithered means 12–23). To stay within the host's and the plugin's memory limits, an image with very many distinct colors (more than about a million) merges similar ones to their weighted mean before the palette is built.
- **Julia Fractal** and **Mandelbrot Fractal** (`sdk/effects/julia-fractal/`, `sdk/effects/mandelbrot-fractal/`). Paint.NET 3.36's recipes, with pixel-center supersampling (Quality² samples) and a floored mean. Mandelbrot zooms by `1 + 20 · Zoom` around (−0.7, −0.29); its smooth count `m` gives `c = 64 + Factor · m`, and the bands `c − 768`, `c − 512`, `c − 256` and the alpha `c`. Julia maps the pixel to `(u′ − v′·aspect, v′ + u′·aspect) / Zoom` with the constant 0.3125 + 0.03125i and `m = n + 1 − ln|z|² / ln 10⁴`; its smooth background matches exactly (references 571–592, 1118–1121). Pixels on either set's chaotic boundary cannot match one by one (Mandelbrot: 50–72% exact; color means up to 27 where it sits). Julia at Zoom 17.33 and 50 (579, 580) shows a smooth area where the model's dust lies, not explained yet. Both offer Paint.NET's 46 blend modes, composited in linear light: Multiply, Screen, Overlay, Difference, Additive, and Xor (Composite) match references 587–592 and 611–616; the others follow the W3C and Direct2D definitions, unverified. The blend code is the same file in both packages.
- **Ink Sketch** (`sdk/effects/ink-sketch/`). Paint.NET 3.36's recipe: Glow (Radius 6, brightness and contrast `(50 − Coloring) · 2`) under an ink layer. The ink is a 5 × 5 kernel (30 at the center, −5 two rows below, −1 elsewhere) over the color, where fully transparent pixels count as black, clamped, and turned to Rec. 601 gray; it is white above `Ink Outline · 255 / 100` and black otherwise, carries the source's alpha, and is composited with Darken and Paint.NET's straight-alpha blend. Every reference's mean is under 0.5 (561–570).
- **Pencil Sketch** (`sdk/effects/pencil-sketch/`). The Rec. 601 gray, blurred by a Gaussian with `σ = Pencil tip size / 2` (premultiplied), takes Paint.NET's brightness and contrast with brightness `Range` and contrast `−Range` (skipped, unrounded, at Range 0), is lifted by 0.0089 toward white (fitted on the ramp, 555), inverted, and composited over the gray with Color Dodge and Paint.NET's straight-alpha blend, so semi-transparent pixels gain alpha `1 − (1 − a)²`. Means are 0–0.3 levels on references 551–560, except Range 20 (559) at 1.2.
- **Frosted Glass** (`sdk/effects/frosted-glass/`). Each pixel averages `Smoothness` samples at a random angle and a radius of `lo + (hi − lo) · u^(1 / Diffusion)`, rounded to the nearest pixel, weighted by alpha in linear light, the scatter derived from the document coordinates so a tile matches a whole-image render. Paint.NET draws a new seed every time the dialog opens, so the package is compared by statistics over visible pixels on references 1027–1034 (the mean and standard deviation of the change to the input, and the mean alpha change), within 25%.
- **Dents** (`sdk/effects/dents/`). Two seeded Perlin fractal fields displace the image, with an amplitude of `0.012 · Refraction · Scale · min(W, H) / 256` pixels, sampled bilinearly in premultiplied RGBA over `Quality²` supersamples. Paint.NET draws a new seed every time the dialog opens, so the package is compared by the same statistics averaged over eight seeds on references 1017–1026, within 30%.

*Determinism, December 16 and December 24, 2026.* `determinism-cases.txt` lists 82 cases (81 verified on December 16, 2026, with identical bytes on Linux `x86_64`, Windows `x86_64` cross-compiled build, and macOS 26.7.3 `x86_64` native build; plus one new `motion-blur` case at `90°` trailing on `source.png` added on December 24, 2026). After the December 24, 2026 `motion-blur` update, the four `motion-blur` cases (including the new 82nd case) were each run twice on Linux `x86_64`, with identical bytes between the two runs; they were not run on Windows or macOS, so cross-OS byte-for-byte comparison there is **pending**.

Not written yet, because no quick model came close: Sketch Blur (directional strokes; means 7–19), Reduce Noise (it changes the default reference by a mean of only 2.75, and both classic models erred more). Dents and Frosted Glass draw a new seed each time the dialog opens (1017/1018 and 1027/1028 differ), so their references can only be matched in their statistics.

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

## 7. Accepted differences

The project owner accepted these differences from Paint.NET 5.2 on December 19, 2026, when the roadmap's fidelity item was narrowed to the six effects whose difference is visible. They are the tolerance tables of `crates/openpaintr-plugins/tests/effects/effect_*.rs` on December 16, 2026, against the target of [section 5](#5-acceptance-criteria-of-each-effect). The tests keep these tolerances, which are not loosened.

*Small differences.* Some means above 0.5, none above 4:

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

*Isolated pixels.* Every mean is within the target, but some pixels differ by more than 2 levels: Ink Sketch (1 of 10 cases within the target), Straighten (5 of 11), Twist (10 of 16), Outline (16 of 25), Bokeh Blur (14 of 21), Fragment Blur (9 of 11), Spherize (15 of 18), Edge Detect (23 of 26), Polar Inversion (15 of 16), and Bulge (16 of 17).

The direction of Fragment Blur's Rotation is not verified against a reference. The speed of Zoom Blur and Radial Blur stays in the roadmap.
