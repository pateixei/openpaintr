//! Four-channel integer arithmetic for RGBA lanes.
//!
//! On `wasm32` with `simd128`, the lanes are a `v128`. Otherwise the same
//! operations run as plain `i32` arithmetic. Both paths wrap on overflow and
//! give identical integers.

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
mod lanes {
    use core::arch::wasm32::{
        i32x4, i32x4_add, i32x4_extract_lane, i32x4_max, i32x4_min, i32x4_mul, i32x4_splat, v128,
    };

    fn load(lanes: [i32; 4]) -> v128 {
        i32x4(lanes[0], lanes[1], lanes[2], lanes[3])
    }

    fn store(vector: v128) -> [i32; 4] {
        [
            i32x4_extract_lane::<0>(vector),
            i32x4_extract_lane::<1>(vector),
            i32x4_extract_lane::<2>(vector),
            i32x4_extract_lane::<3>(vector),
        ]
    }

    pub fn add(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
        store(i32x4_add(load(a), load(b)))
    }

    pub fn scale(a: [i32; 4], factor: i32) -> [i32; 4] {
        store(i32x4_mul(load(a), i32x4_splat(factor)))
    }

    pub fn clamp(a: [i32; 4], min: i32, max: i32) -> [i32; 4] {
        let lower = i32x4_max(load(a), i32x4_splat(min));
        store(i32x4_min(lower, i32x4_splat(max)))
    }
}

#[cfg(not(all(target_arch = "wasm32", target_feature = "simd128")))]
mod lanes {
    pub fn add(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
        [
            a[0].wrapping_add(b[0]),
            a[1].wrapping_add(b[1]),
            a[2].wrapping_add(b[2]),
            a[3].wrapping_add(b[3]),
        ]
    }

    pub fn scale(a: [i32; 4], factor: i32) -> [i32; 4] {
        [
            a[0].wrapping_mul(factor),
            a[1].wrapping_mul(factor),
            a[2].wrapping_mul(factor),
            a[3].wrapping_mul(factor),
        ]
    }

    pub fn clamp(a: [i32; 4], min: i32, max: i32) -> [i32; 4] {
        a.map(|lane| lane.max(min).min(max))
    }
}

/// Four signed integer lanes, usually red, green, blue, and alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba(pub [i32; 4]);

impl Rgba {
    pub const fn new(r: i32, g: i32, b: i32, a: i32) -> Self {
        Self([r, g, b, a])
    }

    /// Lane-wise sum.
    pub fn add(self, other: Self) -> Self {
        Self(lanes::add(self.0, other.0))
    }

    /// Every lane multiplied by `factor`.
    pub fn scale(self, factor: i32) -> Self {
        Self(lanes::scale(self.0, factor))
    }

    /// Every lane limited to `min..=max`.
    pub fn clamp(self, min: i32, max: i32) -> Self {
        Self(lanes::clamp(self.0, min, max))
    }
}
