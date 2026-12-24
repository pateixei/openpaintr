use crate::kernel;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue};

const PACKAGE: &str = "motion-blur";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Angle", "angle", Kind::Float),
    ("Distance", "distance", Kind::Float),
    ("Centered", "centered", Kind::Checkbox),
    (
        "Edge Behavior",
        "edge_behavior",
        Kind::Choice(&["Clamp", "Wrap", "Mirror", "Transparent"]),
    ),
];

// Measured on Linux x86_64 on 2026-12-16 against Paint.NET 5.2 references
// 416-937; cases 420, 421, 929, 930, and 936 re-measured on 2026-12-24 after
// reproducing the ±180° centered and ±90° trailing alpha gain. Max tolerances
// are the measured per-channel maxima; mean tolerances are the measured
// per-channel means rounded up to two decimal places.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 416,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 417,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 418,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    Tolerance {
        test: 419,
        max: [0, 1, 0, 0],
        mean: [0.00, 0.04, 0.00, 0.00],
    },
    Tolerance {
        test: 420,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 421,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 422,
        max: [1, 0, 0, 0],
        mean: [0.01, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 423,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 424,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.02, 0.01, 0.00],
    },
    Tolerance {
        test: 425,
        max: [1, 1, 1, 1],
        mean: [0.03, 0.01, 0.03, 0.05],
    },
    Tolerance {
        test: 426,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 427,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    Tolerance {
        test: 428,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 429,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 430,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 928,
        max: [1, 1, 1, 0],
        mean: [0.31, 0.31, 0.31, 0.00],
    },
    Tolerance {
        test: 929,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 930,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 931,
        max: [5, 8, 8, 1],
        mean: [0.14, 0.15, 0.13, 0.02],
    },
    Tolerance {
        test: 932,
        max: [1, 2, 1, 0],
        mean: [0.09, 0.09, 0.09, 0.00],
    },
    Tolerance {
        test: 933,
        max: [5, 8, 8, 1],
        mean: [0.14, 0.15, 0.13, 0.02],
    },
    Tolerance {
        test: 934,
        max: [1, 1, 1, 0],
        mean: [0.09, 0.08, 0.08, 0.00],
    },
    Tolerance {
        test: 935,
        max: [0, 0, 0, 8],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 936,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 937,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
];

fn params(values: &[(&str, ParamValue)]) -> ParamBag {
    let mut bag = ParamBag::new();
    for (key, value) in values {
        bag.set((*key).to_owned(), value.clone());
    }
    bag
}

#[test]
fn motion_blur_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "Motion Blur", PARAMS, TOLERANCES)
}

#[test]
fn motion_blur_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (params(&[]), 6, BorderMode::Clamp),
            (
                params(&[
                    ("angle", ParamValue::Float(-70.0)),
                    ("distance", ParamValue::Float(40.0)),
                    ("edge_behavior", ParamValue::Choice(1)),
                ]),
                21,
                BorderMode::Wrap,
            ),
            (
                params(&[
                    ("angle", ParamValue::Float(180.0)),
                    ("distance", ParamValue::Float(25.0)),
                    ("edge_behavior", ParamValue::Choice(2)),
                ]),
                14,
                BorderMode::Mirror,
            ),
            (
                params(&[
                    ("distance", ParamValue::Float(15.0)),
                    ("edge_behavior", ParamValue::Choice(3)),
                ]),
                9,
                BorderMode::Transparent,
            ),
            (
                params(&[
                    ("angle", ParamValue::Float(115.0)),
                    ("distance", ParamValue::Float(30.0)),
                    ("centered", ParamValue::Bool(false)),
                ]),
                31,
                BorderMode::Clamp,
            ),
            (
                params(&[
                    ("angle", ParamValue::Float(90.0)),
                    ("distance", ParamValue::Float(10.0)),
                    ("centered", ParamValue::Bool(false)),
                ]),
                11,
                BorderMode::Clamp,
            ),
            (
                params(&[
                    ("angle", ParamValue::Float(-90.0)),
                    ("distance", ParamValue::Float(10.0)),
                    ("centered", ParamValue::Bool(false)),
                ]),
                11,
                BorderMode::Clamp,
            ),
            (
                params(&[
                    ("angle", ParamValue::Float(-180.0)),
                    ("distance", ParamValue::Float(10.0)),
                    ("centered", ParamValue::Bool(true)),
                ]),
                6,
                BorderMode::Clamp,
            ),
        ],
    )
}

#[test]
fn motion_blur_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &ParamBag::new())
}
