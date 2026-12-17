mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue};

const PACKAGE: &str = "pencil-sketch";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Pencil tip size", "tip_size", Kind::Float),
    ("Range", "range", Kind::Float),
];

// Measured on Linux x86_64 on 2026-12-11 against Paint.NET 5.2 references
// 551-560 with the first Pencil Sketch model. Max tolerances are the measured
// per-channel maxima; mean tolerances are the measured per-channel means rounded
// up to two decimal places. Means are 0-0.3 levels except Range 20 (559), at
// 1.2; 558's maximum is a single border pixel.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 551,
        max: [2, 2, 2, 0],
        mean: [0.25, 0.25, 0.25, 0.00],
    },
    Tolerance {
        test: 552,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 553,
        max: [1, 1, 1, 1],
        mean: [0.02, 0.02, 0.02, 0.01],
    },
    Tolerance {
        test: 554,
        max: [1, 1, 1, 0],
        mean: [0.18, 0.18, 0.18, 0.00],
    },
    Tolerance {
        test: 555,
        max: [2, 2, 2, 0],
        mean: [0.26, 0.26, 0.26, 0.00],
    },
    Tolerance {
        test: 556,
        max: [2, 2, 2, 1],
        mean: [0.16, 0.16, 0.16, 0.02],
    },
    Tolerance {
        test: 557,
        max: [1, 1, 1, 3],
        mean: [0.05, 0.05, 0.05, 0.04],
    },
    Tolerance {
        test: 558,
        max: [155, 155, 155, 0],
        mean: [0.29, 0.29, 0.29, 0.00],
    },
    Tolerance {
        test: 559,
        max: [17, 17, 17, 0],
        mean: [1.16, 1.16, 1.16, 0.00],
    },
    Tolerance {
        test: 560,
        max: [1, 1, 1, 1],
        mean: [0.02, 0.02, 0.02, 0.01],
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
fn pencil_sketch_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Pencil Sketch", PARAMS, TOLERANCES)
}

#[test]
fn pencil_sketch_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (params(&[]), 30, BorderMode::Mirror),
            (
                params(&[
                    ("tip_size", ParamValue::Float(8.0)),
                    ("range", ParamValue::Float(-12.5)),
                ]),
                30,
                BorderMode::Mirror,
            ),
        ],
    )
}

#[test]
fn pencil_sketch_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
