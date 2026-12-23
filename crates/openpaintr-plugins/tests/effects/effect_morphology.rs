use crate::kernel;
use crate::reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{BorderMode, ParamBag, ParamValue};

const PACKAGE: &str = "morphology";

const PARAMS: &[(&str, &str, Kind)] = &[
    ("Width", "width", Kind::Int),
    ("Height", "height", Kind::Int),
    ("Linked", "linked", Kind::Checkbox),
    ("Mode", "mode", Kind::Choice(&["Erode", "Dilate"])),
];

// Measured on Linux x86_64 on 2026-12-16 against Paint.NET 5.2 references
// 491-1040. Max tolerances are the measured per-channel maxima; mean
// tolerances are the measured per-channel means rounded up to two decimal places.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 491,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 492,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 493,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 494,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 495,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 496,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 497,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 498,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 499,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 500,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 501,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 502,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 503,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 1035,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 1036,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 1037,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 1038,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 1039,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 1040,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
];

fn params(pairs: &[(&str, ParamValue)]) -> ParamBag {
    let mut bag = ParamBag::new();
    for (key, value) in pairs {
        bag.set((*key).to_owned(), value.clone());
    }
    bag
}

/// With Linked checked, Paint.NET's Width follows a changed Height; this
/// package reads Width for both, so such a case sets Width.
fn follow_linked_height(case: &reference::Case, params: &mut ParamBag) {
    let given = |name: &str| case.parameters.iter().any(|(key, _)| key == name);
    let linked = !matches!(params.get("linked"), Some(ParamValue::Bool(false)));
    if linked
        && given("Height")
        && !given("Width")
        && let Some(height) = params.get("height")
    {
        params.set(String::from("width"), height);
    }
}

#[test]
fn morphology_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references_with(
        PACKAGE,
        "> Morphology",
        PARAMS,
        TOLERANCES,
        follow_linked_height,
    )
}

#[test]
fn morphology_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled(
        PACKAGE,
        &[
            (params(&[]), 2, BorderMode::Transparent),
            (
                params(&[
                    ("linked", ParamValue::Bool(false)),
                    ("width", ParamValue::Int(100)),
                    ("height", ParamValue::Int(7)),
                    ("mode", ParamValue::Choice(0)),
                ]),
                50,
                BorderMode::Transparent,
            ),
            (
                params(&[
                    ("linked", ParamValue::Bool(false)),
                    ("width", ParamValue::Int(4)),
                    ("height", ParamValue::Int(31)),
                ]),
                15,
                BorderMode::Transparent,
            ),
        ],
    )
}

#[test]
fn morphology_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
