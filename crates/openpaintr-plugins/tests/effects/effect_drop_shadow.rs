use crate::reference;

use std::io;

use openpaintr_core::{CancelToken, Pixel, math};
use openpaintr_engine::{
    operations::{OperationContext, Origin, ParamBag, ParamValue, Registry, apply},
    selection::{Selection, Shape},
};
use openpaintr_plugins::load_package;

fn context(size: (u32, u32), selection: Option<&Selection>, seed: u64) -> OperationContext {
    OperationContext {
        size,
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel([0, 0, 0, 255]),
        secondary: Pixel([255, 255, 255, 255]),
        selection_bounds: selection.and_then(|sel| sel.bounds(size)),
        seed,
    }
}

fn parse_hex_color(text: &str) -> Option<[u8; 4]> {
    let hex = text.trim().strip_prefix('#')?;
    let channels = match hex.len() {
        6 => 3,
        8 => 4,
        _ => return None,
    };
    let mut rgba = [0, 0, 0, 255];
    for (idx, slot) in rgba.iter_mut().take(channels).enumerate() {
        *slot = u8::from_str_radix(hex.get(idx * 2..idx * 2 + 2)?, 16).ok()?;
    }
    Some(rgba)
}

fn map_params(case: &reference::Case) -> ParamBag {
    let mut params = ParamBag::new();
    for (key, value) in &case.parameters {
        match key.as_str() {
            "Shadow Radius" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Shadow Radius {value:?}: {err}", case.test)
                });
                params.set(String::from("shadow_radius"), ParamValue::Float(parsed));
            }
            "Distance" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Distance {value:?}: {err}", case.test)
                });
                params.set(String::from("distance"), ParamValue::Float(parsed));
            }
            "Angle" => {
                let parsed: f32 = value
                    .parse()
                    .unwrap_or_else(|err| panic!("test {}: bad Angle {value:?}: {err}", case.test));
                params.set(String::from("angle"), ParamValue::Float(parsed));
            }
            "Opacity" => {
                let parsed: f32 = value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad Opacity {value:?}: {err}", case.test)
                });
                params.set(String::from("opacity"), ParamValue::Float(parsed));
            }
            "Color" => {
                let parsed = parse_hex_color(value)
                    .unwrap_or_else(|| panic!("test {}: bad Color {value:?}", case.test));
                params.set(String::from("color"), ParamValue::Rgba(parsed));
            }
            "Only draw shadow" => {
                let parsed = match value.trim() {
                    "checked" | "true" => true,
                    "unchecked" | "false" => false,
                    other => panic!("test {}: bad Only draw shadow {other:?}", case.test),
                };
                params.set(String::from("only_shadow"), ParamValue::Bool(parsed));
            }
            other => panic!("test {}: unexpected parameter {other:?}", case.test),
        }
    }
    params
}

struct CaseTolerance {
    test: u32,
    max: [u8; 4],
    mean: [f64; 4],
}

// Measured on Linux x86_64 on 2026-12-10, with the fitted Paint.NET 5.2
// Drop Shadow model (Paint.NET Gaussian Blur Quality 3 on input alpha with
// Transparent border, bilinear offset (d * cos theta, -d * sin theta),
// source-over-shadow compositing in linear-light premultiplied alpha).
// Max tolerances are the measured per-channel maxima; mean tolerances are the
// measured per-channel means rounded up to two decimal places.
//
// Tests 797–800 (fourth collection, measured 2026-12-10) cover Only draw
// shadow, a blue shadow, the largest radius and distance, and another opacity
// and angle.
//
// Target: max <= 2 and mean <= 0.50 per channel.
// Cases missing the target: none (0 of 10).
const TOLERANCES: &[CaseTolerance] = &[
    CaseTolerance {
        test: 120,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 121,
        max: [0, 1, 1, 1],
        mean: [0.00, 0.01, 0.01, 0.01],
    },
    CaseTolerance {
        test: 122,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 123,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 124,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 125,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 797,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 798,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
    CaseTolerance {
        test: 799,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.08],
    },
    CaseTolerance {
        test: 800,
        max: [0, 0, 0, 1],
        mean: [0.00, 0.00, 0.00, 0.01],
    },
];

