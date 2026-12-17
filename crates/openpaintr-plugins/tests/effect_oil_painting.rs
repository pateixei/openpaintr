mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue};

const PACKAGE: &str = "oil-painting";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Brush size", "brush_size", Kind::Int),
    ("Granularity", "granularity", Kind::Float),
    (
        "Kernel Shape",
        "kernel_shape",
        Kind::Choice(&["Circle", "Square"]),
    ),
];

// Measured on Linux x86_64 on 2026-12-11 against Paint.NET 5.2 references
// 514-524 and 1083-1087. Max tolerances are the measured per-channel maxima;
// mean tolerances are the measured per-channel means rounded up to two
// decimal places. The largest mean is 1.59 (Brush size 50, 519) and the
// others are at most 0.27; the large maxima are single pixels where two
// levels nearly tie.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 514,
        max: [198, 255, 251, 14],
        mean: [0.13, 0.11, 0.19, 0.01],
    },
    Tolerance {
        test: 515,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 516,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 517,
        max: [27, 207, 2, 0],
        mean: [0.01, 0.02, 0.01, 0.00],
    },
    Tolerance {
        test: 518,
        max: [6, 6, 7, 0],
        mean: [0.09, 0.09, 0.09, 0.00],
    },
    Tolerance {
        test: 519,
        max: [208, 255, 234, 84],
        mean: [0.96, 1.06, 1.59, 0.09],
    },
    Tolerance {
        test: 520,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 521,
        max: [192, 253, 249, 15],
        mean: [0.23, 0.27, 0.26, 0.01],
    },
    Tolerance {
        test: 522,
        max: [3, 1, 2, 1],
        mean: [0.02, 0.01, 0.02, 0.01],
    },
    Tolerance {
        test: 523,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 524,
        max: [200, 255, 250, 16],
        mean: [0.17, 0.15, 0.26, 0.01],
    },
    Tolerance {
        test: 1083,
        max: [7, 7, 7, 0],
        mean: [0.14, 0.14, 0.14, 0.00],
    },
    Tolerance {
        test: 1084,
        max: [2, 2, 2, 0],
        mean: [0.06, 0.06, 0.06, 0.00],
    },
    Tolerance {
        test: 1085,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 1086,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 1087,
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
fn oil_painting_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Oil Painting", PARAMS, TOLERANCES)
}

#[test]
fn oil_painting_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (params(&[]), 10, BorderMode::Clamp),
            (
                params(&[
                    ("brush_size", ParamValue::Int(3)),
                    ("granularity", ParamValue::Float(1.0)),
                    ("kernel_shape", ParamValue::Choice(1)),
                ]),
                3,
                BorderMode::Clamp,
            ),
        ],
    )
}

#[test]
fn oil_painting_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
