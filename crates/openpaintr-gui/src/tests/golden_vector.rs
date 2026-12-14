//! Golden tests that pin, byte for byte, the vector rasterization that
//! architecture plan item 2.4 rewrites: every shape, freeform paths, lines with
//! dashes and caps, and lasso selections, in both antialiasing modes.
//!
//! They check what the rasterizer's consumers produce, so they don't depend on
//! how coverage is stored. Drawing an opaque color over a transparent layer
//! makes the output alpha equal the coverage.

use eframe::egui::{Vec2, vec2};

use super::{
    super::{
        selection::{Selection, Shape},
        tolerance::FillPattern,
        vector_tools::{CurveKind, DashPreset, LineCapStyle},
    },
    *,
};

const CANVAS: (u32, u32) = (61, 47);
const AA_MODES: [AaMode; 2] = [AaMode::Analytical, AaMode::Ssaa4x4];
const OUTLINE: Pixel = Pixel([210, 40, 30, 255]);
const FILL: Pixel = Pixel([20, 90, 230, 255]);

/// 64-bit FNV-1a.
#[derive(Clone, Copy)]
struct Hash(u64);

impl Hash {
    const EMPTY: Self = Self(0xcbf2_9ce4_8422_2325);

    fn bytes(&mut self, bytes: impl IntoIterator<Item = u8>) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }

    fn pixels(&mut self, pixels: &[Pixel]) {
        self.bytes(pixels.iter().flat_map(|pixel| pixel.0));
    }
}

#[track_caller]
fn check(actual: &[(String, Hash)], expected: &[(&str, u64)]) {
    let matches = actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|((name, hash), (key, value))| name == key && hash.0 == *value);
    let table: String = actual
        .iter()
        .map(|(name, hash)| format!("    (\"{name}\", {:#018x}),\n", hash.0))
        .collect();
    assert!(matches, "output changed; actual:\n{table}");
}

fn transparent() -> Vec<Pixel> {
    vec![Pixel::default(); (CANVAS.0 * CANVAS.1) as usize]
}

/// A translucent, non-uniform layer, to pin blending too.
fn painted() -> Vec<Pixel> {
    (0..CANVAS.0 * CANVAS.1)
        .map(|i| Pixel(i.wrapping_mul(2_654_435_761).rotate_left(7).to_le_bytes()))
        .collect()
}

fn mask() -> Selection {
    Selection::new_with_aa(Shape::Ellipse, (4, 3), (50, 40), AaMode::Ssaa4x4)
}

/// Two corners and a rotation in degrees.
type Placement = ((f32, f32), (f32, f32), f64);

/// Bounds and rotation: inside, rotated, across the edges, outside, tiny, and
/// larger than the canvas.
const PLACEMENTS: [Placement; 7] = [
    ((6.0, 5.0), (52.0, 41.0), 0.0),
    ((10.5, 8.25), (47.75, 33.5), 33.0),
    ((-14.0, -9.0), (30.0, 25.0), 0.0),
    ((40.0, 30.0), (80.0, 62.0), -20.0),
    ((100.0, 100.0), (140.0, 130.0), 0.0),
    ((20.2, 20.2), (21.4, 21.1), 0.0),
    ((-40.0, -30.0), (110.0, 90.0), 12.0),
];

/// A self-intersecting path that leaves the canvas.
fn freeform() -> Vec<Vec2> {
    (0..48)
        .map(|step| {
            let angle = step as f32 * 0.9;
            let radius = 4.0 + step as f32 * 0.8;
            vec2(28.0 + radius * angle.cos(), 22.0 + radius * angle.sin())
        })
        .collect()
}

fn render_shape(session: &ShapeSession, aa_mode: AaMode, hash: &mut Hash) {
    hash.pixels(&session.render_preview(&transparent(), CANVAS, None, aa_mode));
    hash.pixels(&session.render_preview(&painted(), CANVAS, Some(&mask()), aa_mode));
}

