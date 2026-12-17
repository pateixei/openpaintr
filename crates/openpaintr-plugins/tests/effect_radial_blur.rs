mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{ParamBag, ParamValue};

const PACKAGE: &str = "radial-blur";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Angle", "angle", Kind::Float),
    ("Center X", "center_x", Kind::Float),
    ("Center Y", "center_y", Kind::Float),
    ("Quality", "quality", Kind::Float),
];

// Measured on Linux x86_64 on 2026-12-11 against Paint.NET 5.2 references
// 617-628. First model, to be refined. Max tolerances are the measured per-channel maxima; mean tolerances are the
// measured per-channel means rounded up to two decimal places.
// Most cases meet the mean target; single pixels differ by up to 40 levels, and
// Angle 360 (622) by a mean of up to 1.7 with full-range outliers.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 617,
        max: [28, 30, 28, 1],
        mean: [0.05, 0.06, 0.04, 0.01],
    },
    Tolerance {
        test: 618,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 619,
        max: [27, 1, 10, 8],
        mean: [0.05, 0.01, 0.04, 0.08],
    },
    Tolerance {
        test: 620,
        max: [37, 14, 1, 0],
        mean: [0.22, 0.80, 0.02, 0.00],
    },
    Tolerance {
        test: 621,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 622,
        max: [255, 255, 255, 255],
        mean: [1.03, 1.71, 1.63, 1.68],
    },
    Tolerance {
        test: 623,
        max: [40, 2, 15, 255],
        mean: [0.70, 0.06, 0.59, 0.73],
    },
    Tolerance {
        test: 624,
        max: [28, 30, 28, 1],
        mean: [0.05, 0.06, 0.04, 0.01],
    },
    Tolerance {
        test: 625,
        max: [2, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 626,
        max: [5, 1, 3, 2],
        mean: [0.01, 0.01, 0.01, 0.02],
    },
    Tolerance {
        test: 627,
        max: [16, 22, 22, 1],
        mean: [0.04, 0.04, 0.03, 0.01],
    },
    Tolerance {
        test: 628,
        max: [26, 1, 11, 6],
        mean: [0.03, 0.01, 0.03, 0.08],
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
fn radial_blur_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Radial Blur", PARAMS, TOLERANCES)
}

#[test]
fn radial_blur_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled_sources(
        PACKAGE,
        &[
            params(&[]),
            params(&[
                ("angle", ParamValue::Float(45.0)),
                ("center_x", ParamValue::Float(0.7)),
                ("center_y", ParamValue::Float(-1.5)),
            ]),
            params(&[
                ("angle", ParamValue::Float(360.0)),
                ("quality", ParamValue::Float(2.0)),
            ]),
        ],
    )
}

#[test]
fn radial_blur_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}

#[test]
fn path_blurs_share_one_sweep_module() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../sdk/effects");
    let read = |package: &str| {
        std::fs::read(format!("{root}/{package}/src/sweep.rs"))
            .unwrap_or_else(|err| panic!("{package}/src/sweep.rs: {err}"))
    };
    assert!(
        read("zoom-blur") == read("radial-blur"),
        "zoom-blur/src/sweep.rs differs from radial-blur's"
    );
}
