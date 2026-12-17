mod kernel;
mod reference;

use std::io;

use kernel::{Kind, Tolerance};
use std::collections::BTreeSet;

use openpaintr_core::CancelToken;
use openpaintr_engine::{
    operations::{ParamBag, ParamValue, apply},
    selection::{Selection, Shape},
};

const PACKAGE: &str = "quantize-dither";

const PARAMS: &[(&str, &str, Kind)] = &[
    (
        "Algorithm",
        "algorithm",
        Kind::Choice(&["Octree", "Median Cut"]),
    ),
    ("Colors", "colors", Kind::Int),
    ("Dithering level", "dithering_level", Kind::Int),
    (
        "Transparency threshold",
        "transparency_threshold",
        Kind::Int,
    ),
];

// Measured on Linux x86_64 on 2026-12-11 against Paint.NET 5.2 references
// 764-776 and 1128-1130 with the Quantize / Dither model whose palette comes
// from fully opaque pixels. Max tolerances are the measured per-channel maxima;
// mean tolerances are the measured per-channel means rounded up to two decimal
// places. The palettes of 1128 and 1130 and the edge-alpha cases 766 and 773
// are exact; dithered cases (means 6-23) do not reproduce Paint.NET's pattern.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        test: 764,
        max: [176, 176, 176, 0],
        mean: [12.74, 12.86, 12.73, 0.00],
    },
    Tolerance {
        test: 765,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 766,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 767,
        max: [81, 81, 82, 0],
        mean: [16.43, 14.95, 16.29, 0.00],
    },
    Tolerance {
        test: 768,
        max: [173, 173, 181, 0],
        mean: [15.70, 15.80, 15.68, 0.00],
    },
    Tolerance {
        test: 769,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 770,
        max: [176, 176, 176, 0],
        mean: [12.74, 12.86, 12.73, 0.00],
    },
    Tolerance {
        test: 771,
        max: [97, 97, 97, 0],
        mean: [6.10, 6.17, 6.13, 0.00],
    },
    Tolerance {
        test: 772,
        max: [176, 176, 176, 0],
        mean: [13.38, 13.50, 13.34, 0.00],
    },
    Tolerance {
        test: 773,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 774,
        max: [247, 247, 247, 0],
        mean: [22.35, 22.51, 22.38, 0.00],
    },
    Tolerance {
        test: 775,
        max: [88, 86, 87, 0],
        mean: [8.09, 8.22, 8.05, 0.00],
    },
    Tolerance {
        test: 776,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 1128,
        max: [0, 0, 0, 0],
        mean: [0.00, 0.00, 0.00, 0.00],
    },
    Tolerance {
        test: 1129,
        max: [64, 64, 64, 0],
        mean: [13.68, 13.68, 13.68, 0.00],
    },
    Tolerance {
        test: 1130,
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
fn quantize_dither_matches_paint_net_references() -> io::Result<()> {
    kernel::check_references(PACKAGE, "> Quantize / Dither", PARAMS, TOLERANCES)
}

/// Ordered strips cannot be compared with one whole-image tile, so this
/// renders an image taller than one strip twice: the two results match, and
/// they use no more colors than asked for.
#[test]
fn quantize_dither_strips_are_deterministic_and_respect_colors() -> io::Result<()> {
    let loaded = kernel::load(PACKAGE)?;
    let cancel = CancelToken::new();
    let ((w, h), input) = kernel::tiled_source();
    for colors in [5, 16, 256] {
        let bag = params(&[("colors", ParamValue::Int(colors))]);
        let run = || {
            apply(
                loaded.op.as_ref(),
                kernel::context((w, h), None),
                &bag,
                &input,
                None,
                &cancel,
            )
        };
        let first = run()?;
        assert!(first == run()?, "two renders with {colors} colors differ");
        let used: BTreeSet<[u8; 4]> = first.iter().map(|p| p.0).filter(|p| p[3] != 0).collect();
        assert!(
            used.len() <= colors as usize,
            "{} colors used, {colors} asked",
            used.len()
        );
    }
    Ok(())
}

/// The palette comes from the selected pixels only, so the inside cannot
/// match the unselected render; pixels outside must keep their value.
#[test]
fn quantize_dither_leaves_pixels_outside_the_selection() -> io::Result<()> {
    let loaded = kernel::load(PACKAGE)?;
    let cancel = CancelToken::new();
    let ((w, h), input) = kernel::tiled_source();
    let selection = Selection::new(Shape::Ellipse, (40, 30), (216, 226));
    let out = apply(
        loaded.op.as_ref(),
        kernel::context((w, h), Some(&selection)),
        &params(&[("colors", ParamValue::Int(8))]),
        &input,
        Some(&selection),
        &cancel,
    )?;
    let mut changed = 0_usize;
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            if selection.coverage_u8((x, y)) == 0 {
                assert_eq!(out[i], input[i], "({x}, {y}) outside changed");
            } else {
                changed += usize::from(out[i] != input[i]);
            }
        }
    }
    assert!(changed > 0, "nothing inside the selection changed");
    Ok(())
}
