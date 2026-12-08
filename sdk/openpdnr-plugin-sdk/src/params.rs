//! Parameter values, with typed reads that fall back to a default.

use alloc::{string::String, vec::Vec};

use crate::wit;

/// One parameter value, as the 1.0 contract carries it.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Float32(f32),
    Int32(i32),
    Boolean(bool),
    Rgba8([u8; 4]),
    Choice(u32),
    Seed(u64),
    Pair((f32, f32)),
}

/// The parameters of one call, in the order the host sent them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Params {
    entries: Vec<(String, Value)>,
}

impl Params {
    /// Empty parameters.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets `key`, replacing an earlier value of the same key.
    pub fn set(&mut self, key: &str, value: Value) {
        match self.entries.iter_mut().find(|(name, _)| name == key) {
            Some(entry) => entry.1 = value,
            None => self.entries.push((String::from(key), value)),
        }
    }

    /// The value of `key`, if the host sent it.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    /// A `float` value, or `default` when the key is missing or of another type.
    pub fn f32_or(&self, key: &str, default: f32) -> f32 {
        match self.get(key) {
            Some(Value::Float32(value)) => *value,
            _ => default,
        }
    }

    /// An `int` value, or `default`.
    pub fn i32_or(&self, key: &str, default: i32) -> i32 {
        match self.get(key) {
            Some(Value::Int32(value)) => *value,
            _ => default,
        }
    }

    /// A `checkbox` value, or `default`.
    pub fn bool_or(&self, key: &str, default: bool) -> bool {
        match self.get(key) {
            Some(Value::Boolean(value)) => *value,
            _ => default,
        }
    }

    /// A `color` value as straight RGBA8, or `default`.
    pub fn color_or(&self, key: &str, default: [u8; 4]) -> [u8; 4] {
        match self.get(key) {
            Some(Value::Rgba8(value)) => *value,
            _ => default,
        }
    }

    /// A `seed` value, or `default`.
    pub fn seed_or(&self, key: &str, default: u64) -> u64 {
        match self.get(key) {
            Some(Value::Seed(value)) => *value,
            _ => default,
        }
    }

    /// A `choice` index, or `default`.
    pub fn choice_or(&self, key: &str, default: u32) -> u32 {
        match self.get(key) {
            Some(Value::Choice(value)) => *value,
            _ => default,
        }
    }

    /// A two-value control (`center_offset`), or `default`.
    pub fn pair_or(&self, key: &str, default: (f32, f32)) -> (f32, f32) {
        match self.get(key) {
            Some(Value::Pair(value)) => *value,
            _ => default,
        }
    }

    #[doc(hidden)]
    pub fn from_wit(entries: Vec<wit::ParamEntry>) -> Self {
        let entries = entries
            .into_iter()
            .filter_map(|entry| {
                let value = match entry.val {
                    wit::ParamValue::Float32(value) => Value::Float32(value),
                    wit::ParamValue::Int32(value) => Value::Int32(value),
                    wit::ParamValue::Boolean(value) => Value::Boolean(value),
                    wit::ParamValue::Rgba8(bytes) => Value::Rgba8(rgba(&bytes)?),
                    wit::ParamValue::Choice(value) => Value::Choice(value),
                    wit::ParamValue::Seed(value) => Value::Seed(value),
                    wit::ParamValue::Pair(value) => Value::Pair(value),
                };
                Some((entry.key, value))
            })
            .collect();
        Self { entries }
    }

    #[doc(hidden)]
    pub fn into_wit(self) -> Vec<wit::ParamEntry> {
        self.entries
            .into_iter()
            .map(|(key, value)| {
                let val = match value {
                    Value::Float32(value) => wit::ParamValue::Float32(value),
                    Value::Int32(value) => wit::ParamValue::Int32(value),
                    Value::Boolean(value) => wit::ParamValue::Boolean(value),
                    Value::Rgba8(value) => wit::ParamValue::Rgba8(value.to_vec()),
                    Value::Choice(value) => wit::ParamValue::Choice(value),
                    Value::Seed(value) => wit::ParamValue::Seed(value),
                    Value::Pair(value) => wit::ParamValue::Pair(value),
                };
                wit::ParamEntry { key, val }
            })
            .collect()
    }
}

/// Four bytes as a color, or `None` for any other length.
fn rgba(bytes: &[u8]) -> Option<[u8; 4]> {
    <[u8; 4]>::try_from(bytes).ok()
}
