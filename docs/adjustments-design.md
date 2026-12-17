# Adjustments and the operation registry

Status: **Operation registry signed off on November 30, 2026; 5A — Adjustments in progress.** The project owner approved starting phase 5 on November 29, 2026, alongside the open phase 4 items, with missing information resolved together as work proceeds. This note covers the roadmap's [Operation registry](roadmap.md#phase-5--plugin-engine-adjustments-effects-catalog-and-extensibility) and **5A — Adjustments** items. The registry's contract is in the [plugin architecture](plugin-architecture.md#7-operation-registry).

## Paint.NET 5.2 inventory

Taken by the project owner from Paint.NET 5.2 on November 29, 2026. An entry without a dialog applies at once, as the missing ellipsis in its menu label shows.

| Order | Adjustment | Default shortcut | Dialog | Controls and defaults |
| --- | --- | --- | --- | --- |
| 1 | Auto-Level | Ctrl+Shift+L | None | — |
| 2 | Black and White | Ctrl+Shift+G | None | — |
| 3 | Brightness / Contrast | Ctrl+Shift+T | Schema | Brightness 0 (−100..100), Contrast 0 (−100..100) |
| 4 | Curves | Ctrl+Shift+M | Native | Transfer Map (Luminosity, RGB); control points on a grid; right-click removes a point; Reset |
| 5 | Exposure | — | Schema | One unlabeled slider, 0 (−200..200) |
| 6 | Highlights / Shadows | — | Schema | Highlights 0, Shadows 0, Clarity 0 (each −100..100); Radius 0.00..10.00, two decimals (default 1.25 in the first screenshot, 12 in the second trial: to confirm) |
| 7 | Hue / Saturation | Ctrl+Shift+U | Schema | Hue 0 (−180..180), Saturation 100 (0..200), Lightness 0 (−100..100) |
| 8 | Invert Alpha | Ctrl+Alt+I | None | — |
| 9 | Invert Colors | Ctrl+Shift+I | None | — |
| 10 | Levels | Ctrl+L | Native | Input 0–255 and output 0–255 with gamma 1.00; input and output histograms; R, G, B checkboxes; Auto; Reset |
| 11 | Posterize | Ctrl+Shift+P | Schema | Red, Green, Blue, Alpha 16 each (2..64), each with a checkbox; Linked on |
| 12 | Sepia | Ctrl+Shift+E | Schema | Intensity 50 (0..100) |
| 13 | Temperature / Tint | — | Schema | Temperature 0 (−100..100), Tint 0 (−100..100) |

Ranges come from the extremes the project owner set in each dialog; a range whose other end was not shown is taken as symmetric about a default that sits mid-slider. Every number field is an integer except Radius. Every schema control has a reset button beside its number field. Hue, Saturation, Lightness, Temperature, and Tint draw their slider tracks as gradients.

**Repeat** applies to adjustments as well as effects (confirmed by the project owner).

**Still to collect**, before the adjustment that needs it: Curves in RGB mode and its maximum number of points; the default of Radius; reference images for groups B and C.

### Adobe profile

Photoshop equivalents: Levels Ctrl+L, Curves Ctrl+M, Hue/Saturation Ctrl+U, Invert Ctrl+I, Black & White Ctrl+Alt+Shift+B, and Auto Tone Ctrl+Shift+L for Auto-Level. Invert Alpha has no Photoshop equivalent and no binding there, since Ctrl+Alt+I is Image Size.

## Decisions

- Adjustments work on the stored 8-bit values of the active layer, whatever its color profile, as in Paint.NET. They do not depend on step 3 of [Color and metadata](color-metadata-design.md).
- A result reaches the layer through the selection's coverage. Where coverage is full, or without a selection, the adjusted pixel is written exactly, so that the color under a transparent pixel survives (Invert Alpha twice restores the layer). Where it is partial, each pixel moves from its original toward its adjusted value with premultiplied alpha, and the result is **truncated**, as Paint.NET 5.2 does ([comparison](#comparison-on-a-photograph)). Painting tools keep rounding. Changed on November 30, 2026, at the project owner's request; the first version rounded.
- The descriptor says whether an entry applies at once, opens the schema dialog, or opens a native dialog.

## Delivery

| Step | Content | State |
| --- | --- | --- |
| 1 | Registry, host, and the native Invert Colors and Invert Alpha in `openpaintr-engine` | Signed off on November 30, 2026 |
| 2 | Invert Colors through the Wasm path, outside the workspace (`prototypes/operation-registry`), with its [findings](plugin-architecture.md#75-invert-colors-prototype) in the plugin architecture | Signed off on November 30, 2026 |
| 3 | Interface: menus, shortcuts, Repeat, the schema dialog, and previews as a session ([details](#interface)) | Signed off on November 30, 2026 |
| 4 | Command line: `operations` lists the entries and their parameters, and `apply` runs one on every layer or on one, through `operations::apply_to_document` | Signed off on November 30, 2026 |
| 5A-A | Pixel mappings: Black and White, Sepia, Posterize, Brightness / Contrast, Exposure, Hue / Saturation ([algorithms](#algorithms-of-group-a)); Temperature / Tint | Signed off on November 30, 2026: the seven, with the refined Brightness / Contrast and the truncated blend at selection edges |
| 5A-B | Reductions and neighborhoods: [Auto-Level](#auto-level), Highlights / Shadows (its Radius needs a halo) | Auto-Level signed off on December 1, 2026; Highlights / Shadows pending |
| 5A-C | Native dialogs: [Levels](#levels), Curves | Levels signed off (gamma applied as typed; Auto-Level in single precision); Curves: the pixel algorithm is in `operations/curves.rs`, matched within 1 level against eight Paint.NET 5.2 files (`tests/fixtures/adjustments/curves-*`); its parameters, registry entry, and dialog are pending |
| 5A-D | Comparison on a real photograph with Paint.NET 5.2, for every implemented adjustment | Pending; requested by the project owner |

## Algorithms of group A

Derived on November 30, 2026 from 27 files at first that Paint.NET 5.2 (5.200.9810.35277) wrote from one source image. A second batch of 18 and a third of 15 followed. The 60 behind the seven adjustments below are in `tests/fixtures/adjustments` (the `-pdn52` files, beside `source.png`), and the tests compare every pixel with them. *L* is Rec. 601 luma, 0.299 R + 0.587 G + 0.114 B, unrounded. Results round ties to even, as Paint.NET does, except the Brightness / Contrast shift, whose ties round down. Paint.NET computes in floating point on its graphics pipeline, so some pixels land one level apart; the tests allow that difference on the share of pixels measured. Hue / Saturation with one setting alone is the exception: see its row.

| Adjustment | Algorithm | Difference from Paint.NET 5.2 |
| --- | --- | --- |
| Black and White | gray *L*, alpha and the color of transparent pixels kept | ≤ 1 level on 0.2% of pixels |
| Sepia | G = *L*; R = 255 (*L*/255)^(1 − 0.4 t), B = 255 (*L*/255)^(1 + 0.4 t), *t* = intensity / 100; intensity 0 is Black and White, 50 the classic sepia | ≤ 1 level on 0.2–0.8% |
| Posterize | per channel, *k* = max(0, ⌊(x n − 1) / 255⌋) and output ⌊255 k / (n − 1)⌋, so a value on the edge between two steps stays in the lower one; an unchecked channel is kept; Linked only moves the dialog's controls together, so `--param linked` changes nothing on the command line | exact at 2, 3, 4, 5, 7, 8, 16, 32, and 64 levels |
| Brightness / Contrast | one shift for the three channels: the luma *L* is stretched about 127.5, by *k* = 100 / (100 − c) after adding the brightness for a positive contrast, by *k* = (c + 100) / 100 before adding it for a negative one; the shift is the stretched luma minus *L*, ties rounded down; contrast 100 is black or white at round(*L*) + b < 128 | brightness and contrast 100 exact; otherwise ≤ 1 level on 0.1–0.52%, measured with brightness and contrast together as well |
| Exposure | each channel times 2^(value / 100) in linear sRGB; a fully transparent pixel becomes transparent black | exact at +200; ≤ 1 level on up to 1.2% |
| Hue / Saturation | in floating point and in this order: the hue turns in HSL; the color blends toward white (lightness > 0) or black by lightness / 100; each channel's distance from the HSL lightness (max + min) / 2 is scaled by s / 100 up to 100 and by 1 + 3 (s − 100) / 100 above; a fully transparent pixel becomes transparent black | exact at hue −180 and with all three together (hue 30, saturation 150, lightness 20); ≤ 1 level with one setting alone, on 4.7–43% of pixels: that difference is systematic, not rounding noise, so this model is not exactly what Paint.NET does for one setting; the comparison on a real photograph (5A-D) looks at it again |
| Temperature / Tint | red and blue times gains on the encoded values, green and the other channels kept; the natural logarithm of each gain is a polynomial in *t* = temperature / 100 and *n* = tint / 100 (terms *t*, *t*², *t*³, *n*, *n*², *n*³, *tn*, *t*²*n*, *tn*², *t*²*n*²), one for *t* < 0 and one for *t* ≥ 0, fitted to the 30 settings Paint.NET rendered: every 25 of temperature and tint alone, and the grid −100, −50, 50, 100 of both; a fully transparent pixel becomes transparent black | ≤ 1 level on 0–16% of pixels at the 30 settings; between them the polynomial interpolates, and settings are held to −100..100 |

Temperature and tint do not combine as separate gains: they probably move a white point, whose formula was not found, so the gains are fitted to a grid of settings, as the project owner chose.

### Brightness / Contrast refined

The formula signed off with the first five adjustments rounded the luma and centered the stretch on 128 for a positive contrast; with brightness and contrast together it differed from Paint.NET on 12% and 22% of pixels. The refined formula above replaced it on November 30, 2026. On the source image, brightness alone and contrast 100 are unchanged; contrast 50 changes 64 pixels and contrast −50 changes 15, each by one level. Against Paint.NET:

| Reference | Signed-off formula | Refined formula |
| --- | --- | --- |
| contrast 50 | 0.22% | 0.12% |
| contrast −50 | 0.37% | 0.35% |
| brightness 30, contrast 40 | 11.96% | 0.15% |
| brightness −30, contrast −40 | 22.14% | 0.52% |

## Comparison on a photograph

A first run of the roadmap's real-photograph comparison, made on November 30, 2026 with the seven adjustments of group A and Invert Colors; it is repeated when 5A is complete. Input: `kodim23.png` of the Kodak Lossless True Color suite (768 × 512, opaque, SHA-256 `e3111a2f…5baf`), processed by Paint.NET 5.2 and by OpenPaintR (`openpaintr apply`; the engine for the selection).

**Without a selection** (17 settings), no pixel differs by more than one level.

| Settings | Pixels that differ | Allowed by the synthetic references |
| --- | --- | --- |
| Invert Colors; Posterize 16 and mixed | 0% | exact |
| Black and White; Sepia 50 and 100 | 0.15%; 0.59% and 0.66% | 0.25%; 0.8% and 0.7% |
| Brightness / Contrast (20, 30), (−40, −20), (0, 60) | 0.29%, 0.20%, 0.12% | 0.52% |
| Exposure −80 and 120 | **2.0% and 2.4%** | 1.2% |
| Hue 45; Saturation 160; Lightness −30 | **12.6%**; **8.7%**; 11.0% | 11%; 7.5%; 43% |
| Hue −60, Saturation 70, Lightness 15 | **0.58%** | exact |
| Temperature / Tint (40, −20) and (−70, 60) | **24.8% and 34.0%** | 16% |

**Under an antialiased ellipse** (Hue / Saturation combined, Posterize mixed, Brightness / Contrast 20 and 30; 80,401 full and 916 partial pixels), pixels outside the selection are identical and pixels inside differ as without a selection (0.64%, 0%, 0.30%). The first run found 55–85% of the edge pixels one level apart, two on 0.2% of them: the host rounded the blend, and Paint.NET truncates it. After the host truncates, the edge is exact for Posterize and for Brightness / Contrast and differs on 0.4% of its pixels, by one level, for Hue / Saturation, as inside. A 160 × 120 crop of the photograph, its mask, and Paint.NET's posterized result are a test (`selection-*` in `tests/fixtures/adjustments`; Kodak released the suite for unrestricted use). These references have opaque pixels only, so the blend of translucent pixels is not confirmed.

### Posterize corrected

The formula signed off with the first adjustments, *k* = ⌊x n / 256⌋, matched the references it was derived from (2, 4, 8, 16, 32, and 64 levels) but not 7 levels: on an image of all combinations of 64 levels per channel (`cube.png`), it differed from Paint.NET 5.2 on 13% of the pixels, by up to 123. The formula above, signed off by the project owner on December 1, 2026, matches every Posterize reference exactly. The 7-level reference has a 3 × 3 mark that the trial painted by mistake, which its test skips.

## Auto-Level

Derived on December 1, 2026 from the fourth batch. Per channel: *low* and *high* are the first values that more than 0.5% and 99.5% of the pixels reach; *mean* is their unrounded mean; gamma = ln 0.5 / ln((mean − low) / (high − low)), held to 0.1..10, or 1 when the mean is not between the limits; values below *low* become 0, from *high* up 255, and between them 255 ((x − low) / (high − low))^gamma, ties to even. Alpha is kept. The histogram is the host's reduction, over every pixel the selection covers at all.

Against Paint.NET 5.2 it is exact on the images of all colors and of translucent pixels, and one level apart on about 0.2% of the photograph, with and without the elliptical selection. The test keeps the photograph's histograms and the values Paint.NET gave them (`auto-level-pdn52.txt`) instead of the picture. Not confirmed: whether translucent pixels weigh less in the histogram (the translucent reference cannot tell), and a channel with a single value between its limits, which is left as it is.

The reduction now receives the selection's coverage of each tile, a change to the signed-off draft contract that the project owner approved with Auto-Level on December 1, 2026: `reduce-tile` takes `coverage: option<list<u8>>`.

## Levels

Derived on December 1, 2026 from the fourth batch. Each channel has an input range (low 0–254, high 1–255, at least one level apart), a gamma (0.1–10), and an output range (low not above high). In single precision: *t* = (x − input low) × (1 / (input high − input low)), held to 0..1; output = 255 (*low* + (*high* − *low*) *t*^gamma), with *low* and *high* the output limits divided by 255, ties to even. Alpha is kept. A gamma below 1 brightens, as in Paint.NET.

The six references on all colors are matched exactly, at the gamma Paint.NET's dialog holds. That dialog keeps the middle handle of the output range on a whole level *m* = ⌊*range* × 0.5^typed⌋ and applies ln(*m* / *range*) / ln 0.5: typing 0.50 applies 0.5025 on a range of 0–255, and it showed 2.00 back as 2.02. OpenPaintR applies the gamma as typed, so after typing 0.50 about 65% of those pixels differ by one level, and after 1.40, 18%. Not confirmed: references with channels set apart.

Auto sets each channel's input limits and gamma as [Auto-Level](#auto-level) finds them, and the output range to 0–255. The two now share this arithmetic, as Paint.NET's identical files show they do. This changes the signed-off Auto-Level from double to single precision: its references give the same results as before, but some other values may land one level apart (for example 70 between limits 60 and 120 now becomes 43 instead of 42).

The dialog shows the histograms of the selected pixels before and after, in the checked channels. A control shows the first checked channel and writes what changes to every checked one; limits push each other rather than cross. The command line sets each channel with `red_input_low`, `red_input_high`, `red_gamma`, `red_output_low`, `red_output_high`, and the same for `green` and `blue`.

## Fourth batch of references

110 settings collected from Paint.NET 5.2 (5.200.9810.35277) on November 30 and December 1, 2026, on three inputs: all combinations of 64 levels per channel (`cube.png`), translucent pixels at every alpha (`alpha.png`), and the Kodak photograph. 105 were saved: Gamma 2.00 was corrected by the dialog to 2.02, and the four Curves settings could not be entered exactly. The files are kept outside the repository, in the project owner's exchange folder (`lote4`). The trial painted a 3 × 3 mark at (386–388, 264–266) into 43 of the `cube.png` results; every difference beyond one level in those files lies in it.

The 84 settings of the finished adjustments, compared with OpenPaintR (with the corrected Posterize), leaving the mark aside:

| Input | Adjustment | Pixels that differ, all by one level |
| --- | --- | --- |
| cube | Invert Colors; Posterize | 0% |
| cube | Black and White; Sepia (3) | 0.34%; 0.91–0.96% |
| cube | Brightness / Contrast (10) | 0–0.53% |
| cube | Exposure (8) | 0%, and 4.6% at −80 |
| cube | Hue / Saturation (20) | up to 39% |
| cube | Temperature / Tint (14) | 1.6–34% |
| alpha | the nine adjustments | 0%, but Brightness / Contrast 0.8% and Temperature / Tint 20% |
| photo, ellipse | Invert Colors, Invert Alpha, Exposure, Temperature / Tint | 0–5.1% |

**Open: translucent pixels at a soft selection edge.** On `alpha.png` under the ellipse, pixels differ by up to 7 levels (more than one level on 0.18% of the image for Invert Colors, less for the others). They have alpha near 20–24, and Paint.NET's values are those of a blend in 8-bit premultiplied color, divided back by the alpha; no rounding of that blend tried so far reproduces them all. Opaque edges match as described above.

By the project owner's decision of December 1, 2026, the translucent edge and the remaining one-level differences are looked at again in the comparison on a real photograph (5A-D).

The references for Auto-Level, Highlights / Shadows, and Levels are 22 settings, 21 saved; those for Highlights / Shadows await it. Auto-Level and the Levels dialog's Auto button wrote identical files for the photograph.

## Interface

Step 3, in `openpaintr-gui` (`operation_ui.rs`, with the shortcut system in `shortcuts.rs`):

- **Menus.** **Adjustments** and **Effects** follow **Layers**, as in Paint.NET. Each lists the registry's entries of its kind: native entries in registry order, then a separator and the entries of packages, those with a category in its submenu. An entry with a dialog ends in an ellipsis. **Effects** starts with **Repeat**, named after the last entry applied.
- **Shortcuts.** The registry supplies an action for each entry that declares one (`OperationAction`); nothing in the interface lists adjustments or effects. Their bindings live in the same profiles and `shortcuts.json` as the commands, are checked for conflicts with them, appear in **Settings → Keyboard and Mouse Shortcuts**, and take their defaults only where a saved profile has not already used the key. **Repeat** is the command `effects.repeat` (Paint.NET `Ctrl+F`, Adobe `Ctrl+Alt+F`, Photoshop's Last Filter).
- **Repeat** applies the last entry again with its parameters, without a dialog, as one history entry.
- **Dialog.** An entry with parameters opens a dialog drawn from its schema: one control per parameter, each with a button that restores its default, and **Reset**, **OK**, and **Cancel**. [Levels](#levels) draws its own dialog, and Curves will.
- **Preview.** The entry being adjusted is a session (`ActiveSession::Operation`). One render runs at a time on a worker thread: a change of a parameter cancels it, and the latest parameters render once it has stopped. Each render works on the selection's area of a copy of the whole layer; the canvas recomposites only that area. **OK** commits the finished render as one history entry, or renders then if the latest parameters have not finished. **Cancel**, `Esc`, or closing or saving the document leaves the layer and history as they were.
- **Repeat** follows only entries whose descriptor allows it.
- **Shortcuts** of entries do not run while a dialog is open or a transform is in progress, as with commands. While the layers card has the keyboard they run like global commands, unless the card uses the key itself.

Not yet done: rendering visible tiles first, showing a render tile by tile as it progresses, and rendering into the area alone rather than a copy of the layer. They matter for slow effects and large images more than for adjustments, and belong with the plugin engine's previews, with benchmark numbers (rule F2).

**Crates:** `engine` (registry, host, algorithms), `gui` (menus, shortcuts, Repeat, dialogs), `cli` (listing and running), and `core` only for shared pixel helpers. **Rules:** A1–A3, B1, B2, B4, C3–C7, D1, D2, D6, E1, E2, F2, F3.