#[test]
fn every_shape_rasterizes_identically() {
    let mut results = Vec::new();
    for aa_mode in AA_MODES {
        for kind in ShapeKind::ALL {
            let mut hash = Hash::EMPTY;
            for fill_mode in ShapeFillMode::ALL {
                for thickness in [1, 7] {
                    let params = ShapeParams {
                        kind,
                        fill_mode,
                        thickness,
                        corner_radius: 8.0,
                        pattern: FillPattern::Solid,
                        blend: StrokeBlend::Normal,
                    };
                    if kind == ShapeKind::Freeform {
                        let points = freeform();
                        for count in [1, 2, 3, points.len()] {
                            let mut session =
                                ShapeSession::new(points[0], points[0], OUTLINE, FILL, params);
                            session.freeform_pts = points[..count].to_vec();
                            render_shape(&session, aa_mode, &mut hash);
                            session.nudge(-31.5, 12.25);
                            render_shape(&session, aa_mode, &mut hash);
                        }
                        continue;
                    }
                    for ((x0, y0), (x1, y1), degrees) in PLACEMENTS {
                        let mut session =
                            ShapeSession::new(vec2(x0, y0), vec2(x1, y1), OUTLINE, FILL, params);
                        session.affine.degrees = degrees;
                        render_shape(&session, aa_mode, &mut hash);
                    }
                }
            }
            results.push((format!("{aa_mode:?}/{kind:?}"), hash));
        }
        // Patterns sample by pixel position, and Overwrite replaces alpha.
        let mut hash = Hash::EMPTY;
        for pattern in FillPattern::ALL {
            for blend in StrokeBlend::ALL {
                let session = ShapeSession::new(
                    vec2(3.0, 2.0),
                    vec2(55.0, 44.0),
                    Pixel([210, 40, 30, 130]),
                    Pixel([20, 90, 230, 60]),
                    ShapeParams {
                        kind: ShapeKind::Ellipse,
                        fill_mode: ShapeFillMode::Both,
                        thickness: 5,
                        corner_radius: 0.0,
                        pattern,
                        blend,
                    },
                );
                render_shape(&session, aa_mode, &mut hash);
            }
        }
        results.push((format!("{aa_mode:?}/patterns"), hash));
    }
    check(&results, SHAPE_GOLDEN);
}

#[test]
fn lines_with_every_dash_and_cap_rasterize_identically() {
    let curves = [
        [(5.0, 6.0), (20.0, 40.0), (38.0, -4.0), (56.0, 38.0)],
        [(-20.0, 23.0), (10.0, 23.0), (40.0, 23.0), (90.0, 23.0)],
        [(30.0, 24.0), (75.0, 60.0), (-15.0, 60.0), (30.0, 24.0)],
        [(12.0, 12.0), (12.0, 12.0), (12.0, 12.0), (12.0, 12.0)],
        [(200.0, 5.0), (220.0, 9.0), (240.0, 15.0), (260.0, 20.0)],
    ];
    let mut results = Vec::new();
    for aa_mode in AA_MODES {
        for dash in DashPreset::ALL {
            let mut hash = Hash::EMPTY;
            for kind in CurveKind::ALL {
                for start_cap in LineCapStyle::ALL {
                    for end_cap in LineCapStyle::ALL {
                        for thickness in [1, 3, 11] {
                            for points in curves {
                                let mut session = LineCurveSession::new(
                                    Vec2::ZERO,
                                    Vec2::ZERO,
                                    OUTLINE,
                                    LineCurveParams {
                                        kind,
                                        thickness,
                                        dash,
                                        start_cap,
                                        end_cap,
                                        blend: StrokeBlend::Normal,
                                    },
                                );
                                session.points = points.map(|(x, y)| vec2(x, y));
                                hash.pixels(&session.render_preview(
                                    &transparent(),
                                    CANVAS,
                                    None,
                                    aa_mode,
                                ));
                            }
                        }
                    }
                }
            }
            results.push((format!("{aa_mode:?}/{dash:?}"), hash));
        }
    }
    check(&results, LINE_GOLDEN);
}

#[test]
fn lasso_selections_are_identical() -> io::Result<()> {
    let paths: [&[(u32, u32)]; 6] = [
        &[(5, 5), (50, 9), (30, 40)],
        // Self-intersecting.
        &[(4, 4), (55, 40), (55, 4), (4, 40)],
        &[(0, 0), (60, 0), (60, 46), (0, 46)],
        // Partly and wholly outside the canvas.
        &[(30, 20), (200, 25), (35, 180)],
        &[(100, 100), (120, 100), (110, 130)],
        &[(10, 10), (11, 10), (10, 11)],
    ];
    let mut results = Vec::new();
    for aa_mode in AA_MODES {
        let mut hash = Hash::EMPTY;
        for path in paths {
            let selection = Selection::lasso_with_aa(CANVAS, path, aa_mode)?;
            hash.bytes((0..CANVAS.1).flat_map(|y| {
                let selection = &selection;
                (0..CANVAS.0).map(move |x| selection.coverage_u8((x, y)))
            }));
            let bounds = selection.bounds(CANVAS).unwrap_or(((99, 99), (99, 99)));
            hash.bytes([bounds.0.0, bounds.0.1, bounds.1.0, bounds.1.1].map(|v| v as u8));
        }
        results.push((format!("{aa_mode:?}/lasso"), hash));
    }
    check(&results, LASSO_GOLDEN);
    Ok(())
}

