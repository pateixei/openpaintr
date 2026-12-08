//! `UiBuilder` writes the exact `ui.json` text the 1.0 schema describes.

use openpdnr_plugin_sdk::ui::UiBuilder;

#[test]
fn every_control_is_written_in_schema_order() {
    let text = UiBuilder::new("add-noise", true)
        .float("intensity", "param.intensity", 0.0, 100.0, 25.0)
        .int("steps", "param.steps", -4, 8, 2)
        .checkbox("mono", "param.mono", false)
        .choice("mode", "param.mode", 1, &["mode.a", "mode.b"])
        .color("tint", "param.tint", [10, 20, 30, 255], true)
        .seed("seed", "param.seed", 42)
        .angle("turn", "param.turn", -90.0)
        .center_offset("origin", "param.origin", 0.5, -0.25)
        .build();
    let expected = r#"{
  "schema_version": 1,
  "entries": [
    {
      "key": "add-noise",
      "dialog": true,
      "parameters": [
        {
          "key": "intensity",
          "label": "param.intensity",
          "control": "float",
          "min": 0,
          "max": 100,
          "default": 25
        },
        {
          "key": "steps",
          "label": "param.steps",
          "control": "int",
          "min": -4,
          "max": 8,
          "default": 2
        },
        {
          "key": "mono",
          "label": "param.mono",
          "control": "checkbox",
          "default": false
        },
        {
          "key": "mode",
          "label": "param.mode",
          "control": "choice",
          "default": 1,
          "options": ["mode.a", "mode.b"]
        },
        {
          "key": "tint",
          "label": "param.tint",
          "control": "color",
          "default": [10, 20, 30, 255],
          "allow_alpha": true
        },
        {
          "key": "seed",
          "label": "param.seed",
          "control": "seed",
          "default": 42
        },
        {
          "key": "turn",
          "label": "param.turn",
          "control": "angle",
          "default": -90
        },
        {
          "key": "origin",
          "label": "param.origin",
          "control": "center_offset",
          "default": [0.5, -0.25]
        }
      ]
    }
  ]
}
"#;
    assert_eq!(text, expected);
}

#[test]
fn an_entry_without_parameters_has_an_empty_list() {
    let text = UiBuilder::new("invert-colors", false).build();
    assert_eq!(
        text,
        "{\n  \"schema_version\": 1,\n  \"entries\": [\n    {\n      \"key\": \"invert-colors\",\n      \"dialog\": false,\n      \"parameters\": []\n    }\n  ]\n}\n"
    );
}

#[test]
fn labels_are_escaped_as_json_strings() {
    let text = UiBuilder::new("e", false)
        .checkbox("flag", "say \"hi\"\\\n", true)
        .build();
    assert!(text.contains(r#""label": "say \"hi\"\\\n""#), "{text}");
}

#[test]
#[should_panic(expected = "duplicate parameter key `mono`")]
fn a_duplicate_key_panics() {
    let _ = UiBuilder::new("e", false)
        .checkbox("mono", "param.mono", false)
        .checkbox("mono", "param.mono", true);
}

#[test]
#[should_panic(expected = "outside -180..=180")]
fn an_angle_outside_its_range_panics() {
    let _ = UiBuilder::new("e", false).angle("turn", "param.turn", 200.0);
}