#[test]
fn drop_shadow_matches_paint_net_references() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("drop-shadow");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.drop-shadow/drop-shadow")
        .expect("drop-shadow operation registered");

    let cancel = CancelToken::new();
    let mut tested = 0_usize;

    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with("Drop Shadow"))
    {
        let params = map_params(&case);

        let (size, input_pixels) = reference::input(&case);
        let (exp_size, expected_pixels) = reference::expected(&case);
        assert_eq!(size, exp_size, "test {} size mismatch", case.test);

        let actual = apply(
            op.as_ref(),
            context(size, None, 0),
            &params,
            &input_pixels,
            None,
            &cancel,
        )?;
        let diff = reference::fidelity(&actual, &expected_pixels);
        println!(
            "case {:3} | {:46} | max=[{:3}, {:3}, {:3}, {:3}] | mean=[{:.4}, {:.4}, {:.4}, {:.4}]",
            case.test,
            case.output,
            diff.max[0],
            diff.max[1],
            diff.max[2],
            diff.max[3],
            diff.mean[0],
            diff.mean[1],
            diff.mean[2],
            diff.mean[3],
        );

        let tol = TOLERANCES
            .iter()
            .find(|t| t.test == case.test)
            .unwrap_or_else(|| panic!("missing tolerance entry for test {}", case.test));
        for c in 0..4 {
            assert!(
                diff.max[c] <= tol.max[c],
                "test {} ({}) channel {c} max {} exceeds tolerance {}",
                case.test,
                case.output,
                diff.max[c],
                tol.max[c]
            );
            assert!(
                diff.mean[c] <= tol.mean[c],
                "test {} ({}) channel {c} mean {:.6} exceeds tolerance {:.2}",
                case.test,
                case.output,
                diff.mean[c],
                tol.mean[c]
            );
        }
        tested += 1;
    }

    assert_eq!(tested, TOLERANCES.len());
    assert_eq!(tested, 10);
    Ok(())
}

fn srgb_to_linear_table() -> [f64; 256] {
    let mut table = [0.0_f64; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let c = (i as f64) / 255.0;
        *slot = if c <= 0.04045 {
            c / 12.92
        } else {
            math::powf((c + 0.055) / 1.055, 2.4)
        };
    }
    table
}

fn linear_to_srgb_u8(linear: f64) -> u8 {
    let l = linear.clamp(0.0, 1.0);
    let c = if l <= 0.0031308 {
        12.92 * l
    } else {
        1.055 * math::powf(l, 1.0 / 2.4) - 0.055
    };
    (c * 255.0).clamp(0.0, 255.0).round() as u8
}

fn half_width(radius: f64) -> u32 {
    if radius <= 0.0 {
        return 0;
    }
    let ceil_r = radius.ceil() as u32;
    if ceil_r.is_multiple_of(2) {
        ceil_r - 1
    } else {
        ceil_r
    }
}

fn gaussian_kernel(radius: f64) -> Vec<f64> {
    let h = half_width(radius) as i32;
    if h == 0 {
        return vec![1.0];
    }
    let sigma = radius / 3.0;
    let two_sigma_sq = 2.0 * sigma * sigma;
    let mut weights = Vec::with_capacity((2 * h + 1) as usize);
    let mut sum = 0.0;
    for i in -h..=h {
        let d = f64::from(i);
        let w = math::exp(-(d * d) / two_sigma_sq);
        weights.push(w);
        sum += w;
    }
    for w in &mut weights {
        *w /= sum;
    }
    weights
}

