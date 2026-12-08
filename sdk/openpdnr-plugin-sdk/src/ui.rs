//! Writes `ui.json` for the 1.0 controls.
//!
//! Each control method adds one parameter and returns the builder, so calls
//! chain. A package must never ship an interface the host would refuse, so
//! duplicate keys, malformed keys, and out-of-range values panic when they are
//! added, not when the file is read.

use alloc::{format, string::String, vec, vec::Vec};

/// Builds the interface file of one entry.
#[derive(Clone, Debug, PartialEq)]
pub struct UiBuilder {
    entry_key: String,
    dialog: bool,
    parameters: Vec<Parameter>,
}

#[derive(Clone, Debug, PartialEq)]
struct Parameter {
    key: String,
    /// Field names and their JSON text, in the order of `docs/plugin-ui.schema.json`.
    fields: Vec<(&'static str, String)>,
}

impl UiBuilder {
    /// An interface for the entry `entry_key`. `dialog` says whether the entry
    /// opens a dialog with its parameters.
    pub fn new(entry_key: &str, dialog: bool) -> Self {
        assert!(
            is_entry_key(entry_key),
            "entry key `{entry_key}` must match [a-z0-9-]+"
        );
        Self {
            entry_key: String::from(entry_key),
            dialog,
            parameters: Vec::new(),
        }
    }

    /// A `float` slider.
    pub fn float(self, key: &str, label: &str, min: f32, max: f32, default: f32) -> Self {
        self.add(
            key,
            label,
            "float",
            vec![
                ("min", number(min)),
                ("max", number(max)),
                ("default", number(default)),
            ],
        )
    }

    /// An `int` slider.
    pub fn int(self, key: &str, label: &str, min: i32, max: i32, default: i32) -> Self {
        self.add(
            key,
            label,
            "int",
            vec![
                ("min", format!("{min}")),
                ("max", format!("{max}")),
                ("default", format!("{default}")),
            ],
        )
    }

    /// A `checkbox`.
    pub fn checkbox(self, key: &str, label: &str, default: bool) -> Self {
        self.add(
            key,
            label,
            "checkbox",
            vec![("default", format!("{default}"))],
        )
    }

    /// A `choice`, with `default` as the index into `options`. Each option is a
    /// translation key.
    pub fn choice(self, key: &str, label: &str, default: u32, options: &[&str]) -> Self {
        assert!(
            !options.is_empty(),
            "choice `{key}` needs at least one option"
        );
        let options: Vec<String> = options.iter().map(|option| quote(option)).collect();
        self.add(
            key,
            label,
            "choice",
            vec![
                ("default", format!("{default}")),
                ("options", format!("[{}]", options.join(", "))),
            ],
        )
    }

    /// A `color`, as straight RGBA8.
    pub fn color(self, key: &str, label: &str, default_rgba: [u8; 4], allow_alpha: bool) -> Self {
        let [r, g, b, a] = default_rgba;
        self.add(
            key,
            label,
            "color",
            vec![
                ("default", format!("[{r}, {g}, {b}, {a}]")),
                ("allow_alpha", format!("{allow_alpha}")),
            ],
        )
    }

    /// A `seed`.
    pub fn seed(self, key: &str, label: &str, default: u64) -> Self {
        self.add(key, label, "seed", vec![("default", format!("{default}"))])
    }

    /// An `angle` in degrees, from -180 to 180.
    pub fn angle(self, key: &str, label: &str, default_deg: f32) -> Self {
        assert!(
            (-180.0..=180.0).contains(&default_deg),
            "angle `{key}` default {default_deg} is outside -180..=180"
        );
        self.add(key, label, "angle", vec![("default", number(default_deg))])
    }

    /// A `center_offset`: two values, each from -1 to 1.
    pub fn center_offset(self, key: &str, label: &str, default_x: f32, default_y: f32) -> Self {
        for value in [default_x, default_y] {
            assert!(
                (-1.0..=1.0).contains(&value),
                "center_offset `{key}` default {value} is outside -1..=1"
            );
        }
        self.add(
            key,
            label,
            "center_offset",
            vec![(
                "default",
                format!("[{}, {}]", number(default_x), number(default_y)),
            )],
        )
    }

    /// The file's text, with two-space indentation.
    pub fn build(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n  \"schema_version\": 1,\n  \"entries\": [\n    {\n");
        out.push_str(&format!("      \"key\": {},\n", quote(&self.entry_key)));
        out.push_str(&format!("      \"dialog\": {},\n", self.dialog));
        if self.parameters.is_empty() {
            out.push_str("      \"parameters\": []\n");
        } else {
            out.push_str("      \"parameters\": [\n");
            let last_parameter = self.parameters.len() - 1;
            for (index, parameter) in self.parameters.iter().enumerate() {
                out.push_str("        {\n");
                let last_field = parameter.fields.len() - 1;
                for (field_index, (name, value)) in parameter.fields.iter().enumerate() {
                    let comma = if field_index == last_field { "" } else { "," };
                    out.push_str(&format!("          \"{name}\": {value}{comma}\n"));
                }
                let comma = if index == last_parameter { "" } else { "," };
                out.push_str(&format!("        }}{comma}\n"));
            }
            out.push_str("      ]\n");
        }
        out.push_str("    }\n  ]\n}\n");
        out
    }

    fn add(
        mut self,
        key: &str,
        label: &str,
        control: &'static str,
        extra: Vec<(&'static str, String)>,
    ) -> Self {
        assert!(
            is_parameter_key(key),
            "parameter key `{key}` must match [a-z][a-z0-9_]*"
        );
        assert!(
            self.parameters.iter().all(|parameter| parameter.key != key),
            "duplicate parameter key `{key}` in entry `{}`",
            self.entry_key
        );
        let mut fields = vec![
            ("key", quote(key)),
            ("label", quote(label)),
            ("control", quote(control)),
        ];
        fields.extend(extra);
        self.parameters.push(Parameter {
            key: String::from(key),
            fields,
        });
        self
    }
}

/// A finite number as JSON text.
fn number(value: f32) -> String {
    assert!(value.is_finite(), "ui.json cannot hold {value}");
    format!("{value}")
}

/// A string as a JSON string literal.
fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn is_entry_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_parameter_key(key: &str) -> bool {
    let mut bytes = key.bytes();
    key.len() <= 64
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
