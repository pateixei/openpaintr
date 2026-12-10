//! Math functions with one result on every platform (rule A7).
//!
//! These are the `libm` implementations, not the target's own: a result
//! computed here is the same on Linux, Windows, and macOS, and on either
//! architecture. They work on `f64` (and `f32` for the `*f` forms). Do not use
//! `f64::sin` and the like in plugins because they call the system's library.

pub use libm::{
    acos, asin, atan, atan2, atan2f, ceil, cos, cosf, exp, expf, fabs, floor, floorf, fmax, fmin,
    fmod, hypot, log, log2, log10, pow, powf, round, sin, sinf, sqrt, sqrtf, tan, trunc,
};
