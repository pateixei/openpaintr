//! Math functions that give the same bits on every system (rule A7).
//!
//! The standard library takes `sin`, `atan2`, `powf` and the like from the
//! system's math library, whose last bit differs between Linux, Windows, and
//! macOS. Pixels computed from them would differ too, so the core, codecs,
//! and engine use these instead, which are computed by `libm` in Rust alone.
//! Square roots, `floor`, `round`, and `powi` need nothing here: Rust computes
//! them itself, the same way on every system.

/// The sine and cosine of `x`, in radians.
#[must_use]
pub fn sin_cos(x: f64) -> (f64, f64) {
    libm::sincos(x)
}

/// The sine and cosine of `x`, in radians.
#[must_use]
pub fn sin_cos_f32(x: f32) -> (f32, f32) {
    libm::sincosf(x)
}

/// The tangent of `x`, in radians.
#[must_use]
pub fn tan_f32(x: f32) -> f32 {
    libm::tanf(x)
}

#[must_use]
pub fn asin(x: f64) -> f64 {
    libm::asin(x)
}

/// The angle of the point `(x, y)`, in radians.
#[must_use]
pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}

/// The angle of the point `(x, y)`, in radians.
#[must_use]
pub fn atan2_f32(y: f32, x: f32) -> f32 {
    libm::atan2f(y, x)
}

/// The length of the vector `(x, y)`.
#[must_use]
pub fn hypot(x: f64, y: f64) -> f64 {
    libm::hypot(x, y)
}

/// The length of the vector `(x, y)`.
#[must_use]
pub fn hypot_f32(x: f32, y: f32) -> f32 {
    libm::hypotf(x, y)
}

#[must_use]
pub fn exp(x: f64) -> f64 {
    libm::exp(x)
}

#[must_use]
pub fn exp2(x: f64) -> f64 {
    libm::exp2(x)
}

#[must_use]
pub fn ln(x: f64) -> f64 {
    libm::log(x)
}

/// `base` raised to `exponent`.
#[must_use]
pub fn powf(base: f64, exponent: f64) -> f64 {
    libm::pow(base, exponent)
}

/// `base` raised to `exponent`.
#[must_use]
pub fn powf_f32(base: f32, exponent: f32) -> f32 {
    libm::powf(base, exponent)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the system libraries disagree: at 20.7°, glibc rounds the
    /// cosine up and Apple's library down. Every system now gives these bits.
    #[test]
    fn results_do_not_depend_on_the_system() {
        let (sin, cos) = sin_cos(20.7_f64.to_radians());
        assert_eq!(sin.to_bits(), 0x3fd6_9f54_f37f_664b);
        assert_eq!(cos.to_bits(), 0x3fed_ef28_51f4_e2e2);
    }

    #[test]
    fn results_match_the_standard_library_closely() {
        for step in 0..200 {
            let x = f64::from(step) * 0.037 - 3.0;
            let close = |a: f64, b: f64| (a - b).abs() <= 1e-15 * b.abs().max(1.0);
            assert!(close(sin_cos(x).0, x.sin()));
            assert!(close(sin_cos(x).1, x.cos()));
            assert!(close(atan2(x, 0.7), x.atan2(0.7)));
            assert!(close(hypot(x, 1.5), x.hypot(1.5)));
            assert!(close(exp(x), x.exp()));
            assert!(close(exp2(x), x.exp2()));
            assert!(close(powf(x.abs(), 2.4), x.abs().powf(2.4)));
            if x > 0.0 {
                assert!(close(ln(x), x.ln()));
            }
            if x.abs() <= 1.0 {
                assert!(close(asin(x), x.asin()));
            }
        }
    }
}
