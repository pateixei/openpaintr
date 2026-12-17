mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue};

const PACKAGE: &str = "mandelbrot-fractal";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Factor", "factor", Kind::Float),
    ("Zoom", "zoom", Kind::Float),
    ("Angle", "angle", Kind::Float),
    ("Quality", "quality", Kind::Int),
    ("Invert Colors", "invert_colors", Kind::Checkbox),
    (
        "Blend Mode",
        "blend_mode",
        Kind::Choice(&[
            "Over (Normal)",
            "Under",
            "Overwrite",
            "Multiply",
            "Screen",
            "Darken",
            "Lighten",
            "Dissolve",
            "Color Burn",
            "Linear Burn",
            "Darker Color",
            "Lighter Color",
            "Color Dodge",
            "Linear Dodge",
            "Overlay",
            "Soft Light",
            "Hard Light",
            "Vivid Light",
            "Linear Light",
            "Pin Light",
            "Hard Mix",
            "Difference",
            "Exclusion",
            "Hue",
            "Saturation",
            "Color",
            "Luminosity",
            "Subtract",
            "Division",
            "Additive",
            "Reflect",
            "Glow",
            "Negation",
            "Min",
            "Max",
            "In",
            "Destination In",
            "Out",
            "Destination Out",
            "Atop",
            "Destination Atop",
            "Plus",
            "Mask Invert",
            "Xor (8-bit)",
            "Xor (16-bit)",
            "Xor (Composite)",
        ]),
    ),
];

// Measured on Linux x86_64 on 2026-12-11 against Paint.NET 5.2 references
// 593-616 and 1113-1117 with the first Mandelbrot Fractal model. Max tolerances are the measured
// per-channel maxima; mean tolerances are the measured per-channel means rounded
// up to two decimal places. Pixels off the set's chaotic boundary match exactly; blend modes compose in
// linear light.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 593,
        max: [255, 255, 255, 132],
        mean: [4.28, 7.05, 12.83, 0.66],
    },
    Tolerance {
        test: 594,
        max: [255, 255, 255, 255],
        mean: [4.39, 7.13, 12.92, 0.68],
    },
    Tolerance {
        test: 595,
        max: [255, 255, 255, 120],
        mean: [4.01, 7.28, 13.15, 0.69],
    },
    Tolerance {
        test: 596,
        max: [255, 255, 255, 121],
        mean: [4.12, 7.02, 12.83, 0.68],
    },
    Tolerance {
        test: 597,
        max: [255, 255, 255, 132],
        mean: [4.28, 7.05, 12.83, 0.66],
    },
    Tolerance {
        test: 598,
        max: [255, 110, 36, 0],
        mean: [5.22, 7.25, 0.35, 0.00],
    },
    Tolerance {
        test: 599,
        max: [255, 255, 184, 1],
        mean: [7.92, 7.30, 14.76, 0.02],
    },
    Tolerance {
        test: 600,
        max: [255, 255, 255, 162],
        mean: [0.81, 0.90, 1.13, 1.33],
    },
    Tolerance {
        test: 601,
        max: [255, 255, 228, 11],
        mean: [8.17, 7.67, 5.52, 0.01],
    },
    Tolerance {
        test: 602,
        max: [255, 255, 255, 57],
        mean: [10.43, 15.12, 16.14, 0.12],
    },
    Tolerance {
        test: 603,
        max: [255, 255, 255, 132],
        mean: [4.31, 7.06, 12.81, 0.66],
    },
    Tolerance {
        test: 604,
        max: [255, 255, 255, 132],
        mean: [4.27, 7.03, 12.83, 0.66],
    },
    Tolerance {
        test: 605,
        max: [255, 255, 255, 108],
        mean: [4.14, 7.34, 13.06, 0.67],
    },
    Tolerance {
        test: 606,
        max: [255, 255, 255, 132],
        mean: [4.28, 7.05, 12.83, 0.66],
    },
    Tolerance {
        test: 607,
        max: [123, 131, 124, 27],
        mean: [8.21, 14.60, 26.02, 0.69],
    },
    Tolerance {
        test: 608,
        max: [190, 182, 177, 50],
        mean: [7.66, 13.54, 26.80, 2.87],
    },
    Tolerance {
        test: 609,
        max: [255, 255, 255, 132],
        mean: [4.02, 6.22, 11.48, 0.66],
    },
    Tolerance {
        test: 610,
        max: [255, 255, 255, 120],
        mean: [3.73, 6.26, 11.55, 0.69],
    },
    Tolerance {
        test: 611,
        max: [255, 255, 254, 10],
        mean: [3.16, 4.15, 6.44, 0.01],
    },
    Tolerance {
        test: 612,
        max: [255, 255, 255, 10],
        mean: [2.26, 3.82, 6.80, 0.01],
    },
    Tolerance {
        test: 613,
        max: [254, 253, 224, 10],
        mean: [1.90, 2.95, 4.59, 0.01],
    },
    Tolerance {
        test: 614,
        max: [255, 255, 255, 10],
        mean: [2.49, 4.54, 10.26, 0.01],
    },
    Tolerance {
        test: 615,
        max: [255, 255, 255, 10],
        mean: [2.27, 3.89, 6.98, 0.01],
    },
    Tolerance {
        test: 616,
        max: [255, 255, 255, 132],
        mean: [1.50, 1.40, 1.28, 0.65],
    },
    Tolerance {
        test: 1113,
        max: [255, 255, 255, 255],
        mean: [4.20, 7.42, 12.85, 0.64],
    },
    Tolerance {
        test: 1114,
        max: [255, 255, 255, 123],
        mean: [5.89, 7.48, 10.68, 1.11],
    },
    Tolerance {
        test: 1115,
        max: [255, 255, 255, 255],
        mean: [0.68, 0.86, 1.21, 1.37],
    },
    Tolerance {
        test: 1116,
        max: [255, 255, 255, 255],
        mean: [1.76, 2.11, 3.00, 0.73],
    },
    Tolerance {
        test: 1117,
        max: [255, 255, 255, 255],
        mean: [4.18, 7.38, 12.82, 0.63],
    },
];

fn params(pairs: &[(&str, ParamValue)]) -> ParamBag {
    let mut bag = ParamBag::new();
    for (key, value) in pairs {
        bag.set((*key).to_owned(), *value);
    }
    bag
}

#[test]
fn mandelbrot_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Mandelbrot Fractal", PARAMS, TOLERANCES)
}

#[test]
fn mandelbrot_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (params(&[]), 0, BorderMode::Clamp),
            (
                params(&[
                    ("factor", ParamValue::Float(4.0)),
                    ("zoom", ParamValue::Float(40.0)),
                    ("angle", ParamValue::Float(-60.0)),
                    ("quality", ParamValue::Int(3)),
                    ("invert_colors", ParamValue::Bool(true)),
                    ("blend_mode", ParamValue::Choice(14)),
                ]),
                0,
                BorderMode::Clamp,
            ),
        ],
    )
}

#[test]
fn mandelbrot_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
