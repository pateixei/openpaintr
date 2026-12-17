//! Blends the fractal layer F over the source pixel S, the backdrop, in
//! linear light (IEC 61966-2-1), following the W3C compositing and the
//! Direct2D blend-mode definitions. Mode 2, Overwrite, returns F exactly;
//! an unknown mode behaves as Overwrite.
//!
//! Multiply, Screen, Overlay, Difference, Additive and Xor (Composite) are
//! checked against Paint.NET 5.2 references 587–592 and 611–616. The other
//! modes follow the W3C and Direct2D definitions, unverified.

use openpdnr_plugin_sdk::math;

/// The mode indices, in the order of the `blend_mode` choice in `ui.json`.
const MODE_OVER: u32 = 0;
const MODE_UNDER: u32 = 1;
const MODE_OVERWRITE: u32 = 2;
const MODE_MULTIPLY: u32 = 3;
const MODE_SCREEN: u32 = 4;
const MODE_DARKEN: u32 = 5;
const MODE_LIGHTEN: u32 = 6;
const MODE_DISSOLVE: u32 = 7;
const MODE_COLOR_BURN: u32 = 8;
const MODE_LINEAR_BURN: u32 = 9;
const MODE_DARKER_COLOR: u32 = 10;
const MODE_LIGHTER_COLOR: u32 = 11;
const MODE_COLOR_DODGE: u32 = 12;
const MODE_LINEAR_DODGE: u32 = 13;
const MODE_OVERLAY: u32 = 14;
const MODE_SOFT_LIGHT: u32 = 15;
const MODE_HARD_LIGHT: u32 = 16;
const MODE_VIVID_LIGHT: u32 = 17;
const MODE_LINEAR_LIGHT: u32 = 18;
const MODE_PIN_LIGHT: u32 = 19;
const MODE_HARD_MIX: u32 = 20;
const MODE_DIFFERENCE: u32 = 21;
const MODE_EXCLUSION: u32 = 22;
const MODE_HUE: u32 = 23;
const MODE_SATURATION: u32 = 24;
const MODE_COLOR: u32 = 25;
const MODE_LUMINOSITY: u32 = 26;
const MODE_SUBTRACT: u32 = 27;
const MODE_DIVISION: u32 = 28;
const MODE_ADDITIVE: u32 = 29;
const MODE_REFLECT: u32 = 30;
const MODE_GLOW: u32 = 31;
const MODE_NEGATION: u32 = 32;
const MODE_MIN: u32 = 33;
const MODE_MAX: u32 = 34;
const MODE_IN: u32 = 35;
const MODE_DESTINATION_IN: u32 = 36;
const MODE_OUT: u32 = 37;
const MODE_DESTINATION_OUT: u32 = 38;
const MODE_ATOP: u32 = 39;
const MODE_DESTINATION_ATOP: u32 = 40;
const MODE_PLUS: u32 = 41;
const MODE_MASK_INVERT: u32 = 42;
const MODE_XOR_8: u32 = 43;
const MODE_XOR_16: u32 = 44;
const MODE_XOR_COMPOSITE: u32 = 45;

/// The sRGB EOTF of a channel value in 0..1.
fn eotf(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        math::pow((v + 0.055) / 1.055, 2.4)
    }
}

/// One sRGB byte as a linear value in 0..1.
fn to_linear(byte: u8) -> f64 {
    eotf(f64::from(byte) / 255.0)
}

/// A linear value as an sRGB byte: the OETF, then ×255, rounded, clamped.
fn to_srgb_u8(linear: f64) -> u8 {
    let v = linear.clamp(0.0, 1.0);
    let s = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * math::pow(v, 1.0 / 2.4) - 0.055
    };
    math::round(s * 255.0).clamp(0.0, 255.0) as u8
}

/// splitmix64, the per-pixel random of the Dissolve mode.
fn splitmix64(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E3779B97F4A7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB13311107);
    z ^ (z >> 31)
}

/// The luminosity of a linear colour: `0.3·R + 0.59·G + 0.11·B`.
fn lum(c: [f64; 3]) -> f64 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

/// The saturation of a linear colour: its widest channel spread, its chroma.
fn sat(c: [f64; 3]) -> f64 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

