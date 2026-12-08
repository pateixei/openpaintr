//! Math functions with one result on every platform (rule A7).
//!
//! These are the `libm` implementations, not the target's own: a result
//! computed here is the same on Linux, Windows, and macOS, and on either
//! architecture. They work on `f64`.

pub use libm::{exp, floor, round, sqrt};
