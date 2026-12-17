mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue};

const PACKAGE: &str = "outline";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Thickness", "thickness", Kind::Int),
    ("Intensity", "intensity", Kind::Int),
    ("Quality", "quality", Kind::Int),
];

// Measured on Linux x86_64 on 2026-12-16 against Paint.NET 5.2 references. Max
// tolerances are the measured per-channel maxima; mean tolerances are the
// measured per-channel means rounded up to two decimal places.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 403,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 404,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 405,
        max: [1, 0, 1, 0],
        mean: [0.03, 0.00, 0.03, 0.00],
    },
    Tolerance {
        test: 406,
        max: [1, 1, 0, 0],
        mean: [0.03, 0.18, 0.00, 0.00],
    },
    Tolerance {
        test: 407,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 408,
        max: [1, 1, 1, 0],
        mean: [0.33, 0.36, 0.24, 0.00],
    },
    Tolerance {
        test: 409,
        max: [1, 0, 1, 0],
        mean: [0.19, 0.00, 0.19, 0.00],
    },
    Tolerance {
        test: 410,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 411,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 412,
        max: [1, 0, 1, 0],
        mean: [0.05, 0.00, 0.05, 0.00],
    },
    Tolerance {
        test: 413,
        max: [13, 13, 25, 0],
        mean: [0.20, 0.20, 0.20, 0.00],
    },
    Tolerance {
        test: 414,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 415,
        max: [1, 0, 1, 0],
        mean: [0.03, 0.00, 0.03, 0.00],
    },
    Tolerance {
        test: 916,
        max: [13, 13, 25, 0],
        mean: [0.20, 0.20, 0.20, 0.00],
    },
    Tolerance {
        test: 917,
        max: [10, 17, 12, 1],
        mean: [0.41, 0.41, 0.41, 0.02],
    },
    Tolerance {
        test: 918,
        max: [9, 9, 17, 1],
        mean: [0.09, 0.10, 0.10, 0.03],
    },
    Tolerance {
        test: 919,
        max: [6, 12, 8, 1],
        mean: [0.12, 0.12, 0.12, 0.01],
    },
    Tolerance {
        test: 920,
        max: [6, 6, 6, 0],
        mean: [0.02, 0.03, 0.03, 0.00],
    },
    Tolerance {
        test: 921,
        max: [3, 3, 3, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 922,
        max: [2, 2, 2, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 923,
        max: [1, 0, 1, 0],
        mean: [0.03, 0.00, 0.03, 0.00],
    },
    Tolerance {
        test: 924,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 925,
        max: [70, 43, 86, 0],
        mean: [0.25, 0.25, 0.25, 0.00],
    },
    Tolerance {
        test: 926,
        max: [13, 13, 12, 1],
        mean: [0.10, 0.11, 0.11, 0.01],
    },
    Tolerance {
        test: 927,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.02, 0.01, 0.00],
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
fn outline_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "Outline", PARAMS, TOLERANCES)
}

#[test]
fn outline_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (
                params(&[("thickness", ParamValue::Int(3))]),
                3,
                BorderMode::Clamp,
            ),
            (
                params(&[
                    ("thickness", ParamValue::Int(20)),
                    ("intensity", ParamValue::Int(80)),
                ]),
                20,
                BorderMode::Clamp,
            ),
        ],
    )
}

#[test]
fn outline_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[("thickness", ParamValue::Int(3))]))
}