/// The W3C compositing spec's ClipColor. A channel below zero pulls the
/// colour toward its luminosity until that channel reaches zero, and then a
/// channel above one pulls it the same way until that channel reaches one.
/// Both steps keep the luminosity.
fn clip_color(c: [f64; 3]) -> [f64; 3] {
    let l = lum(c);
    let low = c[0].min(c[1]).min(c[2]);
    let mut out = c;
    if low < 0.0 && l > low {
        out = c.map(|channel| l + (channel - l) * l / (l - low));
    }
    let high = out[0].max(out[1]).max(out[2]);
    if high > 1.0 && high > l {
        out = out.map(|channel| l + (channel - l) * (1.0 - l) / (high - l));
    }
    out
}

/// The W3C's SetLum: the colour with its luminosity moved to `target`.
fn set_lum(c: [f64; 3], target: f64) -> [f64; 3] {
    let delta = target - lum(c);
    clip_color(c.map(|channel| channel + delta))
}

/// The W3C's SetSat: the colour with its chroma scaled to `target`, keeping
/// its luminosity and its hue direction.
fn set_sat(c: [f64; 3], target: f64) -> [f64; 3] {
    let l = lum(c);
    let deviation = c.map(|channel| channel - l);
    let widest = deviation
        .iter()
        .fold(0.0_f64, |acc, v| acc.max(math::fabs(*v)));
    if widest == 0.0 || target == 0.0 {
        return [l, l, l];
    }
    let scale = target / (2.0 * widest);
    clip_color(deviation.map(|channel| l + channel * scale))
}

/// Color Burn of the backdrop channel `b` and the top channel `s`.
fn color_burn(b: f64, s: f64) -> f64 {
    if b == 1.0 {
        1.0
    } else if s == 0.0 {
        0.0
    } else {
        1.0 - ((1.0 - b) / s).min(1.0)
    }
}

/// Color Dodge of the backdrop channel `b` and the top channel `s`.
fn color_dodge(b: f64, s: f64) -> f64 {
    if b == 0.0 {
        0.0
    } else if s == 1.0 {
        1.0
    } else {
        (b / (1.0 - s)).min(1.0)
    }
}

/// Hard Light with the backdrop `b` and the source `s`.
fn hard_light(b: f64, s: f64) -> f64 {
    if s <= 0.5 {
        2.0 * b * s
    } else {
        1.0 - 2.0 * (1.0 - b) * (1.0 - s)
    }
}

/// The W3C's Soft Light.
fn soft_light(b: f64, s: f64) -> f64 {
    if s <= 0.5 {
        b - (1.0 - 2.0 * s) * b * (1.0 - b)
    } else {
        let d = if b <= 0.25 {
            ((16.0 * b - 12.0) * b + 4.0) * b
        } else {
            math::sqrt(b)
        };
        b + (2.0 * s - 1.0) * (d - b)
    }
}

/// B(Cb, Cs) for one channel of the separable modes.
fn blend_channel(mode: u32, b: f64, s: f64) -> f64 {
    match mode {
        MODE_MULTIPLY => b * s,
        MODE_SCREEN => b + s - b * s,
        MODE_DARKEN | MODE_MIN => b.min(s),
        MODE_LIGHTEN | MODE_MAX => b.max(s),
        MODE_COLOR_BURN => color_burn(b, s),
        MODE_LINEAR_BURN => (b + s - 1.0).max(0.0),
        MODE_COLOR_DODGE => color_dodge(b, s),
        MODE_LINEAR_DODGE | MODE_ADDITIVE => (b + s).min(1.0),
        // Overlay is Hard Light with the roles swapped.
        MODE_OVERLAY => hard_light(s, b),
        MODE_HARD_LIGHT => hard_light(b, s),
        MODE_SOFT_LIGHT => soft_light(b, s),
        MODE_VIVID_LIGHT => {
            if s <= 0.5 {
                color_burn(b, 2.0 * s)
            } else {
                color_dodge(b, 2.0 * s - 1.0)
            }
        }
        MODE_LINEAR_LIGHT => (b + 2.0 * s - 1.0).clamp(0.0, 1.0),
        MODE_PIN_LIGHT => {
            if s <= 0.5 {
                b.min(2.0 * s)
            } else {
                b.max(2.0 * s - 1.0)
            }
        }
        MODE_HARD_MIX => {
            if b + s >= 1.0 {
                1.0
            } else {
                0.0
            }
        }
        MODE_DIFFERENCE => math::fabs(b - s),
        MODE_EXCLUSION => b + s - 2.0 * b * s,
        MODE_SUBTRACT => (b - s).max(0.0),
        MODE_DIVISION => {
            if s == 0.0 {
                if b == 0.0 { 0.0 } else { 1.0 }
            } else {
                (b / s).min(1.0)
            }
        }
        MODE_REFLECT => {
            if s == 1.0 {
                1.0
            } else {
                (b * b / (1.0 - s)).min(1.0)
            }
        }
        MODE_GLOW => {
            if b == 1.0 {
                1.0
            } else {
                (s * s / (1.0 - b)).min(1.0)
            }
        }
        MODE_NEGATION => 1.0 - math::fabs(1.0 - b - s),
        _ => unreachable!("mode {mode} is not a separable mode"),
    }
}

