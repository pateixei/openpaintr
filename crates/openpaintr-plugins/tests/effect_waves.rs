mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use openpaintr_engine::operations::{ParamBag, ParamValue};

const PACKAGE: &str = "waves";

const PARAMS: &[(&str, &str, Kind)] = &[
    (
        "Pattern",
        "pattern",
        Kind::Choice(&[
            "Linear",
            "Radial",
            "Linear Squeeze",
            "Tangential",
            "Square Rings",
            "Diamond Rings",
            "Crossed",
            "Angular",
            "Spiral",
            "From Edges",
        ]),
    ),
    (
        "Waveform",
        "waveform",
        Kind::Choice(&[
            "Sine",
            "Triangle",
            "Sawtooth",
            "Square",
            "Semicircle",
            "Harmonics",
            "Stepped Sine",
        ]),
    ),
    ("Amplitude", "amplitude", Kind::Float),
    ("Wavelength", "wavelength", Kind::Float),
    ("Lobes", "lobes", Kind::Int),
    ("Damping", "damping", Kind::Float),
    ("Angle", "angle", Kind::Float),
    ("Phase", "phase", Kind::Float),
    ("Center X", "center_x", Kind::Float),
    ("Center Y", "center_y", Kind::Float),
    (
        "Edge Behavior",
        "edge_behavior",
        Kind::Choice(&["Clamp", "Wrap", "Reflect", "Transparent"]),
    ),
    ("Quality", "quality", Kind::Int),
];

// Measured on Linux x86_64 on 2026-12-16 against Paint.NET 5.2 references
// 727-1009. Max tolerances are the measured per-channel maxima; mean
// tolerances are the measured per-channel means rounded up to two decimal places.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 727,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.02],
    },
    Tolerance {
        test: 728,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 729,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 730,
        max: [0, 1, 1, 0],
        mean: [0.00, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 731,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 732,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 733,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 734,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 735,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 736,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.02],
    },
    Tolerance {
        test: 737,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 738,
        max: [1, 0, 1, 0],
        mean: [0.01, 0.00, 0.01, 0.00],
    },
    Tolerance {
        test: 739,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 740,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 741,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 742,
        max: [1, 1, 0, 0],
        mean: [0.01, 0.01, 0.00, 0.00],
    },
    Tolerance {
        test: 743,
        max: [2, 2, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 744,
        max: [2, 3, 3, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 745,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 746,
        max: [2, 2, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 747,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 748,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 749,
        max: [3, 4, 2, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 750,
        max: [1, 2, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 751,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.02],
    },
    Tolerance {
        test: 752,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.02],
    },
    Tolerance {
        test: 753,
        max: [1, 0, 1, 1],
        mean: [0.01, 0.00, 0.01, 0.01],
    },
    Tolerance {
        test: 754,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.02],
    },
    Tolerance {
        test: 755,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.02],
    },
    Tolerance {
        test: 756,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 757,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 758,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.02],
    },
    Tolerance {
        test: 759,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 760,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.02],
    },
    Tolerance {
        test: 761,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 762,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 763,
        max: [3, 3, 2, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 1001,
        max: [1, 1, 1, 1],
        mean: [0.01, 0.01, 0.01, 0.01],
    },
    Tolerance {
        test: 1002,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    Tolerance {
        test: 1004,
        max: [230, 225, 200, 46],
        mean: [5.87, 6.79, 6.29, 1.51],
    },
    Tolerance {
        test: 1005,
        max: [40, 160, 90, 255],
        mean: [4.50, 18.00, 10.13, 11.99],
    },
    Tolerance {
        test: 1006,
        max: [230, 223, 204, 44],
        mean: [4.62, 5.42, 5.06, 1.20],
    },
    Tolerance {
        test: 1007,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 1008,
        max: [1, 1, 1, 0],
        mean: [0.01, 0.01, 0.01, 0.00],
    },
    Tolerance {
        test: 1009,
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
fn waves_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Waves", PARAMS, TOLERANCES)
}

#[test]
fn waves_tiled_matches_one_whole_image_tile() -> io::Result<()> {
    kernel::check_tiled_sources(
        PACKAGE,
        &[
            params(&[]),
            params(&[
                ("pattern", ParamValue::Choice(8)),
                ("lobes", ParamValue::Int(3)),
                ("damping", ParamValue::Float(20.0)),
                ("center_x", ParamValue::Float(0.4)),
                ("waveform", ParamValue::Choice(5)),
                ("quality", ParamValue::Int(2)),
            ]),
            params(&[
                ("pattern", ParamValue::Choice(9)),
                ("amplitude", ParamValue::Float(-30.0)),
                ("edge_behavior", ParamValue::Choice(1)),
            ]),
            params(&[
                ("pattern", ParamValue::Choice(7)),
                ("angle", ParamValue::Float(40.0)),
                ("edge_behavior", ParamValue::Choice(3)),
            ]),
        ],
    )
}

#[test]
fn waves_respects_antialiased_selection() -> io::Result<()> {
    kernel::check_selection(PACKAGE, &params(&[]))
}
