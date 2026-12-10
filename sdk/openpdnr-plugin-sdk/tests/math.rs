use core::{f32, f64};

use openpdnr_plugin_sdk::math::{
    acos, asin, atan, atan2, atan2f, ceil, cos, cosf, exp, expf, fabs, floor, floorf, fmax, fmin,
    fmod, hypot, log, log2, log10, pow, powf, round, sin, sinf, sqrt, sqrtf, tan, trunc,
};

fn assert_close_f64(actual: f64, expected: f64, tol: f64) {
    assert!(
        (actual - expected).abs() <= tol,
        "got {actual}, expected {expected} (tol {tol})"
    );
}

fn assert_close_f32(actual: f32, expected: f32, tol: f32) {
    assert!(
        (actual - expected).abs() <= tol,
        "got {actual}, expected {expected} (tol {tol})"
    );
}

#[test]
fn trig_f64_matches_known_values() {
    assert_close_f64(sin(0.0), 0.0, 0.0);
    assert_close_f64(sin(f64::consts::FRAC_PI_2), 1.0, 1e-15);
    assert_close_f64(sin(f64::consts::FRAC_PI_6), 0.5, 1e-15);

    assert_close_f64(cos(0.0), 1.0, 0.0);
    assert_close_f64(cos(f64::consts::PI), -1.0, 1e-15);
    assert_close_f64(cos(f64::consts::FRAC_PI_3), 0.5, 1e-15);

    assert_close_f64(tan(0.0), 0.0, 0.0);
    assert_close_f64(tan(f64::consts::FRAC_PI_4), 1.0, 1e-15);

    assert_close_f64(asin(0.0), 0.0, 0.0);
    assert_close_f64(asin(0.5), f64::consts::FRAC_PI_6, 1e-15);
    assert_close_f64(asin(1.0), f64::consts::FRAC_PI_2, 1e-15);

    assert_close_f64(acos(1.0), 0.0, 0.0);
    assert_close_f64(acos(0.5), f64::consts::FRAC_PI_3, 1e-15);
    assert_close_f64(acos(-1.0), f64::consts::PI, 1e-15);

    assert_close_f64(atan(0.0), 0.0, 0.0);
    assert_close_f64(atan(1.0), f64::consts::FRAC_PI_4, 1e-15);

    assert_close_f64(atan2(1.0, 1.0), f64::consts::FRAC_PI_4, 1e-15);
    assert_close_f64(atan2(0.0, -1.0), f64::consts::PI, 1e-15);
}

#[test]
fn power_log_and_hypot_f64_match_known_values() {
    assert_close_f64(pow(2.0, 10.0), 1024.0, 0.0);
    assert_close_f64(pow(9.0, 0.5), 3.0, 0.0);

    assert_close_f64(exp(0.0), 1.0, 0.0);
    assert_close_f64(exp(1.0), f64::consts::E, 1e-15);

    assert_close_f64(log(1.0), 0.0, 0.0);
    assert_close_f64(log(f64::consts::E), 1.0, 1e-15);

    assert_close_f64(log2(1.0), 0.0, 0.0);
    assert_close_f64(log2(1024.0), 10.0, 0.0);

    assert_close_f64(log10(1.0), 0.0, 0.0);
    assert_close_f64(log10(1000.0), 3.0, 0.0);

    assert_close_f64(sqrt(0.0), 0.0, 0.0);
    assert_close_f64(sqrt(9.0), 3.0, 0.0);
    assert_close_f64(sqrt(2.0), f64::consts::SQRT_2, 1e-15);

    assert_close_f64(hypot(3.0, 4.0), 5.0, 0.0);
    assert_close_f64(hypot(5.0, 12.0), 13.0, 0.0);
}

#[test]
fn rounding_and_extrema_f64_are_exact() {
    assert_close_f64(floor(2.7), 2.0, 0.0);
    assert_close_f64(floor(-2.3), -3.0, 0.0);

    assert_close_f64(ceil(2.3), 3.0, 0.0);
    assert_close_f64(ceil(-2.7), -2.0, 0.0);

    assert_close_f64(round(2.5), 3.0, 0.0);
    assert_close_f64(round(-2.5), -3.0, 0.0);
    assert_close_f64(round(2.4), 2.0, 0.0);

    assert_close_f64(trunc(2.9), 2.0, 0.0);
    assert_close_f64(trunc(-2.9), -2.0, 0.0);

    assert_close_f64(fabs(-3.5), 3.5, 0.0);
    assert_close_f64(fabs(3.5), 3.5, 0.0);

    assert_close_f64(fmod(5.5, 2.0), 1.5, 0.0);
    assert_close_f64(fmod(-5.5, 2.0), -1.5, 0.0);

    assert_close_f64(fmin(3.0, -1.0), -1.0, 0.0);
    assert_close_f64(fmin(-1.0, 3.0), -1.0, 0.0);

    assert_close_f64(fmax(3.0, -1.0), 3.0, 0.0);
    assert_close_f64(fmax(-1.0, 3.0), 3.0, 0.0);
}

#[test]
fn f32_forms_match_known_values() {
    assert_close_f32(sinf(0.0), 0.0, 0.0);
    assert_close_f32(sinf(f32::consts::FRAC_PI_2), 1.0, 1e-6);

    assert_close_f32(cosf(0.0), 1.0, 0.0);
    assert_close_f32(cosf(f32::consts::PI), -1.0, 1e-6);

    assert_close_f32(atan2f(1.0, 1.0), f32::consts::FRAC_PI_4, 1e-6);

    assert_close_f32(powf(2.0, 8.0), 256.0, 0.0);
    assert_close_f32(powf(4.0, 0.5), 2.0, 0.0);

    assert_close_f32(sqrtf(9.0), 3.0, 0.0);
    assert_close_f32(sqrtf(2.0), f32::consts::SQRT_2, 1e-6);

    assert_close_f32(expf(0.0), 1.0, 0.0);
    assert_close_f32(expf(1.0), f32::consts::E, 1e-6);

    assert_close_f32(floorf(2.7), 2.0, 0.0);
    assert_close_f32(floorf(-2.3), -3.0, 0.0);
}
