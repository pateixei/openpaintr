//! Declarative parameters of an operation: what the interface renders without
//! knowing the provider, and the values it collects. Plain data only.

use std::{borrow::Cow, collections::BTreeMap, fmt, io, str::FromStr, sync::Arc};

use crate::engine_messages::{INVALID_OPERATION, INVALID_PARAMETER, invalid_input};

/// A translation key or identifier: borrowed for native entries, owned for
/// entries that a package describes.
pub type Text = Cow<'static, str>;

/// An immutable curve through integer control points. The first and last
/// x coordinates are fixed at the ends of the 0..=255 input range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurvePoints(Arc<[(u8, u8)]>);

impl CurvePoints {
    /// Checks and copies control points into immutable shared storage.
    pub fn new(points: &[(u8, u8)]) -> Option<Self> {
        let valid = points.len() >= 2
            && points.first().is_some_and(|point| point.0 == 0)
            && points.last().is_some_and(|point| point.0 == 255)
            && points.windows(2).all(|pair| pair[0].0 < pair[1].0);
        valid.then(|| Self(Arc::from(points)))
    }

    pub fn points(&self) -> &[(u8, u8)] {
        &self.0
    }
}

impl Default for CurvePoints {
    fn default() -> Self {
        Self::new(&[(0, 0), (255, 255)]).expect("the identity curve is valid")
    }
}

impl FromStr for CurvePoints {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let points = text
            .trim()
            .split(',')
            .map(|point| {
                let (x, y) = point.trim().split_once(':').ok_or(())?;
                Ok((
                    x.trim().parse::<u8>().map_err(|_| ())?,
                    y.trim().parse::<u8>().map_err(|_| ())?,
                ))
            })
            .collect::<Result<Vec<_>, ()>>()?;
        Self::new(&points).ok_or(())
    }
}

impl fmt::Display for CurvePoints {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, (x, y)) in self.points().iter().enumerate() {
            if index != 0 {
                formatter.write_str(",")?;
            }
            write!(formatter, "{x}:{y}")?;
        }
        Ok(())
    }
}

/// One parameter value.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamValue {
    Float(f32),
    Int(i32),
    Bool(bool),
    Rgba([u8; 4]),
    Choice(u32),
    Seed(u64),
    Pair(f32, f32),
    Curve(CurvePoints),
}

/// The values of an operation's parameters, by control key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParamBag(BTreeMap<Text, ParamValue>);

