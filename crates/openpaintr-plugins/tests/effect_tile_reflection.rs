mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{ParamBag, ParamValue};

const PACKAGE: &str = "tile-reflection";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Angle", "angle", Kind::Float),
    ("Tile Size", "tile_size", Kind::Float),
    ("Curvature", "curvature", Kind::Float),
    ("Offset X", "offset", Kind::PairX),
    ("Offset Y", "offset", Kind::PairY),
    (
        "Edge Behavior",
        "edge_behavior",
        Kind::Choice(&["Clamp", "Wrap", "Reflect", "Transparent"]),
    ),
    ("Quality", "quality", Kind::Int),
];

// Measured on Linux x86_64 on 2026-12-16 against Paint.NET 5.2 references
// 691-1014. Max tolerances are the measured per-channel maxima; mean
// tolerances are the measured per-channel means rounded up to two decimal places.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 691,
        max: [128, 235, 176, 164],
        mean: [0.02, 0.03, 0.02, 0.01],
    },
    Tolerance {
        test: 692,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 693,
        max: [3, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    Tolerance {
        test: 694,
        max: [210, 206, 145, 0],
        mean: [0.04, 0.10, 0.01, 0.00],
    },
    Tolerance {
        test: 695,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 696,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 697,
        max: [2, 0, 3, 4],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    Tolerance {
        test: 698,
        max: [190, 253, 252, 39],
        mean: [0.07, 0.07, 0.07, 0.01],
    },
    Tolerance {
        test: 699,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 700,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 701,
        max: [255, 255, 255, 253],
        mean: [0.68, 0.71, 0.59, 0.29],
    },
    Tolerance {
        test: 702,
        max: [255, 255, 241, 255],
        mean: [0.65, 0.67, 0.59, 0.28],
    },
    Tolerance {
        test: 703,
        max: [190, 60, 220, 255],
        mean: [0.10, 0.03, 0.15, 0.17],
    },
    Tolerance {
        test: 704,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 705,
        max: [160, 198, 255, 243],
        mean: [0.02, 0.02, 0.03, 0.02],
    },
    Tolerance {
        test: 706,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 707,
        max: [128, 235, 176, 164],
        mean: [0.02, 0.03, 0.02, 0.01],
    },
    Tolerance {
        test: 708,
        max: [7, 6, 7, 4],
        mean: [0.02, 0.02, 0.02, 0.01],
    },
    Tolerance {
        test: 709,
        max: [24, 4, 43, 29],
        mean: [0.01, 0.01, 0.02, 0.02],
    },
    Tolerance {
        test: 710,
        max: [213, 209, 255, 91],
        mean: [0.02, 0.02, 0.02, 0.01],
    },
    Tolerance {
        test: 711,
        max: [2, 0, 4, 255],
        mean: [0.01, 0.00, 0.01, 0.02],
    },
    Tolerance {
        test: 1014,
        max: [0, 0, 0, 5],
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
fn tile_reflection_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Tile Reflection", PARAMS, TOLERANCES)
}

#[test]
fn tile_reflection_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled_sources(
        PACKAGE,
        &[
            params(&[]),
            params(&[
                ("angle", ParamValue::Float(-70.0)),
                ("tile_size", ParamValue::Float(90.0)),
                ("curvature", ParamValue::Float(-40.0)),
                ("offset", ParamValue::Pair(0.2, 0.5)),
                ("edge_behavior", ParamValue::Choice(1)),
                ("quality", ParamValue::Int(2)),
            ]),
            params(&[("edge_behavior", ParamValue::Choice(3))]),
        ],
    )
}

#[test]
fn tile_reflection_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
