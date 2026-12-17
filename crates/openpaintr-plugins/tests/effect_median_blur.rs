mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue};

const PACKAGE: &str = "median-blur";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Radius", "radius", Kind::Int),
    ("Percentile", "percentile", Kind::Int),
    ("Quality", "quality", Kind::Int),
];

// Measured on Linux x86_64 on 2026-12-16 against Paint.NET 5.2 references. Max
// tolerances are the measured per-channel maxima; mean tolerances are the
// measured per-channel means rounded up to two decimal places.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 442,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 443,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 444,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 445,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 446,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 447,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 448,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 449,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 450,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 451,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 452,
        max: [62, 63, 63, 40],
        mean: [1.97, 1.89, 1.88, 0.16],
    },
    Tolerance {
        test: 453,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 454,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 901,
        max: [62, 63, 63, 40],
        mean: [1.97, 1.89, 1.88, 0.16],
    },
    Tolerance {
        test: 902,
        max: [31, 33, 32, 20],
        mean: [0.99, 0.95, 0.95, 0.10],
    },
    Tolerance {
        test: 903,
        max: [18, 18, 22, 10],
        mean: [0.48, 0.47, 0.47, 0.06],
    },
    Tolerance {
        test: 904,
        max: [13, 14, 13, 4],
        mean: [0.32, 0.31, 0.31, 0.02],
    },
    Tolerance {
        test: 905,
        max: [6, 6, 6, 2],
        mean: [0.09, 0.09, 0.09, 0.02],
    },
    Tolerance {
        test: 906,
        max: [4, 4, 4, 2],
        mean: [0.06, 0.05, 0.05, 0.02],
    },
    Tolerance {
        test: 907,
        max: [2, 2, 2, 0],
        mean: [0.02, 0.02, 0.01, 0.00],
    },
    Tolerance {
        test: 908,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 909,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 910,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 911,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 912,
        max: [22, 20, 20, 12],
        mean: [1.34, 1.37, 1.37, 0.80],
    },
    Tolerance {
        test: 913,
        max: [6, 6, 6, 2],
        mean: [0.16, 0.16, 0.16, 0.14],
    },
    Tolerance {
        test: 914,
        max: [126, 126, 126, 1],
        mean: [0.30, 0.27, 0.32, 0.09],
    },
    Tolerance {
        test: 915,
        max: [16, 16, 16, 1],
        mean: [0.07, 0.06, 0.07, 0.01],
    },
];

fn params(values: &[(&str, ParamValue)]) -> ParamBag {
    let mut bag = ParamBag::new();
    for (key, value) in values {
        bag.set((*key).to_owned(), *value);
    }
    bag
}

#[test]
fn median_blur_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "Median Blur", PARAMS, TOLERANCES)
}

#[test]
fn median_blur_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (
                params(&[("radius", ParamValue::Int(10))]),
                10,
                BorderMode::Clamp,
            ),
            (
                params(&[
                    ("radius", ParamValue::Int(4)),
                    ("percentile", ParamValue::Int(80)),
                ]),
                4,
                BorderMode::Clamp,
            ),
            (
                params(&[("radius", ParamValue::Int(0))]),
                0,
                BorderMode::Clamp,
            ),
        ],
    )
}

#[test]
fn median_blur_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[("radius", ParamValue::Int(10))]))
}
