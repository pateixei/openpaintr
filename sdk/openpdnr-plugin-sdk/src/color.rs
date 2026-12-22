//! sRGB color conversion using the deterministic math functions from [`crate::math`].
//!
//! The transfer functions implement IEC 61966-2-1. All arithmetic is `f64`;
//! [`linear_to_srgb_u8`] clamps to the legal range and rounds to the nearest
//! integer byte.

use crate::math;

/// Decodes a normalized sRGB channel with the IEC 61966-2-1 EOTF.
pub(crate) fn decode_unit_interval(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        math::pow((v + 0.055) / 1.055, 2.4)
    }
}

/// Converts one 8-bit sRGB channel to a linear-light value in `0.0..=1.0`.
pub fn srgb_to_linear(channel: u8) -> f64 {
    decode_unit_interval(f64::from(channel) / 255.0)
}

/// Builds the linear-light lookup table for all 256 8-bit sRGB channels.
///
/// Entry `i` is exactly [`srgb_to_linear`]`(i as u8)`.
pub fn srgb_to_linear_table() -> [f64; 256] {
    core::array::from_fn(|i| decode_unit_interval(i as f64 / 255.0))
}

/// Converts a linear-light value to an 8-bit sRGB channel.
///
/// Values are clamped to `0.0..=1.0`, encoded with the IEC 61966-2-1 OETF,
/// multiplied by 255, rounded to nearest, and clamped to the byte range.
pub fn linear_to_srgb_u8(linear: f64) -> u8 {
    let v = linear.clamp(0.0, 1.0);
    let s = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * math::pow(v, 1.0 / 2.4) - 0.055
    };
    math::round(s * 255.0).clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_known_srgb_values() {
        assert_eq!(srgb_to_linear(0), 0.0);
        assert_eq!(srgb_to_linear(255), 1.0);
        assert!((srgb_to_linear(128) - 0.215_860_500_113_899_26).abs() < 1e-15);
    }

    #[test]
    fn table_matches_the_scalar_conversion() {
        let table = srgb_to_linear_table();
        for (i, linear) in table.into_iter().enumerate() {
            assert_eq!(linear, srgb_to_linear(i as u8));
        }
    }

    #[test]
    fn encodes_rounds_and_clamps() {
        assert_eq!(linear_to_srgb_u8(-1.0), 0);
        assert_eq!(linear_to_srgb_u8(0.0), 0);
        assert_eq!(linear_to_srgb_u8(0.001), 3);
        assert_eq!(linear_to_srgb_u8(0.5), 188);
        assert_eq!(linear_to_srgb_u8(1.0), 255);
        assert_eq!(linear_to_srgb_u8(2.0), 255);
    }

    #[test]
    fn every_srgb_byte_round_trips() {
        for byte in 0..=u8::MAX {
            assert_eq!(linear_to_srgb_u8(srgb_to_linear(byte)), byte);
        }
    }
}