// Updated for owner-approved Lote 9 Option B shape AA improvements:
// 0.05px curve tolerance, single-pass geometric ShapeFillMode::Both
// compositing (eliminating thin-stroke fill bleed), JOIN_MITER on polygonal
// shapes, and closed Catmull-Rom smoothing for Freeform.
const SHAPE_GOLDEN: &[(&str, u64)] = &[
    // Updated for owner-approved Lote 9 Option B shape rasterization:
    // 0.05px curve flattening, single-pass fill+outline union compositing
    // with sparse 4x analytical subpixel refinement and Overwrite blend support,
    // and centripetal Catmull-Rom smoothing for Freeform.
    ("Analytical/Rectangle", 0x3253_0125_3147_4049),
    ("Analytical/RoundedRect", 0x79fa_f909_beb6_4afb),
    ("Analytical/Ellipse", 0x340e_09a0_8818_c151),
    ("Analytical/Diamond", 0xadfb_55b0_ffc6_130d),
    ("Analytical/Trapezoid", 0x1816_b14b_dd1f_1955),
    ("Analytical/Parallelogram", 0x4e61_261f_fd5e_70b6),
    ("Analytical/Triangle", 0xc3b1_9166_2f43_ab6c),
    ("Analytical/RightTriangle", 0xb976_6f62_6026_e860),
    ("Analytical/Pentagon", 0x1f93_4f6f_9d2f_e030),
    ("Analytical/Hexagon", 0xd921_290c_92fb_4704),
    ("Analytical/Star4", 0x4330_9567_f651_373e),
    ("Analytical/Star5", 0x4e3b_2f5b_695c_5f69),
    ("Analytical/Star6", 0x9299_6c7a_03fa_67c6),
    ("Analytical/ArrowRight", 0x70ad_ff1b_8c5d_4805),
    ("Analytical/ArrowLeft", 0xc208_c26d_16f0_4e6c),
    ("Analytical/ArrowUp", 0xcf42_7bf4_8284_0c00),
    ("Analytical/ArrowDown", 0xfa38_f334_780b_0fae),
    ("Analytical/DoubleArrow", 0x1277_48e4_66c7_b342),
    ("Analytical/Chevron", 0xb754_a0c4_0f61_1218),
    ("Analytical/CurvedArrow", 0x08d5_77be_f92b_4314),
    ("Analytical/BentArrow", 0xcc38_23e3_d157_9587),
    ("Analytical/UTurnArrow", 0x0b8f_4e19_6e19_f0ef),
    ("Analytical/PointingHand", 0x62a0_c31a_edac_0ee9),
    ("Analytical/PointerCursor", 0x6ca1_46cc_97eb_ffc0),
    ("Analytical/LocationPin", 0xe5e4_3ce9_45eb_407a),
    ("Analytical/Target", 0x7d07_185f_6dcc_16af),
    ("Analytical/Heart", 0x8a16_2985_48f9_cc92),
    ("Analytical/Lightning", 0x237d_d255_fc58_f740),
    ("Analytical/Cross", 0xbe6a_59e8_86d5_46df),
    ("Analytical/Checkmark", 0x5fa0_b1b9_2e69_8486),
    ("Analytical/XMark", 0x3da5_3a89_e94c_4ee6),
    ("Analytical/Prohibition", 0x1de6_a6ee_10d8_6057),
    ("Analytical/Warning", 0xb516_c316_32ef_88dd),
    ("Analytical/CalloutRect", 0xc54d_55d0_5683_148b),
    ("Analytical/CalloutOval", 0x29cb_045d_b51a_04de),
    ("Analytical/ThoughtCallout", 0x0bab_9f49_e9c4_9fe0),
    ("Analytical/Starburst", 0x5a9d_5199_e8c5_d57d),
    ("Analytical/CurlyBrace", 0x3bfe_2eb4_3525_1808),
    ("Analytical/Freeform", 0x1815_3ab7_7c3b_e604),
    ("Analytical/patterns", 0x295f_b398_8af1_9e8f),
    ("Ssaa4x4/Rectangle", 0x1af3_6895_426d_8349),
    ("Ssaa4x4/RoundedRect", 0x0f00_79b4_902a_2928),
    ("Ssaa4x4/Ellipse", 0x8327_df14_9dcb_bb41),
    ("Ssaa4x4/Diamond", 0xae82_e9af_a589_aa09),
    ("Ssaa4x4/Trapezoid", 0x0e12_8ca7_5231_9375),
    ("Ssaa4x4/Parallelogram", 0x3836_4df5_98a1_db75),
    ("Ssaa4x4/Triangle", 0x44d1_beea_db18_5234),
    ("Ssaa4x4/RightTriangle", 0x50dd_8eb3_89fc_a499),
    ("Ssaa4x4/Pentagon", 0xfa6d_4a80_c278_b475),
    ("Ssaa4x4/Hexagon", 0x27a0_4b32_5f36_c0cc),
    ("Ssaa4x4/Star4", 0x1d7a_69d4_5985_397b),
    ("Ssaa4x4/Star5", 0x339d_d516_037f_c276),
    ("Ssaa4x4/Star6", 0xed43_70fc_669e_b409),
    ("Ssaa4x4/ArrowRight", 0xde8a_8b7d_91f4_05e6),
    ("Ssaa4x4/ArrowLeft", 0x13a0_9c9c_7793_a9f7),
    ("Ssaa4x4/ArrowUp", 0x64aa_7287_aa83_23c9),
    ("Ssaa4x4/ArrowDown", 0xf033_45b8_e6c5_2926),
    ("Ssaa4x4/DoubleArrow", 0x1404_1376_2116_a7ca),
    ("Ssaa4x4/Chevron", 0x9aec_fede_e55d_6c84),
    ("Ssaa4x4/CurvedArrow", 0xecc2_908b_5518_1c5b),
    ("Ssaa4x4/BentArrow", 0x7ff1_ce64_7ef5_3144),
    ("Ssaa4x4/UTurnArrow", 0x8726_f35a_353f_6835),
    ("Ssaa4x4/PointingHand", 0x696a_8dad_375c_aafe),
    ("Ssaa4x4/PointerCursor", 0x2f1a_3d99_38c4_df84),
    ("Ssaa4x4/LocationPin", 0x591c_a61e_ade9_830c),
    ("Ssaa4x4/Target", 0x94d3_9a53_4c50_2bbc),
    ("Ssaa4x4/Heart", 0xbad5_2016_f0a6_dc93),
    ("Ssaa4x4/Lightning", 0x72e4_d7b2_9822_ce1f),
    ("Ssaa4x4/Cross", 0x51d5_4b36_5465_6ed5),
    ("Ssaa4x4/Checkmark", 0xed8c_77a9_4184_0f0c),
    ("Ssaa4x4/XMark", 0xf933_a1ab_c981_3f7b),
    ("Ssaa4x4/Prohibition", 0x522c_0034_afd7_5e0e),
    ("Ssaa4x4/Warning", 0x059a_b13a_4164_12cc),
    ("Ssaa4x4/CalloutRect", 0xa3f0_a4b1_3d6b_1b6e),
    ("Ssaa4x4/CalloutOval", 0x2891_c548_a9c0_d871),
    ("Ssaa4x4/ThoughtCallout", 0xc173_965a_529c_0e26),
    ("Ssaa4x4/Starburst", 0x1bde_20ff_3f44_93aa),
    ("Ssaa4x4/CurlyBrace", 0x938f_0dc3_5040_c582),
    ("Ssaa4x4/Freeform", 0xfb4c_eade_27b3_2b12),
    ("Ssaa4x4/patterns", 0xee1e_7808_7169_f95a),
];

