mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{ParamBag, ParamValue};

const PACKAGE: &str = "bulge";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Bulge", "bulge", Kind::Float),
    ("Center X", "center", Kind::PairX),
    ("Center Y", "center", Kind::PairY),
    (
        "Edge Behavior",
        "edge_behavior",
        Kind::Choice(&["Clamp", "Wrap", "Reflect", "Transparent"]),
    ),
    ("Quality", "quality", Kind::Int),
];

// Measured on Linux x86_64 on 2026-12-16 against Paint.NET 5.2 references
// 644-1016. Max tolerances are the measured per-channel maxima; mean
// tolerances are the measured per-channel means rounded up to two decimal places.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 644,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 645,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 646,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 647,
        max: [1, 4, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 648,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 649,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 650,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 651,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 652,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 653,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 654,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 655,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 656,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 657,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 658,
        max: [2, 0, 0, 1],
        mean: [0.01, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 1010,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 1016,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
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
fn bulge_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Bulge", PARAMS, TOLERANCES)
}

#[test]
fn bulge_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled_sources(
        PACKAGE,
        &[
            params(&[]),
            params(&[
                ("bulge", ParamValue::Float(-2.0)),
                ("center", ParamValue::Pair(0.4, -0.3)),
                ("edge_behavior", ParamValue::Choice(2)),
                ("quality", ParamValue::Int(3)),
            ]),
            params(&[
                ("bulge", ParamValue::Float(1.0)),
                ("edge_behavior", ParamValue::Choice(1)),
                ("quality", ParamValue::Int(2)),
            ]),
        ],
    )
}

#[test]
fn bulge_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}

#[test]
fn distortion_packages_share_one_warp_module() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../sdk/effects");
    for package in [
        "bulge",
        "polar-inversion",
        "spherize",
        "tile-reflection",
        "twist",
        "waves",
    ] {
        assert!(
            !std::path::Path::new(&format!("{root}/{package}/src/warp.rs")).exists(),
            "{package}/src/warp.rs should be replaced by openpdnr_plugin_sdk::warp"
        );
    }
}
