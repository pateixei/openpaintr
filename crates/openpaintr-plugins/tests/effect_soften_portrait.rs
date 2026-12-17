mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue};

const PACKAGE: &str = "soften-portrait";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Softness", "softness", Kind::Float),
    ("Lighting", "lighting", Kind::Int),
    ("Warmth", "warmth", Kind::Int),
];

// Measured on Linux x86_64 on 2026-12-11 against Paint.NET 5.2 references
// 538-550 and 1110-1112 with the first Soften Portrait model. Max tolerances
// are the measured per-channel maxima; mean tolerances are the measured
// per-channel means rounded up to two decimal places. Warmth 0 (548) and the
// ramp (1110, 1112) are within 0.4; Warmth on saturated colors is approximate
// (red and blue means up to 10).
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 538,
        max: [33, 8, 43, 6],
        mean: [4.04, 0.40, 5.31, 0.09],
    },
    Tolerance {
        test: 539,
        max: [8, 0, 8, 1],
        mean: [8.00, 0.00, 8.00, 0.01],
    },
    Tolerance {
        test: 540,
        max: [22, 2, 28, 9],
        mean: [1.85, 0.17, 2.58, 0.50],
    },
    Tolerance {
        test: 541,
        max: [34, 32, 45, 0],
        mean: [5.02, 0.55, 6.16, 0.00],
    },
    Tolerance {
        test: 542,
        max: [36, 1, 45, 0],
        mean: [3.88, 0.01, 5.00, 0.00],
    },
    Tolerance {
        test: 543,
        max: [30, 17, 42, 17],
        mean: [4.28, 1.17, 5.97, 0.44],
    },
    Tolerance {
        test: 544,
        max: [22, 2, 30, 9],
        mean: [2.43, 0.28, 2.95, 0.67],
    },
    Tolerance {
        test: 545,
        max: [38, 10, 45, 6],
        mean: [6.67, 2.25, 5.60, 0.09],
    },
    Tolerance {
        test: 546,
        max: [27, 8, 44, 6],
        mean: [4.22, 1.94, 5.96, 0.09],
    },
    Tolerance {
        test: 547,
        max: [22, 2, 29, 9],
        mean: [2.13, 0.38, 2.73, 0.50],
    },
    Tolerance {
        test: 548,
        max: [6, 8, 7, 6],
        mean: [0.36, 0.40, 0.31, 0.09],
    },
    Tolerance {
        test: 549,
        max: [67, 8, 86, 6],
        mean: [7.50, 0.40, 9.76, 0.09],
    },
    Tolerance {
        test: 550,
        max: [29, 2, 34, 9],
        mean: [2.40, 0.17, 3.19, 0.50],
    },
    Tolerance {
        test: 1110,
        max: [1, 0, 1, 0],
        mean: [0.02, 0.00, 0.06, 0.00],
    },
    Tolerance {
        test: 1111,
        max: [7, 3, 31, 0],
        mean: [0.62, 0.23, 0.53, 0.00],
    },
    Tolerance {
        test: 1112,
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
fn soften_portrait_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Soften Portrait", PARAMS, TOLERANCES)
}

#[test]
fn soften_portrait_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (params(&[]), 21, BorderMode::Clamp),
            (
                params(&[
                    ("softness", ParamValue::Float(10.0)),
                    ("lighting", ParamValue::Int(-15)),
                    ("warmth", ParamValue::Int(20)),
                ]),
                42,
                BorderMode::Clamp,
            ),
        ],
    )
}

#[test]
fn soften_portrait_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