#[allow(clippy::too_many_arguments)]
fn drop_shadow_reference(
    size: (u32, u32),
    pixels: &[Pixel],
    shadow_radius: f32,
    distance: f32,
    angle: f32,
    opacity: f32,
    color: [u8; 4],
    only_shadow: bool,
) -> Vec<Pixel> {
    let w = size.0 as i64;
    let h = size.1 as i64;
    let rad = f64::from(shadow_radius.clamp(0.0, 100.0));
    let dist = f64::from(distance.clamp(0.0, 100.0));
    let ang = f64::from(angle.clamp(-180.0, 180.0));
    let opac = f64::from(opacity.clamp(0.0, 1.0));
    let alpha_scale = opac * (f64::from(color[3]) / 255.0);

    if alpha_scale <= 0.0 {
        return if only_shadow {
            vec![Pixel([0, 0, 0, 0]); pixels.len()]
        } else {
            pixels.to_vec()
        };
    }

    let (sin_t, cos_t) = math::sin_cos(ang * std::f64::consts::PI / 180.0);
    let dx = dist * cos_t;
    let dy = -dist * sin_t;

    let pad = if dist > 0.0 {
        dist.ceil() as i64 + 1
    } else {
        0
    };
    let bx_min = -pad;
    let bx_max = w - 1 + pad;
    let by_min = -pad;
    let by_max = h - 1 + pad;
    let bw = (bx_max - bx_min + 1) as usize;
    let bh = (by_max - by_min + 1) as usize;

    let src_alpha = |sx: i64, sy: i64| -> f64 {
        if sx >= 0 && sx < w && sy >= 0 && sy < h {
            f64::from(pixels[(sy * w + sx) as usize].0[3]) / 255.0
        } else {
            0.0
        }
    };

    let blurred = if rad <= 0.0 {
        let mut grid = Vec::with_capacity(bw * bh);
        for by in by_min..=by_max {
            for bx in bx_min..=bx_max {
                grid.push(src_alpha(bx, by));
            }
        }
        grid
    } else {
        let hw = i64::from(half_width(rad));
        let dec = rad >= 7.0;
        let weights = gaussian_kernel(rad);
        let (ev_x_min, ev_x_max) = if dec {
            (bx_min & !1, (bx_max + 1) & !1)
        } else {
            (bx_min, bx_max)
        };
        let (ev_y_min, ev_y_max) = if dec {
            (by_min & !1, (by_max + 1) & !1)
        } else {
            (by_min, by_max)
        };

        let hy_min = ev_y_min - hw;
        let hy_max = ev_y_max + hw;
        let num_h_rows = (hy_max - hy_min + 1) as usize;
        let mut horiz = vec![0.0_f64; num_h_rows * bw];

        for (row_idx, sy) in (hy_min..=hy_max).enumerate() {
            let h_row = &mut horiz[row_idx * bw..(row_idx + 1) * bw];
            if dec {
                let mut ev = vec![0.0_f64; ((ev_x_max - ev_x_min) / 2 + 1) as usize];
                for (slot, doc_x) in ev.iter_mut().zip((ev_x_min..=ev_x_max).step_by(2)) {
                    let mut acc = 0.0;
                    for (k, &wt) in weights.iter().enumerate() {
                        acc += src_alpha(doc_x + k as i64 - hw, sy) * wt;
                    }
                    *slot = acc;
                }
                for (i, bx) in (bx_min..=bx_max).enumerate() {
                    h_row[i] = if (bx & 1) == 0 {
                        ev[((bx - ev_x_min) >> 1) as usize]
                    } else {
                        0.5 * (ev[((bx - 1 - ev_x_min) >> 1) as usize]
                            + ev[((bx + 1 - ev_x_min) >> 1) as usize])
                    };
                }
            } else {
                for (i, bx) in (bx_min..=bx_max).enumerate() {
                    let mut acc = 0.0;
                    for (k, &wt) in weights.iter().enumerate() {
                        acc += src_alpha(bx + k as i64 - hw, sy) * wt;
                    }
                    h_row[i] = acc;
                }
            }
        }

        let mut grid = vec![0.0_f64; bw * bh];
        if dec {
            let mut ev_rows = vec![0.0_f64; ((ev_y_max - ev_y_min) / 2 + 1) as usize * bw];
            for (ev_idx, doc_y) in (ev_y_min..=ev_y_max).step_by(2).enumerate() {
                let row_start = (doc_y - hw - hy_min) as usize;
                let dst_row = &mut ev_rows[ev_idx * bw..(ev_idx + 1) * bw];
                for (k, &wt) in weights.iter().enumerate() {
                    let src_row = &horiz[(row_start + k) * bw..(row_start + k + 1) * bw];
                    for (d, &s) in dst_row.iter_mut().zip(src_row.iter()) {
                        *d += s * wt;
                    }
                }
            }
            for (i, by) in (by_min..=by_max).enumerate() {
                let dst_row = &mut grid[i * bw..(i + 1) * bw];
                if (by & 1) == 0 {
                    let idx = ((by - ev_y_min) >> 1) as usize;
                    dst_row.copy_from_slice(&ev_rows[idx * bw..(idx + 1) * bw]);
                } else {
                    let lo = ((by - 1 - ev_y_min) >> 1) as usize;
                    let hi = ((by + 1 - ev_y_min) >> 1) as usize;
                    for ix in 0..bw {
                        dst_row[ix] = 0.5 * (ev_rows[lo * bw + ix] + ev_rows[hi * bw + ix]);
                    }
                }
            }
        } else {
            for (i, by) in (by_min..=by_max).enumerate() {
                let row_start = (by - hw - hy_min) as usize;
                let dst_row = &mut grid[i * bw..(i + 1) * bw];
                for (k, &wt) in weights.iter().enumerate() {
                    let src_row = &horiz[(row_start + k) * bw..(row_start + k + 1) * bw];
                    for (d, &s) in dst_row.iter_mut().zip(src_row.iter()) {
                        *d += s * wt;
                    }
                }
            }
        }
        grid
    };

    let lut = srgb_to_linear_table();
    let sc = [
        lut[usize::from(color[0])],
        lut[usize::from(color[1])],
        lut[usize::from(color[2])],
    ];
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..h {
        let sy = y as f64 - dy;
        let iy = sy.floor() as i64;
        let fy = sy - iy as f64;
        let ry = (iy - by_min) as usize;
        for x in 0..w {
            let sh = if dist == 0.0 {
                blurred[((y - by_min) as usize) * bw + ((x - bx_min) as usize)]
            } else {
                let sx = x as f64 - dx;
                let ix = sx.floor() as i64;
                let fx = sx - ix as f64;
                let rx = (ix - bx_min) as usize;
                blurred[ry * bw + rx] * (1.0 - fx) * (1.0 - fy)
                    + blurred[ry * bw + rx + 1] * fx * (1.0 - fy)
                    + blurred[(ry + 1) * bw + rx] * (1.0 - fx) * fy
                    + blurred[(ry + 1) * bw + rx + 1] * fx * fy
            };
            let sa = (sh * alpha_scale).clamp(0.0, 1.0);
            if only_shadow {
                let out_a = (sa * 255.0).round() as u8;
                out.push(if out_a == 0 {
                    Pixel([0, 0, 0, 0])
                } else {
                    Pixel([color[0], color[1], color[2], out_a])
                });
            } else {
                let px = pixels[(y * w + x) as usize];
                let af = f64::from(px.0[3]) / 255.0;
                let out_a = (af + sa * (1.0 - af)).clamp(0.0, 1.0);
                let out_a_u8 = (out_a * 255.0).round() as u8;
                if out_a > 1e-12 {
                    let sh_c = sa * (1.0 - af);
                    let ro =
                        linear_to_srgb_u8((lut[usize::from(px.0[0])] * af + sc[0] * sh_c) / out_a);
                    let go =
                        linear_to_srgb_u8((lut[usize::from(px.0[1])] * af + sc[1] * sh_c) / out_a);
                    let bo =
                        linear_to_srgb_u8((lut[usize::from(px.0[2])] * af + sc[2] * sh_c) / out_a);
                    out.push(Pixel([ro, go, bo, out_a_u8]));
                } else {
                    out.push(Pixel([0, 0, 0, 0]));
                }
            }
        }
    }
    out
}

