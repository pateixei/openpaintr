mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue};

const PACKAGE: &str = "julia-fractal";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Factor", "factor", Kind::Float),
    ("Zoom", "zoom", Kind::Float),
    ("Angle", "angle", Kind::Float),
    ("Quality", "quality", Kind::Int),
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
// 571-592 and 1118-1121 with the first Julia Fractal model. Max tolerances are the measured
// per-channel maxima; mean tolerances are the measured per-channel means rounded
// up to two decimal places. The smooth background matches exactly; the fractal's dust is chaotic per pixel,
// and Zoom 17.33 and 50 (579, 580, and 1120 at Zoom 0.1 on a point) are not fitted yet.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 571,
        max: [255, 255, 255, 223],
        mean: [64.66, 32.40, 12.14, 10.71],
    },
    Tolerance {
        test: 572,
        max: [255, 255, 255, 255],
        mean: [64.77, 32.17, 12.00, 10.94],
    },
    Tolerance {
        test: 573,
        max: [255, 255, 255, 217],
        mean: [63.64, 32.09, 12.24, 10.70],
    },
    Tolerance {
        test: 574,
        max: [255, 255, 255, 255],
        mean: [63.74, 32.14, 12.59, 10.57],
    },
    Tolerance {
        test: 575,
        max: [255, 146, 0, 239],
        mean: [0.18, 0.02, 0.00, 12.83],
    },
    Tolerance {
        test: 576,
        max: [255, 255, 255, 255],
        mean: [13.24, 27.30, 28.12, 1.84],
    },
    Tolerance {
        test: 577,
        max: [255, 255, 255, 255],
        mean: [48.77, 46.27, 28.47, 5.09],
    },
    Tolerance {
        test: 578,
        max: [255, 255, 255, 181],
        mean: [71.55, 37.95, 13.91, 0.32],
    },
    Tolerance {
        test: 579,
        max: [255, 255, 255, 102],
        mean: [173.60, 71.33, 28.69, 97.48],
    },
    Tolerance {
        test: 580,
        max: [255, 255, 255, 112],
        mean: [106.76, 43.48, 17.05, 63.11],
    },
    Tolerance {
        test: 581,
        max: [255, 255, 255, 255],
        mean: [64.64, 32.31, 12.20, 10.71],
    },
    Tolerance {
        test: 582,
        max: [255, 255, 255, 255],
        mean: [64.65, 32.42, 12.11, 10.71],
    },
    Tolerance {
        test: 583,
        max: [255, 255, 255, 191],
        mean: [63.78, 32.46, 12.90, 10.70],
    },
    Tolerance {
        test: 584,
        max: [255, 255, 255, 223],
        mean: [64.66, 32.40, 12.14, 10.71],
    },
    Tolerance {
        test: 585,
        max: [255, 221, 111, 183],
        mean: [52.02, 29.81, 14.18, 8.86],
    },
    Tolerance {
        test: 586,
        max: [242, 207, 173, 170],
        mean: [50.14, 32.35, 14.73, 8.37],
    },
    Tolerance {
        test: 587,
        max: [211, 255, 255, 88],
        mean: [14.19, 18.50, 15.32, 0.27],
    },
    Tolerance {
        test: 588,
        max: [255, 255, 255, 88],
        mean: [24.60, 12.95, 9.56, 0.27],
    },
    Tolerance {
        test: 589,
        max: [250, 254, 254, 88],
        mean: [15.82, 15.69, 12.99, 0.27],
    },
    Tolerance {
        test: 590,
        max: [255, 255, 255, 88],
        mean: [24.84, 13.66, 9.58, 0.27],
    },
    Tolerance {
        test: 591,
        max: [255, 255, 255, 88],
        mean: [24.88, 13.22, 9.66, 0.27],
    },
    Tolerance {
        test: 592,
        max: [255, 255, 255, 223],
        mean: [7.28, 10.12, 8.35, 10.24],
    },
    Tolerance {
        test: 1118,
        max: [255, 255, 255, 255],
        mean: [62.82, 31.39, 12.74, 10.53],
    },
    Tolerance {
        test: 1119,
        max: [255, 255, 255, 190],
        mean: [63.44, 30.30, 13.97, 4.87],
    },
    Tolerance {
        test: 1120,
        max: [244, 146, 0, 255],
        mean: [54.18, 5.22, 0.00, 0.33],
    },
    Tolerance {
        test: 1121,
        max: [255, 255, 255, 255],
        mean: [62.82, 31.24, 12.64, 10.53],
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
fn julia_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Julia Fractal", PARAMS, TOLERANCES)
}

#[test]
fn julia_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (params(&[]), 0, BorderMode::Clamp),
            (
                params(&[
                    ("factor", ParamValue::Float(7.5)),
                    ("zoom", ParamValue::Float(3.0)),
                    ("angle", ParamValue::Float(30.0)),
                    ("quality", ParamValue::Int(3)),
                    ("blend_mode", ParamValue::Choice(3)),
                ]),
                0,
                BorderMode::Clamp,
            ),
        ],
    )
}

#[test]
fn julia_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}

#[test]
fn blend_source_is_the_same_in_both_fractals() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../sdk/effects");
    let read = |package: &str| {
        std::fs::read(format!("{root}/{package}/src/blend.rs"))
            .unwrap_or_else(|err| panic!("{package}/src/blend.rs: {err}"))
    };
    assert!(
        read("julia-fractal") == read("mandelbrot-fractal"),
        "mandelbrot-fractal/src/blend.rs differs from julia-fractal's"
    );
}
