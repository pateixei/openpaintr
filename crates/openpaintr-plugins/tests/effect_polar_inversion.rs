mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{ParamBag, ParamValue};

const PACKAGE: &str = "polar-inversion";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Scale", "scale", Kind::Float),
    ("Offset X", "offset_x", Kind::Float),
    ("Offset Y", "offset_y", Kind::Float),
    (
        "Edge Behavior",
        "edge_behavior",
        Kind::Choice(&["Clamp", "Wrap", "Reflect", "Transparent"]),
    ),
    ("Quality", "quality", Kind::Int),
];

// Measured on Linux x86_64 on 2026-12-16 against Paint.NET 5.2 references
// 659-1012. Max tolerances are the measured per-channel maxima; mean
// tolerances are the measured per-channel means rounded up to two decimal places.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 659,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 660,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 661,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 662,
        max: [1, 8, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 663,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 664,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 665,
        max: [1, 0, 0, 1],
        mean: [0.01, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 666,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 667,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 668,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 669,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 670,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 671,
        max: [0, 1, 1, 1],
        mean: [0.00, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 672,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 673,
        max: [0, 0, 1, 1],
        mean: [0.00, 0.00, 0.01, 0.01],
    },
    Tolerance {
        test: 1012,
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
fn polar_inversion_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Polar Inversion", PARAMS, TOLERANCES)
}

#[test]
fn polar_inversion_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled_sources(
        PACKAGE,
        &[
            params(&[]),
            params(&[
                ("scale", ParamValue::Float(-3.0)),
                ("offset_y", ParamValue::Float(0.5)),
                ("edge_behavior", ParamValue::Choice(1)),
                ("quality", ParamValue::Int(2)),
            ]),
            params(&[("edge_behavior", ParamValue::Choice(3))]),
            params(&[
                ("edge_behavior", ParamValue::Choice(0)),
                ("quality", ParamValue::Int(3)),
            ]),
        ],
    )
}

#[test]
fn polar_inversion_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