#[test]
fn drop_shadow_tiled_matches_whole_image_reference() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("drop-shadow");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.drop-shadow/drop-shadow")
        .expect("drop-shadow operation registered");

    let obj_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "object.png")
        .expect("object.png case");
    let ((src_w, src_h), src_pixels) = reference::input(&obj_case);

    // Tile object.png out to 600 x 300 so operations::apply splits across 3 x 2 256px tiles,
    // with objects and shadows straddling x=256, x=512, and y=256 tile boundaries.
    let (w, h) = (600_u32, 300_u32);
    let mut tiled_input = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let sy = (y % src_h) as usize;
        for x in 0..w {
            let sx = (x % src_w) as usize;
            tiled_input.push(src_pixels[sy * (src_w as usize) + sx]);
        }
    }

    let cancel = CancelToken::new();
    for (shadow_radius, distance, angle, opacity, color, only_shadow) in [
        (
            100.0_f32,
            100.0_f32,
            30.0_f32,
            0.9_f32,
            [10, 40, 90, 255],
            false,
        ),
        (
            10.0_f32,
            10.0_f32,
            -45.0_f32,
            0.75_f32,
            [0, 0, 0, 255],
            false,
        ),
        (
            0.0_f32,
            10.0_f32,
            -45.0_f32,
            0.75_f32,
            [0, 0, 0, 255],
            false,
        ),
        (5.0_f32, 25.0_f32, 90.0_f32, 0.80_f32, [0, 0, 0, 255], false),
        (
            12.0_f32,
            15.0_f32,
            135.0_f32,
            0.60_f32,
            [32, 80, 200, 180],
            true,
        ),
        (
            8.0_f32,
            12.0_f32,
            20.0_f32,
            0.50_f32,
            [220, 40, 30, 200],
            false,
        ),
        (10.0_f32, 0.0_f32, 0.0_f32, 0.75_f32, [0, 0, 0, 255], false),
        (
            10.0_f32,
            10.0_f32,
            -45.0_f32,
            0.0_f32,
            [0, 0, 0, 255],
            false,
        ),
        (10.0_f32, 10.0_f32, -45.0_f32, 0.0_f32, [0, 0, 0, 255], true),
    ] {
        let mut params = ParamBag::new();
        params.set(
            String::from("shadow_radius"),
            ParamValue::Float(shadow_radius),
        );
        params.set(String::from("distance"), ParamValue::Float(distance));
        params.set(String::from("angle"), ParamValue::Float(angle));
        params.set(String::from("opacity"), ParamValue::Float(opacity));
        params.set(String::from("color"), ParamValue::Rgba(color));
        params.set(String::from("only_shadow"), ParamValue::Bool(only_shadow));

        let actual = apply(
            op.as_ref(),
            context((w, h), None, 0),
            &params,
            &tiled_input,
            None,
            &cancel,
        )?;
        let expected = drop_shadow_reference(
            (w, h),
            &tiled_input,
            shadow_radius,
            distance,
            angle,
            opacity,
            color,
            only_shadow,
        );
        assert_eq!(
            actual, expected,
            "tiled output differed from whole-image reference for r={shadow_radius}, d={distance}, ang={angle}, op={opacity}, col={color:?}, only={only_shadow}"
        );
    }
    Ok(())
}

