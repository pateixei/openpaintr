mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{ParamBag, ParamValue};

const PACKAGE: &str = "zoom-blur";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Distance", "distance", Kind::Float),
    ("Focus", "focus", Kind::Float),
    ("Center X", "center_x", Kind::Float),
    ("Center Y", "center_y", Kind::Float),
    ("Quality", "quality", Kind::Float),
];

// Measured on Linux x86_64 on 2026-12-11 against Paint.NET 5.2 references
// 629-643 and 1088-1091. Max tolerances are the measured per-channel maxima;
// mean tolerances are the measured per-channel means rounded up to two
// decimal places. The largest means are 2.87 (Distance 0.25, 633), 2.50
// (1091), 1.91 (632), and 1.19 (634); the others are at most 0.76.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 629,
        max: [12, 12, 4, 1],
        mean: [0.21, 0.19, 0.13, 0.11],
    },
    Tolerance {
        test: 630,
        max: [0, 0, 0, 2],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 631,
        max: [4, 0, 2, 2],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    Tolerance {
        test: 632,
        max: [17, 12, 1, 0],
        mean: [1.05, 1.91, 0.08, 0.00],
    },
    Tolerance {
        test: 633,
        max: [23, 23, 21, 6],
        mean: [2.84, 2.87, 2.59, 1.25],
    },
    Tolerance {
        test: 634,
        max: [18, 13, 7, 4],
        mean: [1.19, 1.04, 0.64, 0.39],
    },
    Tolerance {
        test: 635,
        max: [6, 1, 3, 5],
        mean: [0.01, 0.01, 0.02, 0.01],
    },
    Tolerance {
        test: 636,
        max: [9, 10, 6, 2],
        mean: [0.55, 0.46, 0.37, 0.31],
    },
    Tolerance {
        test: 637,
        max: [14, 19, 15, 2],
        mean: [0.46, 0.50, 0.36, 0.25],
    },
    Tolerance {
        test: 638,
        max: [5, 0, 2, 2],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    Tolerance {
        test: 639,
        max: [12, 12, 4, 1],
        mean: [0.21, 0.19, 0.13, 0.11],
    },
    Tolerance {
        test: 640,
        max: [3, 4, 3, 1],
        mean: [0.10, 0.11, 0.07, 0.04],
    },
    Tolerance {
        test: 641,
        max: [3, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    Tolerance {
        test: 642,
        max: [16, 16, 16, 1],
        mean: [0.28, 0.33, 0.20, 0.17],
    },
    Tolerance {
        test: 643,
        max: [7, 1, 8, 9],
        mean: [0.08, 0.01, 0.07, 0.10],
    },
    Tolerance {
        test: 1088,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 1089,
        max: [16, 16, 16, 0],
        mean: [0.02, 0.02, 0.02, 0.00],
    },
    Tolerance {
        test: 1090,
        max: [17, 13, 14, 0],
        mean: [0.76, 0.31, 0.22, 0.00],
    },
    Tolerance {
        test: 1091,
        max: [6, 12, 15, 0],
        mean: [2.50, 1.41, 1.56, 0.00],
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
fn zoom_blur_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Zoom Blur", PARAMS, TOLERANCES)
}

#[test]
fn zoom_blur_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled_sources(
        PACKAGE,
        &[
            params(&[]),
            params(&[
                ("distance", ParamValue::Float(0.25)),
                ("center_x", ParamValue::Float(-1.2)),
            ]),
            params(&[
                ("distance", ParamValue::Float(4.0)),
                ("focus", ParamValue::Float(1.0)),
                ("quality", ParamValue::Float(3.0)),
            ]),
        ],
    )
}

#[test]
fn zoom_blur_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
