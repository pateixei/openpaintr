//! Typed reads fall back to the default for a missing key or a wrong type.

use openpdnr_plugin_sdk::{
    Params, Value,
    wit::{ParamEntry, ParamValue},
};

fn entry(key: &str, val: ParamValue) -> ParamEntry {
    ParamEntry {
        key: key.to_owned(),
        val,
    }
}

#[test]
fn each_typed_read_returns_its_value() {
    let params = Params::from_wit(vec![
        entry("f", ParamValue::Float32(1.5)),
        entry("i", ParamValue::Int32(-3)),
        entry("b", ParamValue::Boolean(true)),
        entry("c", ParamValue::Rgba8(vec![1, 2, 3, 4])),
        entry("choice", ParamValue::Choice(2)),
        entry("seed", ParamValue::Seed(99)),
        entry("pair", ParamValue::Pair((0.25, -0.5))),
    ]);
    assert_eq!(params.f32_or("f", 0.0), 1.5);
    assert_eq!(params.i32_or("i", 0), -3);
    assert!(params.bool_or("b", false));
    assert_eq!(params.color_or("c", [0; 4]), [1, 2, 3, 4]);
    assert_eq!(params.choice_or("choice", 0), 2);
    assert_eq!(params.seed_or("seed", 0), 99);
    assert_eq!(params.pair_or("pair", (0.0, 0.0)), (0.25, -0.5));
}

#[test]
fn a_missing_key_gives_the_default() {
    let params = Params::new();
    assert_eq!(params.f32_or("f", 2.0), 2.0);
    assert_eq!(params.i32_or("i", 7), 7);
    assert!(!params.bool_or("b", false));
    assert_eq!(params.color_or("c", [9, 9, 9, 9]), [9, 9, 9, 9]);
    assert_eq!(params.seed_or("seed", 42), 42);
    assert_eq!(params.choice_or("choice", 1), 1);
    assert_eq!(params.pair_or("pair", (1.0, 2.0)), (1.0, 2.0));
}

#[test]
fn a_wrong_type_gives_the_default() {
    let params = Params::from_wit(vec![entry("x", ParamValue::Boolean(true))]);
    assert_eq!(params.f32_or("x", 3.0), 3.0);
    assert_eq!(params.i32_or("x", 4), 4);
    assert_eq!(params.seed_or("x", 5), 5);
}

#[test]
fn a_color_of_the_wrong_length_is_dropped() {
    let params = Params::from_wit(vec![entry("c", ParamValue::Rgba8(vec![1, 2, 3]))]);
    assert!(params.get("c").is_none());
}

#[test]
fn set_replaces_and_round_trips_through_wit() {
    let mut params = Params::new();
    params.set("i", Value::Int32(1));
    params.set("i", Value::Int32(5));
    assert_eq!(params.i32_or("i", 0), 5);

    let wit = params.clone().into_wit();
    assert_eq!(Params::from_wit(wit), params);
}