/// The Porter-Duff modes on premultiplied linear values: the result color
/// `o` per channel and the output alpha `ao`.
fn porter_duff(mode: u32, cb: &[f64; 3], cs: &[f64; 3], ab: f64, at: f64) -> ([f64; 3], f64) {
    let keep_b = 1.0 - at;
    let keep_t = 1.0 - ab;
    let channel = |b: f64, s: f64| match mode {
        MODE_OVER => s + b * keep_b,
        MODE_UNDER => b + s * keep_t,
        MODE_IN => s * ab,
        MODE_DESTINATION_IN => b * at,
        MODE_OUT => s * keep_t,
        MODE_DESTINATION_OUT => b * keep_b,
        MODE_ATOP => s * ab + b * keep_b,
        MODE_DESTINATION_ATOP => b * at + s * keep_t,
        MODE_PLUS => (s + b).min(1.0),
        MODE_MASK_INVERT => (ab - b) * at + b * keep_b,
        MODE_XOR_COMPOSITE => s * keep_t + b * keep_b,
        _ => unreachable!("mode {mode} is not a Porter-Duff mode"),
    };
    let ao = match mode {
        MODE_OVER => at + ab * keep_b,
        MODE_UNDER => ab + at * keep_t,
        MODE_IN => at * ab,
        MODE_DESTINATION_IN => ab * at,
        MODE_OUT => at * keep_t,
        MODE_DESTINATION_OUT => ab * keep_b,
        MODE_ATOP => ab,
        MODE_DESTINATION_ATOP => at,
        MODE_PLUS => (at + ab).min(1.0),
        MODE_MASK_INVERT => ab,
        MODE_XOR_COMPOSITE => at * keep_t + ab * keep_b,
        _ => unreachable!("mode {mode} is not a Porter-Duff mode"),
    };
    (core::array::from_fn(|i| channel(cb[i], cs[i])), ao)
}

/// The blended output pixel: the color through the sRGB OETF and the alpha
/// from the output alpha.
fn to_pixel(color: &[f64; 3], ao: f64) -> [u8; 4] {
    [
        to_srgb_u8(color[0]),
        to_srgb_u8(color[1]),
        to_srgb_u8(color[2]),
        math::round(ao.clamp(0.0, 1.0) * 255.0).clamp(0.0, 255.0) as u8,
    ]
}

