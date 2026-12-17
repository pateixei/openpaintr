mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue};

const PACKAGE: &str = "ink-sketch";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Ink Outline", "ink_outline", Kind::Int),
    ("Coloring", "coloring", Kind::Int),
];

// Measured on Linux x86_64 on 2026-12-11 against Paint.NET 5.2 references
// 561-570 with the first Ink Sketch model. Max tolerances are the measured
// per-channel maxima; mean tolerances are the measured per-channel means rounded
// up to two decimal places. Every mean is under 0.5; the maxima are single pixels
// whose ink threshold flips.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 561,
        max: [5, 8, 8, 2],
        mean: [0.13, 0.15, 0.12, 0.06],
    },
    Tolerance {
        test: 562,
        max: [0, 0, 0, 2],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 563,
        max: [20, 2, 20, 15],
        mean: [0.16, 0.07, 0.13, 0.46],
    },
    Tolerance {
        test: 564,
        max: [11, 2, 1, 0],
        mean: [0.16, 0.28, 0.05, 0.00],
    },
    Tolerance {
        test: 565,
        max: [114, 109, 72, 2],
        mean: [0.23, 0.25, 0.19, 0.06],
    },
    Tolerance {
        test: 566,
        max: [3, 3, 3, 2],
        mean: [0.06, 0.07, 0.06, 0.06],
    },
    Tolerance {
        test: 567,
        max: [20, 2, 20, 15],
        mean: [0.11, 0.03, 0.07, 0.46],
    },
    Tolerance {
        test: 568,
        max: [2, 3, 2, 2],
        mean: [0.07, 0.07, 0.07, 0.06],
    },
    Tolerance {
        test: 569,
        max: [4, 3, 5, 2],
        mean: [0.12, 0.13, 0.13, 0.06],
    },
    Tolerance {
        test: 570,
        max: [19, 3, 21, 15],
        mean: [0.15, 0.05, 0.13, 0.46],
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
fn ink_sketch_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Ink Sketch", PARAMS, TOLERANCES)
}

#[test]
fn ink_sketch_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (params(&[]), 9, BorderMode::Mirror),
            (
                params(&[
                    ("ink_outline", ParamValue::Int(80)),
                    ("coloring", ParamValue::Int(10)),
                ]),
                9,
                BorderMode::Mirror,
            ),
        ],
    )
}

#[test]
fn ink_sketch_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
