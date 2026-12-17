mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue};

const PACKAGE: &str = "glow";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Radius", "radius", Kind::Float),
    ("Brightness", "brightness", Kind::Int),
    ("Contrast", "contrast", Kind::Int),
];

// Measured on Linux x86_64 on 2026-12-11 against Paint.NET 5.2 references
// 525-537. Max tolerances are the measured per-channel maxima; mean
// tolerances are the measured per-channel means rounded up to two decimal
// places. The largest means are 1.82 (528) and 1.14 (Radius 20, 530); the
// others are at most 0.77. Contrast 100 (536) has single pixels at the
// opposite extreme.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 525,
        max: [11, 12, 12, 2],
        mean: [0.29, 0.31, 0.24, 0.04],
    },
    Tolerance {
        test: 526,
        max: [0, 0, 0, 2],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 527,
        max: [20, 2, 20, 15],
        mean: [0.27, 0.08, 0.21, 0.32],
    },
    Tolerance {
        test: 528,
        max: [13, 13, 2, 0],
        mean: [0.74, 1.82, 0.18, 0.00],
    },
    Tolerance {
        test: 529,
        max: [14, 16, 15, 0],
        mean: [0.16, 0.17, 0.14, 0.00],
    },
    Tolerance {
        test: 530,
        max: [10, 12, 14, 4],
        mean: [1.07, 1.14, 0.83, 0.20],
    },
    Tolerance {
        test: 531,
        max: [21, 2, 21, 15],
        mean: [0.54, 0.16, 0.43, 0.64],
    },
    Tolerance {
        test: 532,
        max: [4, 4, 6, 2],
        mean: [0.08, 0.09, 0.07, 0.04],
    },
    Tolerance {
        test: 533,
        max: [11, 12, 12, 2],
        mean: [0.25, 0.26, 0.20, 0.04],
    },
    Tolerance {
        test: 534,
        max: [21, 3, 20, 15],
        mean: [0.28, 0.12, 0.77, 0.32],
    },
    Tolerance {
        test: 535,
        max: [6, 3, 7, 2],
        mean: [0.21, 0.18, 0.23, 0.04],
    },
    Tolerance {
        test: 536,
        max: [255, 255, 255, 2],
        mean: [0.22, 0.28, 0.23, 0.04],
    },
    Tolerance {
        test: 537,
        max: [22, 2, 18, 15],
        mean: [0.25, 0.07, 0.77, 0.32],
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
fn glow_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Glow", PARAMS, TOLERANCES)
}

#[test]
fn glow_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (params(&[]), 9, BorderMode::Mirror),
            (
                params(&[
                    ("radius", ParamValue::Float(20.0)),
                    ("brightness", ParamValue::Int(-60)),
                    ("contrast", ParamValue::Int(100)),
                ]),
                30,
                BorderMode::Mirror,
            ),
            (
                params(&[
                    ("radius", ParamValue::Float(1.5)),
                    ("contrast", ParamValue::Int(-40)),
                ]),
                3,
                BorderMode::Mirror,
            ),
        ],
    )
}

#[test]
fn glow_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
