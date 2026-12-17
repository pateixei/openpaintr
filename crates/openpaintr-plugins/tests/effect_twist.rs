mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{ParamBag, ParamValue};

const PACKAGE: &str = "twist";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Amount / Direction", "amount", Kind::Int),
    ("Size", "size", Kind::Float),
    ("Center X", "center_x", Kind::Float),
    ("Center Y", "center_y", Kind::Float),
    ("Quality", "quality", Kind::Int),
];

// Measured on Linux x86_64 on 2026-12-16 against Paint.NET 5.2 references
// 712-1011. Max tolerances are the measured per-channel maxima; mean
// tolerances are the measured per-channel means rounded up to two decimal places.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 712,
        max: [4, 2, 2, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 713,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 714,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    Tolerance {
        test: 715,
        max: [13, 14, 1, 0],
        mean: [0.02, 0.08, 0.01, 0.00],
    },
    Tolerance {
        test: 716,
        max: [2, 2, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 717,
        max: [1, 4, 2, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 718,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 719,
        max: [0, 1, 1, 0],
        mean: [0.00, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 720,
        max: [3, 6, 5, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 721,
        max: [4, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    Tolerance {
        test: 722,
        max: [4, 2, 2, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 723,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 724,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 725,
        max: [2, 2, 2, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 726,
        max: [2, 0, 0, 1],
        mean: [0.01, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 1011,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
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
fn twist_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Twist", PARAMS, TOLERANCES)
}

#[test]
fn twist_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled_sources(
        PACKAGE,
        &[
            params(&[]),
            params(&[
                ("amount", ParamValue::Int(-120)),
                ("size", ParamValue::Float(1.6)),
                ("center_x", ParamValue::Float(0.3)),
                ("quality", ParamValue::Int(3)),
            ]),
        ],
    )
}

#[test]
fn twist_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