impl ParamBag {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, key: impl Into<Text>, value: ParamValue) -> Self {
        self.set(key, value);
        self
    }

    pub fn set(&mut self, key: impl Into<Text>, value: ParamValue) {
        self.0.insert(key.into(), value);
    }

    pub fn get(&self, key: &str) -> Option<ParamValue> {
        self.0.get(key).cloned()
    }

    pub fn get_ref(&self, key: &str) -> Option<&ParamValue> {
        self.0.get(key)
    }

    pub fn float(&self, key: &str) -> Option<f32> {
        match self.get_ref(key)? {
            ParamValue::Float(value) => Some(*value),
            _ => None,
        }
    }

    pub fn int(&self, key: &str) -> Option<i32> {
        match self.get_ref(key)? {
            ParamValue::Int(value) => Some(*value),
            _ => None,
        }
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        match self.get_ref(key)? {
            ParamValue::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn pair(&self, key: &str) -> Option<(f32, f32)> {
        match self.get_ref(key)? {
            ParamValue::Pair(x, y) => Some((*x, *y)),
            _ => None,
        }
    }

    pub fn curve(&self, key: &str) -> Option<CurvePoints> {
        match self.get(key)? {
            ParamValue::Curve(curve) => Some(curve),
            _ => None,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, ParamValue)> {
        self.0
            .iter()
            .map(|(key, value)| (key.as_ref(), value.clone()))
    }
}

/// The parameter dialog of an operation. An empty schema has no parameters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiSchema {
    pub nodes: Vec<UiNode>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiNode {
    Section {
        title_key: Text,
        children: Vec<UiNode>,
    },
    Row(Vec<UiNode>),
    Separator,
    Info {
        text_key: Text,
    },
    Control(ControlSpec),
    /// Controls that move together while the checkbox `toggle` is on: the
    /// dialog gives every number control among `children` the value just set
    /// on one of them. Each keeps its own parameter.
    Linked {
        toggle: ControlSpec,
        children: Vec<UiNode>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ControlSpec {
    /// The parameter's key in the [`ParamBag`].
    pub key: Text,
    /// Translation key of the label; empty for an unlabeled control.
    pub label_key: Text,
    /// The control is enabled only while another parameter has this value.
    pub enabled_if: Option<(Text, ParamValue)>,
    pub kind: ControlKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ControlKind {
    Float {
        min: f32,
        max: f32,
        default: f32,
        decimals: u8,
    },
    Int {
        min: i32,
        max: i32,
        default: i32,
    },
    Checkbox {
        default: bool,
    },
    Choice {
        default: u32,
        option_keys: Vec<Text>,
    },
    Color {
        default: [u8; 4],
        alpha: bool,
    },
    Seed {
        default: u64,
    },
    Angle {
        min: f32,
        max: f32,
        default: f32,
        decimals: u8,
    },
    CenterOffset {
        min: (f32, f32),
        max: (f32, f32),
        default: (f32, f32),
    },
    Curve {
        default: CurvePoints,
    },
}

impl ControlKind {
    pub fn default_value(&self) -> ParamValue {
        match self {
            Self::Float { default, .. } => ParamValue::Float(*default),
            Self::Int { default, .. } => ParamValue::Int(*default),
            Self::Checkbox { default } => ParamValue::Bool(*default),
            Self::Choice { default, .. } => ParamValue::Choice(*default),
            Self::Color { default, .. } => ParamValue::Rgba(*default),
            Self::Seed { default } => ParamValue::Seed(*default),
            Self::Angle { default, .. } => ParamValue::Float(*default),
            Self::CenterOffset { default, .. } => ParamValue::Pair(default.0, default.1),
            Self::Curve { default } => ParamValue::Curve(default.clone()),
        }
    }

    /// `text` as a value of this control, as a command line writes it, or
    /// `None` when it is not one or lies outside the range: a number, `true` or
    /// `false`, an option's index or key, `#rrggbb` (or `#rrggbbaa` where alpha
    /// is allowed), a seed, or a pair `x,y`.
    pub fn parse(&self, text: &str) -> Option<ParamValue> {
        let text = text.trim();
        match self {
            Self::Float { min, max, .. } | Self::Angle { min, max, .. } => {
                let value: f32 = text.parse().ok()?;
                (value.is_finite() && (*min..=*max).contains(&value))
                    .then_some(ParamValue::Float(value))
            }
            Self::Int { min, max, .. } => {
                let value: i32 = text.parse().ok()?;
                (*min..=*max)
                    .contains(&value)
                    .then_some(ParamValue::Int(value))
            }
            Self::Checkbox { .. } => match text {
                "true" => Some(ParamValue::Bool(true)),
                "false" => Some(ParamValue::Bool(false)),
                _ => None,
            },
            Self::Choice { option_keys, .. } => {
                let index = match text.parse::<usize>() {
                    Ok(index) => index,
                    Err(_) => option_keys.iter().position(|key| key == text)?,
                };
                (index < option_keys.len()).then_some(ParamValue::Choice(index as u32))
            }
            Self::Color { alpha, .. } => {
                let hex = text.strip_prefix('#')?;
                let channels = match hex.len() {
                    6 => 3,
                    8 if *alpha => 4,
                    _ => return None,
                };
                if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                let mut rgba = [0, 0, 0, 255];
                for (index, channel) in rgba.iter_mut().take(channels).enumerate() {
                    *channel = u8::from_str_radix(hex.get(index * 2..index * 2 + 2)?, 16).ok()?;
                }
                Some(ParamValue::Rgba(rgba))
            }
            Self::Seed { .. } => text.parse().ok().map(ParamValue::Seed),
            Self::Curve { .. } => text.parse().ok().map(ParamValue::Curve),
            Self::CenterOffset { min, max, .. } => {
                let (x_text, y_text) = text.split_once(',')?;
                let x: f32 = x_text.trim().parse().ok()?;
                let y: f32 = y_text.trim().parse().ok()?;
                (x.is_finite()
                    && y.is_finite()
                    && (min.0..=max.0).contains(&x)
                    && (min.1..=max.1).contains(&y))
                .then_some(ParamValue::Pair(x, y))
            }
        }
    }

    /// `value` brought into this control's range, or `None` when it has another
    /// type, is not a number, or names no option.
    fn accept(&self, value: ParamValue) -> Option<ParamValue> {
        match (self, value) {
            (
                Self::Float { min, max, .. } | Self::Angle { min, max, .. },
                ParamValue::Float(value),
            ) if value.is_finite() => Some(ParamValue::Float(value.clamp(*min, *max))),
            (Self::Int { min, max, .. }, ParamValue::Int(value)) => {
                Some(ParamValue::Int(value.clamp(*min, *max)))
            }
            (Self::Checkbox { .. }, ParamValue::Bool(value)) => Some(ParamValue::Bool(value)),
            (Self::Seed { .. }, ParamValue::Seed(value)) => Some(ParamValue::Seed(value)),
            (Self::Choice { option_keys, .. }, ParamValue::Choice(index))
                if (index as usize) < option_keys.len() =>
            {
                Some(ParamValue::Choice(index))
            }
            (Self::Color { alpha, .. }, ParamValue::Rgba([r, g, b, a])) => {
                Some(ParamValue::Rgba([r, g, b, if *alpha { a } else { 255 }]))
            }
            (Self::Curve { .. }, ParamValue::Curve(curve)) => Some(ParamValue::Curve(curve)),
            (Self::CenterOffset { min, max, .. }, ParamValue::Pair(x, y))
                if x.is_finite() && y.is_finite() =>
            {
                Some(ParamValue::Pair(
                    x.clamp(min.0, max.0),
                    y.clamp(min.1, max.1),
                ))
            }
            _ => None,
        }
    }
}

impl UiSchema {
    pub fn is_empty(&self) -> bool {
        self.controls().next().is_none()
    }

    /// Every control, in the order the dialog shows them.
    pub fn controls(&self) -> impl Iterator<Item = &ControlSpec> {
        fn collect<'a>(nodes: &'a [UiNode], out: &mut Vec<&'a ControlSpec>) {
            for node in nodes {
                match node {
                    UiNode::Control(control) => out.push(control),
                    UiNode::Section { children, .. } | UiNode::Row(children) => {
                        collect(children, out);
                    }
                    // The toggle comes after the controls it links.
                    UiNode::Linked { toggle, children } => {
                        collect(children, out);
                        out.push(toggle);
                    }
                    UiNode::Separator | UiNode::Info { .. } => {}
                }
            }
        }
        let mut controls = Vec::new();
        collect(&self.nodes, &mut controls);
        controls.into_iter()
    }

    /// Checks the schema itself, which a package may describe wrongly: keys are
    /// unique and non-empty, ranges are ordered and finite, defaults lie within
    /// them, choices have unique non-empty option keys, enabled_if targets exist
    /// with compatible values, and nesting is bounded.
    pub fn check(&self) -> io::Result<()> {
        const MAX_DEPTH: usize = 32;
        if !linked_groups_sound(&self.nodes, 0, MAX_DEPTH) {
            return Err(invalid_input(INVALID_OPERATION));
        }
        let mut by_key = BTreeMap::new();
        for control in self.controls() {
            let valid_kind = !control.key.is_empty()
                && by_key.insert(control.key.as_ref(), control).is_none()
                && match &control.kind {
                    ControlKind::Float {
                        min,
                        max,
                        default,
                        decimals,
                    }
                    | ControlKind::Angle {
                        min,
                        max,
                        default,
                        decimals,
                    } => {
                        min.is_finite()
                            && max.is_finite()
                            && default.is_finite()
                            && min <= max
                            && (*min..=*max).contains(default)
                            && *decimals <= 6
                    }
                    ControlKind::CenterOffset { min, max, default } => {
                        min.0.is_finite()
                            && max.0.is_finite()
                            && default.0.is_finite()
                            && min.0 <= max.0
                            && (min.0..=max.0).contains(&default.0)
                            && min.1.is_finite()
                            && max.1.is_finite()
                            && default.1.is_finite()
                            && min.1 <= max.1
                            && (min.1..=max.1).contains(&default.1)
                    }
                    ControlKind::Int { min, max, default } => {
                        min <= max && (*min..=*max).contains(default)
                    }
                    ControlKind::Choice {
                        default,
                        option_keys,
                    } => {
                        let mut opts = std::collections::BTreeSet::new();
                        (*default as usize) < option_keys.len()
                            && option_keys
                                .iter()
                                .all(|key| !key.is_empty() && opts.insert(key.as_ref()))
                    }
                    ControlKind::Checkbox { .. }
                    | ControlKind::Color { .. }
                    | ControlKind::Seed { .. }
                    | ControlKind::Curve { .. } => true,
                };
            if !valid_kind {
                return Err(invalid_input(INVALID_OPERATION));
            }
        }
        for control in by_key.values() {
            if let Some((target_key, expected)) = &control.enabled_if {
                let valid = target_key.as_ref() != control.key.as_ref()
                    && by_key.get(target_key.as_ref()).is_some_and(|target| {
                        target.kind.accept(expected.clone()) == Some(expected.clone())
                    });
                if !valid {
                    return Err(invalid_input(INVALID_OPERATION));
                }
            }
        }
        Ok(())
    }

    pub fn defaults(&self) -> ParamBag {
        let mut params = ParamBag::new();
        for control in self.controls() {
            params.set(control.key.clone(), control.kind.default_value());
        }
        params
    }

    /// A complete set of parameters: missing ones take their default, numbers are
    /// clamped to their range, and unknown keys or wrong types are refused.
    pub fn validate(&self, params: &ParamBag) -> io::Result<ParamBag> {
        let mut valid = ParamBag::new();
        for control in self.controls() {
            let value = match params.get(&control.key) {
                Some(value) => control
                    .kind
                    .accept(value)
                    .ok_or_else(|| invalid_input(INVALID_PARAMETER))?,
                None => control.kind.default_value(),
            };
            valid.set(control.key.clone(), value);
        }
        if params.iter().any(|(key, _)| valid.get(key).is_none()) {
            return Err(invalid_input(INVALID_PARAMETER));
        }
        Ok(valid)
    }
}

/// Every linked group has a checkbox toggle, its number controls are all whole
/// numbers or all decimals so that one value fits them all, and node nesting
/// stays within `max_depth`.
fn linked_groups_sound(nodes: &[UiNode], depth: usize, max_depth: usize) -> bool {
    if depth > max_depth {
        return false;
    }
    nodes.iter().all(|node| match node {
        UiNode::Linked { toggle, children } => {
            matches!(toggle.kind, ControlKind::Checkbox { .. })
                && linked_numbers_match(children, &mut None)
                && linked_groups_sound(children, depth + 1, max_depth)
        }
        UiNode::Section { children, .. } | UiNode::Row(children) => {
            linked_groups_sound(children, depth + 1, max_depth)
        }
        UiNode::Control(_) | UiNode::Separator | UiNode::Info { .. } => true,
    })
}

fn linked_numbers_match(nodes: &[UiNode], number_is_int: &mut Option<bool>) -> bool {
    for node in nodes {
        let ok = match node {
            UiNode::Control(control) => match &control.kind {
                ControlKind::Int { .. } => *number_is_int.get_or_insert(true),
                ControlKind::Float { .. } | ControlKind::Angle { .. } => {
                    !*number_is_int.get_or_insert(false)
                }
                _ => true,
            },
            UiNode::Section { children, .. } | UiNode::Row(children) => {
                linked_numbers_match(children, number_is_int)
            }
            UiNode::Linked { toggle, children } => {
                let toggle_ok = match &toggle.kind {
                    ControlKind::Int { .. } => *number_is_int.get_or_insert(true),
                    ControlKind::Float { .. } | ControlKind::Angle { .. } => {
                        !*number_is_int.get_or_insert(false)
                    }
                    _ => true,
                };
                toggle_ok && linked_numbers_match(children, number_is_int)
            }
            UiNode::Separator | UiNode::Info { .. } => true,
        };
        if !ok {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema() -> UiSchema {
        UiSchema {
            nodes: vec![
                UiNode::Control(ControlSpec {
                    key: "amount".into(),
                    label_key: "amount".into(),
                    enabled_if: None,
                    kind: ControlKind::Float {
                        min: -1.0,
                        max: 1.0,
                        default: 0.5,
                        decimals: 2,
                    },
                }),
                UiNode::Section {
                    title_key: "more".into(),
                    children: vec![
                        UiNode::Separator,
                        UiNode::Control(ControlSpec {
                            key: "mode".into(),
                            label_key: "mode".into(),
                            enabled_if: Some(("amount".into(), ParamValue::Float(1.0))),
                            kind: ControlKind::Choice {
                                default: 1,
                                option_keys: vec!["a".into(), "b".into()],
                            },
                        }),
                    ],
                },
            ],
        }
    }

    #[test]
    fn controls_are_listed_in_dialog_order_through_sections() {
        let keys: Vec<_> = schema()
            .controls()
            .map(|control| control.key.clone())
            .collect();
        assert_eq!(keys, ["amount", "mode"]);
        assert!(UiSchema::default().is_empty());
    }

    #[test]
    fn schemas_with_disordered_ranges_or_repeated_keys_are_refused() {
        assert!(schema().check().is_ok());
        let control = |key: &'static str, kind| {
            UiNode::Control(ControlSpec {
                key: key.into(),
                label_key: "".into(),
                enabled_if: None,
                kind,
            })
        };
        for nodes in [
            vec![control(
                "a",
                ControlKind::Float {
                    min: 1.0,
                    max: 0.0,
                    default: 0.5,
                    decimals: 0,
                },
            )],
            vec![control(
                "a",
                ControlKind::Float {
                    min: 0.0,
                    max: f32::NAN,
                    default: 0.0,
                    decimals: 0,
                },
            )],
            vec![control(
                "a",
                ControlKind::Int {
                    min: 0,
                    max: 10,
                    default: 11,
                },
            )],
            vec![control(
                "a",
                ControlKind::Choice {
                    default: 0,
                    option_keys: Vec::new(),
                },
            )],
            vec![
                control("a", ControlKind::Checkbox { default: true }),
                control("a", ControlKind::Checkbox { default: true }),
            ],
        ] {
            assert!(UiSchema { nodes }.check().is_err());
        }
    }

    #[test]
    fn text_parses_only_to_values_within_the_control() {
        let float = ControlKind::Float {
            min: -1.0,
            max: 1.0,
            default: 0.0,
            decimals: 2,
        };
        assert_eq!(float.parse(" 0.25 "), Some(ParamValue::Float(0.25)));
        assert_eq!(float.parse("2"), None);
        assert_eq!(float.parse("NaN"), None);
        let int = ControlKind::Int {
            min: 2,
            max: 64,
            default: 16,
        };
        assert_eq!(int.parse("64"), Some(ParamValue::Int(64)));
        assert_eq!(int.parse("1"), None);
        assert_eq!(int.parse("1.5"), None);
        let checkbox = ControlKind::Checkbox { default: true };
        assert_eq!(checkbox.parse("false"), Some(ParamValue::Bool(false)));
        assert_eq!(checkbox.parse("yes"), None);
        let choice = ControlKind::Choice {
            default: 0,
            option_keys: vec!["luminosity".into(), "rgb".into()],
        };
        assert_eq!(choice.parse("rgb"), Some(ParamValue::Choice(1)));
        assert_eq!(choice.parse("0"), Some(ParamValue::Choice(0)));
        assert_eq!(choice.parse("2"), None);
        let opaque = ControlKind::Color {
            default: [0; 4],
            alpha: false,
        };
        assert_eq!(
            opaque.parse("#ff8000"),
            Some(ParamValue::Rgba([255, 128, 0, 255]))
        );
        assert_eq!(opaque.parse("#ff800080"), None);
        let translucent = ControlKind::Color {
            default: [0; 4],
            alpha: true,
        };
        assert_eq!(
            translucent.parse("#ff800080"),
            Some(ParamValue::Rgba([255, 128, 0, 128]))
        );
        assert_eq!(translucent.parse("ff8000"), None);
        assert_eq!(
            ControlKind::Seed { default: 0 }.parse("42"),
            Some(ParamValue::Seed(42))
        );
    }

    #[test]
    fn linked_groups_need_a_checkbox_and_one_kind_of_number() {
        let number = |key: &'static str, kind| {
            UiNode::Control(ControlSpec {
                key: key.into(),
                label_key: "".into(),
                enabled_if: None,
                kind,
            })
        };
        let toggle = |kind| ControlSpec {
            key: "linked".into(),
            label_key: "".into(),
            enabled_if: None,
            kind,
        };
        let int = ControlKind::Int {
            min: 0,
            max: 9,
            default: 1,
        };
        let float = ControlKind::Float {
            min: 0.0,
            max: 9.0,
            default: 1.0,
            decimals: 1,
        };
        let sound = UiSchema {
            nodes: vec![UiNode::Linked {
                toggle: toggle(ControlKind::Checkbox { default: true }),
                children: vec![number("a", int.clone()), number("b", int.clone())],
            }],
        };
        assert!(sound.check().is_ok());
        for nodes in [
            vec![UiNode::Linked {
                toggle: toggle(int.clone()),
                children: vec![number("a", int.clone())],
            }],
            vec![UiNode::Linked {
                toggle: toggle(ControlKind::Checkbox { default: true }),
                children: vec![number("a", int.clone()), number("b", float.clone())],
            }],
        ] {
            assert!(UiSchema { nodes }.check().is_err());
        }
    }

    #[test]
    fn validation_fills_defaults_and_clamps_numbers() -> io::Result<()> {
        let schema = schema();
        assert_eq!(schema.validate(&ParamBag::new())?, schema.defaults());
        let params = ParamBag::new().with("amount", ParamValue::Float(7.0));
        assert_eq!(schema.validate(&params)?.float("amount"), Some(1.0));
        Ok(())
    }

    #[test]
    fn validation_refuses_unknown_keys_wrong_types_and_missing_options() {
        let schema = schema();
        for params in [
            ParamBag::new().with("other", ParamValue::Int(1)),
            ParamBag::new().with("amount", ParamValue::Int(1)),
            ParamBag::new().with("amount", ParamValue::Float(f32::NAN)),
            ParamBag::new().with("mode", ParamValue::Choice(2)),
        ] {
            let error = schema.validate(&params).expect_err("refused");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn check_rejects_bad_enabled_if_duplicate_options_and_deep_nesting() {
        let missing_target = UiSchema {
            nodes: vec![UiNode::Control(ControlSpec {
                key: "x".into(),
                label_key: "x".into(),
                enabled_if: Some(("missing".into(), ParamValue::Bool(true))),
                kind: ControlKind::Checkbox { default: false },
            })],
        };
        assert!(missing_target.check().is_err());

        let wrong_type_target = UiSchema {
            nodes: vec![
                UiNode::Control(ControlSpec {
                    key: "flag".into(),
                    label_key: "flag".into(),
                    enabled_if: None,
                    kind: ControlKind::Checkbox { default: false },
                }),
                UiNode::Control(ControlSpec {
                    key: "x".into(),
                    label_key: "x".into(),
                    enabled_if: Some(("flag".into(), ParamValue::Int(1))),
                    kind: ControlKind::Checkbox { default: false },
                }),
            ],
        };
        assert!(wrong_type_target.check().is_err());

        let dup_option = UiSchema {
            nodes: vec![UiNode::Control(ControlSpec {
                key: "mode".into(),
                label_key: "mode".into(),
                enabled_if: None,
                kind: ControlKind::Choice {
                    default: 0,
                    option_keys: vec!["same".into(), "same".into()],
                },
            })],
        };
        assert!(dup_option.check().is_err());

        let mut deep = vec![UiNode::Separator];
        for _ in 0..33 {
            deep = vec![UiNode::Section {
                title_key: "s".into(),
                children: deep,
            }];
        }
        assert!(UiSchema { nodes: deep }.check().is_err());
    }

    #[test]
    fn param_bag_pair_returns_pair_values_only() {
        let bag = ParamBag::new()
            .with("center", ParamValue::Pair(0.25, -0.5))
            .with("angle", ParamValue::Float(45.0));
        assert_eq!(bag.pair("center"), Some((0.25, -0.5)));
        assert_eq!(bag.pair("angle"), None);
        assert_eq!(bag.pair("missing"), None);
    }

    #[test]
    fn angle_and_center_offset_defaults_clamping_and_rejections() -> io::Result<()> {
        let schema = UiSchema {
            nodes: vec![
                UiNode::Control(ControlSpec {
                    key: "angle".into(),
                    label_key: "angle".into(),
                    enabled_if: None,
                    kind: ControlKind::Angle {
                        min: -180.0,
                        max: 180.0,
                        default: 45.0,
                        decimals: 1,
                    },
                }),
                UiNode::Control(ControlSpec {
                    key: "center".into(),
                    label_key: "center".into(),
                    enabled_if: None,
                    kind: ControlKind::CenterOffset {
                        min: (-1.0, -2.0),
                        max: (1.0, 2.0),
                        default: (0.25, -0.5),
                    },
                }),
            ],
        };
        assert!(schema.check().is_ok());
        assert_eq!(
            schema.defaults(),
            ParamBag::new()
                .with("angle", ParamValue::Float(45.0))
                .with("center", ParamValue::Pair(0.25, -0.5))
        );
        assert_eq!(schema.validate(&ParamBag::new())?, schema.defaults());

        let clamped = schema.validate(
            &ParamBag::new()
                .with("angle", ParamValue::Float(-270.0))
                .with("center", ParamValue::Pair(3.0, -5.0)),
        )?;
        assert_eq!(clamped.float("angle"), Some(-180.0));
        assert_eq!(clamped.pair("center"), Some((1.0, -2.0)));

        let clamped_other_side = schema.validate(
            &ParamBag::new()
                .with("angle", ParamValue::Float(270.0))
                .with("center", ParamValue::Pair(-3.0, 5.0)),
        )?;
        assert_eq!(clamped_other_side.float("angle"), Some(180.0));
        assert_eq!(clamped_other_side.pair("center"), Some((-1.0, 2.0)));

        for bad in [
            ParamBag::new().with("angle", ParamValue::Float(f32::NAN)),
            ParamBag::new().with("angle", ParamValue::Float(f32::INFINITY)),
            ParamBag::new().with("angle", ParamValue::Float(f32::NEG_INFINITY)),
            ParamBag::new().with("angle", ParamValue::Pair(0.0, 0.0)),
            ParamBag::new().with("center", ParamValue::Pair(f32::NAN, 0.0)),
            ParamBag::new().with("center", ParamValue::Pair(0.0, f32::NAN)),
            ParamBag::new().with("center", ParamValue::Pair(f32::INFINITY, 0.0)),
            ParamBag::new().with("center", ParamValue::Pair(0.0, f32::NEG_INFINITY)),
            ParamBag::new().with("center", ParamValue::Float(0.0)),
        ] {
            let error = schema.validate(&bad).expect_err("non-finite or wrong type");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
        Ok(())
    }

    #[test]
    fn angle_and_center_offset_parse_and_schema_check() {
        let angle = ControlKind::Angle {
            min: -180.0,
            max: 180.0,
            default: 0.0,
            decimals: 1,
        };
        assert_eq!(angle.parse(" 45.5 "), Some(ParamValue::Float(45.5)));
        assert_eq!(angle.parse("181"), None);
        assert_eq!(angle.parse("-181"), None);
        assert_eq!(angle.parse("NaN"), None);
        assert_eq!(angle.parse("inf"), None);

        let center = ControlKind::CenterOffset {
            min: (-1.0, -2.0),
            max: (1.0, 2.0),
            default: (0.0, 0.0),
        };
        assert_eq!(
            center.parse(" 0.5 , -1.5 "),
            Some(ParamValue::Pair(0.5, -1.5))
        );
        for bad in [
            "0.5", "0.5,", ",0.5", "0,0,0", "a,b", "NaN,0", "0,inf", "1.5,0", "0,-2.5",
        ] {
            assert_eq!(center.parse(bad), None, "{bad}");
        }

        let control = |kind| {
            UiSchema {
                nodes: vec![UiNode::Control(ControlSpec {
                    key: "k".into(),
                    label_key: "k".into(),
                    enabled_if: None,
                    kind,
                })],
            }
            .check()
        };
        for invalid in [
            ControlKind::Angle {
                min: 10.0,
                max: 0.0,
                default: 5.0,
                decimals: 1,
            },
            ControlKind::Angle {
                min: 0.0,
                max: 10.0,
                default: 11.0,
                decimals: 1,
            },
            ControlKind::Angle {
                min: 0.0,
                max: 10.0,
                default: -1.0,
                decimals: 1,
            },
            ControlKind::Angle {
                min: f32::NAN,
                max: 10.0,
                default: 0.0,
                decimals: 1,
            },
            ControlKind::Angle {
                min: 0.0,
                max: f32::INFINITY,
                default: 0.0,
                decimals: 1,
            },
            ControlKind::Angle {
                min: 0.0,
                max: 10.0,
                default: f32::NAN,
                decimals: 1,
            },
            ControlKind::Angle {
                min: 0.0,
                max: 10.0,
                default: 5.0,
                decimals: 7,
            },
            ControlKind::CenterOffset {
                min: (1.0, 0.0),
                max: (0.0, 1.0),
                default: (0.5, 0.5),
            },
            ControlKind::CenterOffset {
                min: (0.0, 1.0),
                max: (1.0, 0.0),
                default: (0.5, 0.5),
            },
            ControlKind::CenterOffset {
                min: (0.0, 0.0),
                max: (1.0, 1.0),
                default: (1.5, 0.5),
            },
            ControlKind::CenterOffset {
                min: (0.0, 0.0),
                max: (1.0, 1.0),
                default: (0.5, -0.1),
            },
            ControlKind::CenterOffset {
                min: (f32::NEG_INFINITY, 0.0),
                max: (1.0, 1.0),
                default: (0.0, 0.0),
            },
            ControlKind::CenterOffset {
                min: (0.0, 0.0),
                max: (1.0, f32::NAN),
                default: (0.0, 0.0),
            },
            ControlKind::CenterOffset {
                min: (0.0, 0.0),
                max: (1.0, 1.0),
                default: (f32::NAN, 0.0),
            },
            ControlKind::CenterOffset {
                min: (0.0, 0.0),
                max: (1.0, 1.0),
                default: (0.0, f32::INFINITY),
            },
        ] {
            assert!(control(invalid).is_err());
        }

        let linked_angle_and_float = UiSchema {
            nodes: vec![UiNode::Linked {
                toggle: ControlSpec {
                    key: "linked".into(),
                    label_key: "".into(),
                    enabled_if: None,
                    kind: ControlKind::Checkbox { default: true },
                },
                children: vec![
                    UiNode::Control(ControlSpec {
                        key: "a".into(),
                        label_key: "".into(),
                        enabled_if: None,
                        kind: angle.clone(),
                    }),
                    UiNode::Control(ControlSpec {
                        key: "b".into(),
                        label_key: "".into(),
                        enabled_if: None,
                        kind: ControlKind::Float {
                            min: -180.0,
                            max: 180.0,
                            default: 0.0,
                            decimals: 1,
                        },
                    }),
                ],
            }],
        };
        assert!(linked_angle_and_float.check().is_ok());

        let linked_angle_and_int = UiSchema {
            nodes: vec![UiNode::Linked {
                toggle: ControlSpec {
                    key: "linked".into(),
                    label_key: "".into(),
                    enabled_if: None,
                    kind: ControlKind::Checkbox { default: true },
                },
                children: vec![
                    UiNode::Control(ControlSpec {
                        key: "a".into(),
                        label_key: "".into(),
                        enabled_if: None,
                        kind: angle,
                    }),
                    UiNode::Control(ControlSpec {
                        key: "b".into(),
                        label_key: "".into(),
                        enabled_if: None,
                        kind: ControlKind::Int {
                            min: 0,
                            max: 10,
                            default: 0,
                        },
                    }),
                ],
            }],
        };
        assert!(linked_angle_and_int.check().is_err());
    }
}

#[cfg(test)]
mod curve_points_tests {
    use super::*;

    #[test]
    fn curve_points_validate_and_round_trip() {
        let invalid: &[&[(u8, u8)]] = &[
            &[],
            &[(0, 0)],
            &[(1, 0), (255, 255)],
            &[(0, 0), (254, 255)],
            &[(0, 0), (10, 20), (10, 30), (255, 255)],
            &[(0, 0), (20, 20), (10, 10), (255, 255)],
        ];
        for points in invalid {
            assert!(CurvePoints::new(points).is_none(), "{points:?}");
        }
        let parsed: CurvePoints = "0:0,128:64,255:255".parse().expect("valid curve");
        assert_eq!(parsed.to_string(), "0:0,128:64,255:255");
        assert_eq!(parsed.points(), &[(0, 0), (128, 64), (255, 255)]);
        assert_eq!(CurvePoints::default().to_string(), "0:0,255:255");
        let kind = ControlKind::Curve {
            default: CurvePoints::default(),
        };
        assert_eq!(
            kind.parse("0:0,128:64,255:255"),
            Some(ParamValue::Curve(parsed))
        );
        assert!(kind.parse("0:0,256:64,255:255").is_none());
        assert!(kind.parse("0:0,128:64").is_none());
    }
}
