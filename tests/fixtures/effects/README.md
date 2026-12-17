# Effect Reference Fixtures

Reference inputs, outputs, and dialog metadata for Paint.NET effects.

## Contents

- `inputs/`: generated 32-bit PNG test images used as effect inputs. They were generated specifically for these tests and carry no third-party rights.
- `pdn52/`: reference 32-bit PNG outputs produced by Paint.NET.
- `references.csv`: index of reference test cases, with columns:
  - `test`: numeric test identifier.
  - `input`: input filename in `inputs/`.
  - `effect`: Paint.NET menu path (`Category > Effect`).
  - `parameters`: effect settings written with the Paint.NET dialog labels as `Label=value` joined with `; `.
  - `output`: output filename in `pdn52/`.
- `dialogs.csv`: control inventory for all 48 Paint.NET effects, with columns:
  - `effect`: effect name.
  - `order`: 1-based control order in the dialog.
  - `label`: control label shown in the Paint.NET dialog.
  - `kind`: control type (`number`, `angle`, `center`, `choice`, `checkbox`, `color`, `seed`).
  - `min`, `max`: numeric range limits when applicable; `?` marks a limit not yet confirmed.
  - `default`: default control value.
  - `decimals`: decimal places shown in the dialog.
  - `options`: `|`-separated choices for `choice` controls.

- `determinism-cases.txt`: one case per line, `<package> <input> <parameter>=<value>...`, where `<package>` names a folder of `sdk/effects/` (operation `org.openpaintr.effects.<package>/<package>`), `<input>` a file of `inputs/`, and each parameter is passed to `openpaintr apply` as `--param`. Each case must give identical bytes on Linux, Windows, and macOS.

## Provenance and Notes

- Collected from Paint.NET 5.2.1 (`5.201.9838.33063`) on Windows on December 9, 2026, saved as 32-bit PNG.
- The `parameters` column uses the labels of the Paint.NET dialog in `Label=value` form, joined with `; `.
- The two `noise-gray-repeat-*` outputs (`118-noise-gray-repeat-a.png` and `119-noise-gray-repeat-b.png`), captured at the same setting, differ pixel-by-pixel because Paint.NET draws a new seed on each run; Add Noise is compared by statistics rather than by pixels.
- A `?` in `dialogs.csv` marks a limit not yet confirmed. Waves' Lobes, Damping, Center X, and Center Y are enabled only with Pattern = Spiral.
- Tests 1–134 come from the first two collections. Tests 201–272, collected the same day, sweep Gaussian Blur: radii from 0.5 to 300 at Quality 3, and Quality 1, 2, and 4 at radii 1 to 100, on `impulse.png` and `edge-alpha.png`, plus two Quality settings on `source.png`. They settle the kernel width, the Quality setting, and the border mode. Tests 301–805 come from the fourth collection, on December 10, 2026: test `n` of that collection is test `300 + n` here. They cover waves 2 to 6 and group B (every effect at its defaults on four inputs, each number at its minimum and maximum, each choice, each check box), and the options of Edge Detect, Pixelate, Drop Shadow, and Straighten that had no reference. Default cases list every default explicitly. Waves cases that set Lobes, Damping, or a center also set Pattern = Spiral. Its test 496 (Drop Shadow with a semi-transparent color) is absent: the Color control has no alpha field. Fifteen of its outputs equal their input, which the plugins must reproduce too. Tests 901–937 come from a fifth collection, the same day, on Quality 1–7 of Median Blur and Outline, and on Motion Blur with Centered unchecked and with each Edge Behavior. It showed that Motion Blur's Centered box is checked by default, so tests 416–430 now label it checked, and that Morphology's Linked box is checked by default too: tests 491–494 now label it checked, and 495–500, which set Width or Height alone, show squares. Tests 1001–1130 come from a sixth collection, on December 11, 2026: Waves' Angular and From Edges patterns, the distortions and Vignette on the non-square `object.png` (200 × 160), Morphology's Linked box, and Bokeh Blur, Oil Painting, and Zoom Blur on synthetic inputs made for the purpose: `point.png` (one white pixel at the center of a black 127 × 127 image), `step.png`, `gray-ramp.png` (256 × 64, each column's value equal to its x), `noise.png` (seed 20261211), and `square.png`. Only the cases with a package are here. The eight Curves files are in `tests/fixtures/adjustments/`, and the rest of that collection (Highlights / Shadows, Mosaic, and the effects not yet written) stays in the exchange folder.
- The second to fourth collections clicked OK without waiting for the preview to finish. Twenty-seven of their references, collected again after waiting, are byte-identical to the committed ones.