const LINE_GOLDEN: &[(&str, u64)] = &[
    // Analytical hashes updated for owner-approved 0.05px curve flattening tolerance.
    ("Analytical/Solid", 0x89ac_421e_3e9f_ce3e),
    ("Analytical/Dash", 0x58b7_0c36_b15c_dc5f),
    ("Analytical/Dot", 0xaff8_66be_e777_c5e4),
    ("Analytical/DashDot", 0x7f78_90d4_794a_a58a),
    ("Analytical/DashDotDot", 0x1a93_fa02_e14e_8fa9),
    // Ssaa4x4 hashes updated for 1x arrow-cap geometry scaling before 4x SSAA rasterization.
    ("Ssaa4x4/Solid", 0x6923b91d62adc105),
    ("Ssaa4x4/Dash", 0x8d3bd82162353488),
    ("Ssaa4x4/Dot", 0xaef323d3b132eb35),
    ("Ssaa4x4/DashDot", 0x5b96230603aa9f0c),
    ("Ssaa4x4/DashDotDot", 0x6a26220dedb1e965),
];

const LASSO_GOLDEN: &[(&str, u64)] = &[
    ("Analytical/lasso", 0x503e7c07bb43f213),
    ("Ssaa4x4/lasso", 0x0b7f919632a0481b),
];