/// Blends F, the top layer, over the source pixel S, the backdrop, in linear
/// light. Mode 2, Overwrite, returns F exactly, and an unknown mode behaves
/// as Overwrite. `gx` and `gy` are the pixel's document coordinates; the
/// Dissolve mode takes its per-pixel random from them.
pub fn blend(mode: u32, s: [u8; 4], f: [u8; 4], gx: i64, gy: i64) -> [u8; 4] {
    if mode == MODE_OVERWRITE {
        return f;
    }
    let [sr, sg, sb, sa] = s;
    let [fr, fg, fb, fa] = f;
    let ab = f64::from(sa) / 255.0;
    let at = f64::from(fa) / 255.0;
    let cb = [to_linear(sr), to_linear(sg), to_linear(sb)];
    let cs = [to_linear(fr), to_linear(fg), to_linear(fb)];

    // Dissolve picks the top or the backdrop per pixel, not per channel.
    if mode == MODE_DISSOLVE {
        let hash = splitmix64(((gy as u64) << 32) ^ (gx as u64));
        let t = hash as f64 / math::pow(2.0, 64.0);
        if t < at {
            // Over with the top's alpha at 1: the top's color, opaque.
            return [to_srgb_u8(cs[0]), to_srgb_u8(cs[1]), to_srgb_u8(cs[2]), 255];
        }
        return s;
    }

    // The Porter-Duff modes work on premultiplied values.
    if matches!(
        mode,
        MODE_OVER | MODE_UNDER | MODE_IN..=MODE_MASK_INVERT | MODE_XOR_COMPOSITE
    ) {
        let pcb = cb.map(|c| c * ab);
        let pcs = cs.map(|c| c * at);
        let (o, ao) = porter_duff(mode, &pcb, &pcs, ab, at);
        let color = if ao == 0.0 {
            [0.0; 3]
        } else {
            o.map(|c| c / ao)
        };
        return to_pixel(&color, ao);
    }

    // B(Cb, Cs): the whole color for the non-separable modes, one channel
    // at a time for the separable ones.
    let b = match mode {
        MODE_XOR_8 => [
            eotf(f64::from(sr ^ fr) / 255.0),
            eotf(f64::from(sg ^ fg) / 255.0),
            eotf(f64::from(sb ^ fb) / 255.0),
        ],
        MODE_XOR_16 => {
            let widen = |byte: u8| u16::from(byte) * 257;
            [
                eotf(f64::from(widen(sr) ^ widen(fr)) / 65535.0),
                eotf(f64::from(widen(sg) ^ widen(fg)) / 65535.0),
                eotf(f64::from(widen(sb) ^ widen(fb)) / 65535.0),
            ]
        }
        MODE_DARKER_COLOR | MODE_LIGHTER_COLOR => {
            let (lb, ls) = (lum(cb), lum(cs));
            let take_cb = if mode == MODE_DARKER_COLOR {
                lb <= ls
            } else {
                lb >= ls
            };
            if take_cb { cb } else { cs }
        }
        MODE_HUE => set_lum(set_sat(cs, sat(cb)), lum(cb)),
        MODE_SATURATION => set_lum(set_sat(cb, sat(cs)), lum(cb)),
        MODE_COLOR => set_lum(cs, lum(cb)),
        MODE_LUMINOSITY => set_lum(cb, lum(cs)),
        _ => [
            blend_channel(mode, cb[0], cs[0]),
            blend_channel(mode, cb[1], cs[1]),
            blend_channel(mode, cb[2], cs[2]),
        ],
    };

    let ao = at + ab - at * ab;
    if ao == 0.0 {
        return [0, 0, 0, 0];
    }
    let o = [
        at * (1.0 - ab) * cs[0] + ab * (1.0 - at) * cb[0] + at * ab * b[0],
        at * (1.0 - ab) * cs[1] + ab * (1.0 - at) * cb[1] + at * ab * b[1],
        at * (1.0 - ab) * cs[2] + ab * (1.0 - at) * cb[2] + at * ab * b[2],
    ];
    to_pixel(&o, ao)
}

#[cfg(test)]
mod tests {
    use super::blend;

    #[test]
    fn overwrite_returns_the_fractal() {
        let cases = [
            ([10, 20, 30, 255], [200, 100, 50, 128]),
            ([255, 0, 128, 0], [0, 255, 255, 255]),
            ([0, 0, 0, 255], [7, 8, 9, 200]),
            ([40, 90, 200, 128], [1, 2, 3, 4]),
        ];
        for (s, f) in cases {
            assert_eq!(blend(2, s, f, 0, 0), f);
        }
    }

    #[test]
    fn over_with_opaque_top_returns_top() {
        let backdrops = [
            [90, 80, 70, 200],
            [255, 255, 255, 255],
            [0, 0, 0, 0],
            [12, 240, 13, 77],
        ];
        for s in backdrops {
            assert_eq!(blend(0, s, [10, 20, 30, 255], 0, 0), [10, 20, 30, 255]);
        }
    }

    #[test]
    fn multiply_by_white_keeps_backdrop() {
        assert_eq!(
            blend(3, [40, 90, 200, 255], [255, 255, 255, 255], 0, 0),
            [40, 90, 200, 255]
        );
    }

    #[test]
    fn multiply_in_linear_light() {
        // Paint.NET reference 611: 40 multiplied by black at alpha 142 is
        // 24 in linear light, not the 15 of the sRGB values.
        let out = blend(3, [40, 40, 40, 255], [0, 0, 0, 142], 0, 0);
        for channel in out[..3].iter() {
            assert!((i64::from(*channel) - 24).abs() <= 1, "got {out:?}");
        }
    }

    #[test]
    fn difference_in_linear_light() {
        // Paint.NET reference 614: white over 120 differs to 233, not to
        // the 135 of the sRGB values.
        let out = blend(21, [120, 120, 120, 255], [255, 255, 255, 255], 0, 0);
        for channel in out[..3].iter() {
            assert!((i64::from(*channel) - 233).abs() <= 1, "got {out:?}");
        }
    }
}