#[test]
fn drop_shadow_respects_antialiased_selection() -> io::Result<()> {
    let (_dir, path) = reference::effect_package("drop-shadow");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let op = registry
        .get("org.openpaintr.effects.drop-shadow/drop-shadow")
        .expect("drop-shadow operation registered");

    let obj_case = reference::cases()
        .into_iter()
        .find(|case| case.input == "object.png")
        .expect("object.png case");
    let (size, input_pixels) = reference::input(&obj_case);

    // Ellipse covering part of the object and its bottom-right drop shadow.
    let selection = Selection::new(Shape::Ellipse, (70, 60), (170, 145));
    let mut outside_count = 0_usize;
    let mut partial_count = 0_usize;
    let mut inside_count = 0_usize;
    for y in 0..size.1 {
        for x in 0..size.0 {
            match selection.coverage_u8((x, y)) {
                0 => outside_count += 1,
                255 => inside_count += 1,
                _ => partial_count += 1,
            }
        }
    }
    assert!(outside_count > 0 && partial_count > 0 && inside_count > 0);

    let mut params = ParamBag::new();
    params.set(String::from("shadow_radius"), ParamValue::Float(10.0));
    params.set(String::from("distance"), ParamValue::Float(10.0));
    params.set(String::from("angle"), ParamValue::Float(-45.0));
    params.set(String::from("opacity"), ParamValue::Float(0.75));
    params.set(String::from("color"), ParamValue::Rgba([0, 0, 0, 255]));
    params.set(String::from("only_shadow"), ParamValue::Bool(false));

    let cancel = CancelToken::new();
    let full = apply(
        op.as_ref(),
        context(size, None, 0),
        &params,
        &input_pixels,
        None,
        &cancel,
    )?;
    let selected = apply(
        op.as_ref(),
        context(size, Some(&selection), 0),
        &params,
        &input_pixels,
        Some(&selection),
        &cancel,
    )?;
    assert_ne!(full, input_pixels);
    assert_ne!(selected, input_pixels);
    assert_ne!(selected, full);

    let mut inside_changed = 0_usize;
    for y in 0..size.1 {
        for x in 0..size.0 {
            let idx = (y * size.0 + x) as usize;
            match selection.coverage_u8((x, y)) {
                0 => assert_eq!(
                    selected[idx], input_pixels[idx],
                    "pixel outside selection ({x}, {y}) changed"
                ),
                255 => {
                    assert_eq!(
                        selected[idx], full[idx],
                        "pixel fully inside selection ({x}, {y}) differed from unselected effect"
                    );
                    if selected[idx] != input_pixels[idx] {
                        inside_changed += 1;
                    }
                }
                _ => {}
            }
        }
    }
    assert!(inside_changed > 0);
    Ok(())
}
