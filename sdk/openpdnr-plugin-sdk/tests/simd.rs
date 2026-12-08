//! The lane operations give exact integers. This runs the plain path on the
//! host; the `simd128` path is compiled for wasm32 and must give the same results.

use openpdnr_plugin_sdk::simd::Rgba;

#[test]
fn add_scale_and_clamp_are_exact() {
    let a = Rgba::new(10, -20, 200, 255);
    let b = Rgba::new(5, 5, 100, 1);
    assert_eq!(a.add(b), Rgba::new(15, -15, 300, 256));
    assert_eq!(a.scale(2), Rgba::new(20, -40, 400, 510));
    assert_eq!(a.add(b).clamp(0, 255), Rgba::new(15, 0, 255, 255));
}

#[test]
fn overflow_wraps() {
    let a = Rgba::new(i32::MAX, 0, 0, 0);
    assert_eq!(a.add(Rgba::new(1, 0, 0, 0)).0[0], i32::MIN);
}
