mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue};

const PACKAGE: &str = "bokeh-blur";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Radius", "radius", Kind::Float),
    ("Gamma Boost", "gamma_boost", Kind::Float),
    ("Quality", "quality", Kind::Int),
];

// Measured on Linux x86_64 on 2026-12-11 against Paint.NET 5.2 references
// 478-490 and 1075-1082. Max tolerances are the measured per-channel maxima;
// mean tolerances are the measured per-channel means rounded up to two
// decimal places. Every mean is at most 0.19 (Radius or Gamma cases
// included).
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 478,
        max: [1, 1, 1, 1],
        mean: [0.02, 0.03, 0.02, 0.01],
    },
    Tolerance {
        test: 479,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 480,
        max: [2, 1, 1, 1],
        mean: [0.02, 0.01, 0.02, 0.02],
    },
    Tolerance {
        test: 481,
        max: [1, 1, 1, 0],
        mean: [0.02, 0.05, 0.01, 0.00],
    },
    Tolerance {
        test: 482,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 483,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.02],
    },
    Tolerance {
        test: 484,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 485,
        max: [2, 4, 2, 1],
        mean: [0.05, 0.05, 0.03, 0.01],
    },
    Tolerance {
        test: 486,
        max: [58, 70, 18, 1],
        mean: [0.11, 0.19, 0.05, 0.01],
    },
    Tolerance {
        test: 487,
        max: [9, 1, 4, 1],
        mean: [0.05, 0.01, 0.03, 0.02],
    },
    Tolerance {
        test: 488,
        max: [9, 7, 9, 1],
        mean: [0.10, 0.13, 0.08, 0.01],
    },
    Tolerance {
        test: 489,
        max: [2, 4, 2, 1],
        mean: [0.11, 0.13, 0.09, 0.03],
    },
    Tolerance {
        test: 490,
        max: [2, 1, 1, 1],
        mean: [0.02, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 1075,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 1076,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 1077,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 1078,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 1079,
        max: [40, 40, 40, 0],
        mean: [0.16, 0.16, 0.16, 0.00],
    },
    Tolerance {
        test: 1080,
        max: [1, 1, 1, 0],
        mean: [0.04, 0.04, 0.04, 0.00],
    },
    Tolerance {
        test: 1081,
        max: [4, 4, 4, 0],
        mean: [0.11, 0.11, 0.11, 0.00],
    },
    Tolerance {
        test: 1082,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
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
fn bokeh_blur_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Bokeh Blur", PARAMS, TOLERANCES)
}

#[test]
fn bokeh_blur_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (params(&[]), 25, BorderMode::Mirror),
            (
                params(&[
                    ("radius", ParamValue::Float(7.5)),
                    ("gamma_boost", ParamValue::Float(1.5)),
                ]),
                7,
                BorderMode::Mirror,
            ),
            (
                params(&[
                    ("radius", ParamValue::Float(12.3)),
                    ("quality", ParamValue::Int(1)),
                ]),
                12,
                BorderMode::Mirror,
            ),
            (
                params(&[("radius", ParamValue::Float(120.0))]),
                120,
                BorderMode::Mirror,
            ),
        ],
    )
}

#[test]
fn bokeh_blur_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
