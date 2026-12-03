use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use eframe::egui::{self, Key, Modifiers};

use super::{
    ADOBE, Command, FILE_NAME, LEGACY_FILE_NAME, OperationAction, PAINT_NET, Shortcuts,
    profiles::Profiles, resolve::Chord,
};
use crate::{
    mouse_shortcuts::MouseAction,
    operations::Registry,
    storage::{JSON_LIMIT, UserFile, migrate},
};

fn send(
    shortcuts: &mut Shortcuts,
    ctx: &egui::Context,
    input: &str,
    pressed: bool,
    time: f64,
) -> Vec<Command> {
    let chord = Chord::parse(input).unwrap();
    let modifiers = Modifiers {
        ctrl: chord.mods.ctrl,
        command: chord.mods.ctrl,
        shift: chord.mods.shift,
        alt: chord.mods.alt,
        ..Modifiers::NONE
    };
    let event = egui::Event::Key {
        key: chord.key,
        physical_key: Some(chord.key),
        pressed,
        repeat: false,
        modifiers,
    };
    let mut actions = Vec::new();
    let _ = ctx.run(
        egui::RawInput {
            events: vec![event],
            time: Some(time),
            modifiers,
            ..Default::default()
        },
        |ctx| {
            actions = shortcuts.commands(ctx, false);
        },
    );
    actions
}

fn user_file(path: PathBuf) -> UserFile {
    migrate(path, None, JSON_LIMIT)
}

#[test]
fn migrates_customizations_from_the_old_shortcut_file() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let legacy = temp.path().join(LEGACY_FILE_NAME);
    let mut config = Profiles::default();
    let mut custom = config.profiles[PAINT_NET].clone();
    custom
        .bindings
        .insert(Command::Brush.id().into(), vec!["Ctrl+Alt+Shift+Y".into()]);
    config.profiles.insert("Mine".into(), custom);
    config.active = "Mine".into();
    config.write(&legacy, false)?;
    let before = std::fs::read(&legacy)?;

    let new = temp.path().join("config").join(FILE_NAME);
    let shortcuts = Shortcuts::load(migrate(new.clone(), Some(legacy.clone()), JSON_LIMIT));
    assert_eq!(shortcuts.storage_error, None);
    assert_eq!(shortcuts.hint(Command::Brush), "Ctrl+Alt+Shift+Y");
    assert_eq!(std::fs::read(&new)?, before);
    assert_eq!(std::fs::read(&legacy)?, before);
    Ok(())
}

#[test]
fn stock_profiles_match_selection_cycles_and_do_not_conflict() -> Result<(), String> {
    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    let mut shortcuts = Shortcuts::load(user_file(directory.path().join(FILE_NAME)));
    let ctx = egui::Context::default();
    assert_eq!(
        send(&mut shortcuts, &ctx, "S", true, 0.0),
        [Command::Rectangle]
    );
    assert_eq!(send(&mut shortcuts, &ctx, "S", false, 0.1), []);
    assert_eq!(send(&mut shortcuts, &ctx, "S", true, 0.2), [Command::Lasso]);
    assert_eq!(send(&mut shortcuts, &ctx, "S", false, 0.3), []);
    assert_eq!(
        send(&mut shortcuts, &ctx, "Shift+S", true, 2.0),
        [Command::Wand]
    );
    assert_eq!(
        send(&mut shortcuts, &ctx, "Ctrl+Y", true, 2.5),
        [Command::Redo]
    );
    assert_eq!(
        send(&mut shortcuts, &ctx, "Ctrl+Shift+Z", true, 2.6),
        [Command::RotateZoom]
    );

    let mut draft = shortcuts.config.clone();
    draft.active = ADOBE.into();
    shortcuts.save_draft(draft)?;
    assert_eq!(
        send(&mut shortcuts, &ctx, "M", true, 3.0),
        [Command::Rectangle]
    );
    assert_eq!(send(&mut shortcuts, &ctx, "M", false, 3.1), []);
    assert_eq!(
        send(&mut shortcuts, &ctx, "Shift+M", true, 3.2),
        [Command::Ellipse]
    );
    assert_eq!(send(&mut shortcuts, &ctx, "Ctrl+Shift+Z", false, 3.3), []);
    assert_eq!(
        send(&mut shortcuts, &ctx, "Ctrl+Shift+Z", true, 3.4),
        [Command::Redo]
    );
    assert_eq!(
        send(&mut shortcuts, &ctx, "Ctrl+Shift+C", false, 3.6),
        [Command::CopyComposite]
    );
    Ok(())
}

#[test]
fn new_profile_and_active_binding_survive_restart_and_schema_evolution() -> Result<(), String> {
    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    let path = directory.path().join(FILE_NAME);
    let mut shortcuts = Shortcuts::load(user_file(path.clone()));
    let mut draft = shortcuts.config.clone();
    let mut custom = draft.profiles[PAINT_NET].clone();
    custom
        .bindings
        .insert(Command::Brush.id().into(), vec!["F10".into()]);
    custom
        .bindings
        .insert(Command::Zoom.id().into(), Vec::new());
    custom
        .bindings
        .insert(Command::Export.id().into(), vec!["H".into()]);
    custom.bindings.remove(Command::Pan.id());
    custom.bindings.remove(Command::Eraser.id());
    custom.add_missing_actions(&[]);
    assert_eq!(custom.bindings[Command::Pan.id()], Vec::<String>::new());
    assert_eq!(custom.bindings[Command::Eraser.id()], ["E"]);
    draft.profiles.insert("Meu perfil".into(), custom);
    draft.active = "Meu perfil".into();
    shortcuts.save_draft(draft)?;
    let mut restarted = Shortcuts::load(user_file(path));
    assert_eq!(restarted.config.active, "Meu perfil");
    assert_eq!(restarted.hint(Command::Brush), "F10");
    assert!(restarted.hint(Command::Zoom).is_empty());
    assert_eq!(
        send(&mut restarted, &egui::Context::default(), "F10", true, 0.0),
        [Command::Brush]
    );
    Ok(())
}

#[test]
fn conflicting_edits_leave_last_saved_file_intact() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join(FILE_NAME);
    let mut shortcuts = Shortcuts::load(user_file(path.clone()));
    let before = fs::read(&path)?;
    let mut draft = shortcuts.config.clone();
    draft
        .profiles
        .get_mut(PAINT_NET)
        .unwrap()
        .bindings
        .insert(Command::Save.id().into(), vec!["ctrl+z".into()]);
    let error = shortcuts.save_draft(draft).unwrap_err();
    assert!(
        error.contains(Command::Save.label()) && error.contains(Command::Undo.label()),
        "{error}"
    );
    assert_eq!(fs::read(path)?, before);
    assert_eq!(shortcuts.hint(Command::Save), "Ctrl+S");
    Ok(())
}

#[test]
fn schema_lists_every_registered_action() -> Result<(), serde_json::Error> {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../docs/shortcuts.schema.json"))?;
    let properties = schema["$defs"]["profile"]["properties"]["bindings"]["properties"]
        .as_object()
        .unwrap();
    let operations = OperationAction::from_registry(&Registry::builtin());
    assert_eq!(
        properties.len(),
        Command::ALL.len() + MouseAction::ALL.len() + operations.len()
    );
    for action in &operations {
        assert!(properties.contains_key(&action.id), "{}", action.id);
    }
    for command in Command::ALL {
        assert!(properties.contains_key(command.id()), "{}", command.id());
    }
    for action in MouseAction::ALL {
        assert!(properties.contains_key(action.id()), "{}", action.id());
    }
    Ok(())
}

/// A file saved by the version before the operation registry, with a
/// profile whose custom bindings use keys that later defaults want.
const SAVED_V1: &str = "../../tests/fixtures/shortcuts/saved-v1.json";

#[test]
fn files_saved_earlier_keep_every_binding() -> io::Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(SAVED_V1);
    let saved: Profiles = serde_json::from_slice(&fs::read(&path)?)?;
    let loaded = Profiles::read(&path)?;
    assert_eq!(loaded.active, "Custom");
    let operations: Arc<[OperationAction]> =
        OperationAction::from_registry(&Registry::builtin()).into();
    let evolved = Profiles::read_with(&path, operations)?;
    // Defaults added later yield to the custom bindings of a saved profile.
    let custom = &evolved.profiles["Custom"].bindings;
    assert!(custom["adjustments.invert_colors"].is_empty());
    assert!(custom[Command::RepeatOperation.id()].is_empty());
    assert_eq!(custom["adjustments.invert_alpha"], ["Ctrl+Alt+I"]);
    let paint_net = &evolved.profiles[PAINT_NET].bindings;
    assert_eq!(paint_net["adjustments.invert_colors"], ["Ctrl+Shift+I"]);
    assert_eq!(paint_net[Command::RepeatOperation.id()], ["Ctrl+F"]);
    assert_eq!(
        evolved.profiles[ADOBE].bindings["adjustments.invert_colors"],
        ["Ctrl+I"]
    );
    // Every native adjustment keeps its Paint.NET and Adobe defaults.
    for (action, paint_net, adobe) in [
        (
            "adjustments.black_and_white",
            "Ctrl+Shift+G",
            Some("Ctrl+Alt+Shift+B"),
        ),
        ("adjustments.brightness_contrast", "Ctrl+Shift+T", None),
        ("adjustments.posterize", "Ctrl+Shift+P", None),
        ("adjustments.sepia", "Ctrl+Shift+E", None),
        (
            "adjustments.auto_level",
            "Ctrl+Shift+L",
            Some("Ctrl+Shift+L"),
        ),
        ("adjustments.hue_saturation", "Ctrl+Shift+U", Some("Ctrl+U")),
        ("adjustments.levels", "Ctrl+L", Some("Ctrl+L")),
        ("adjustments.invert_alpha", "Ctrl+Alt+I", None),
    ] {
        assert_eq!(
            paint_net_bindings(&evolved)[action],
            [paint_net],
            "{action}"
        );
        let adobe_bindings = &evolved.profiles[ADOBE].bindings[action];
        assert_eq!(
            adobe_bindings.first().map(String::as_str),
            adobe,
            "{action}"
        );
    }
    for (name, profile) in &saved.profiles {
        for (id, values) in &profile.bindings {
            assert_eq!(&loaded.profiles[name].bindings[id], values, "{name}: {id}");
            assert_eq!(&evolved.profiles[name].bindings[id], values, "{name}: {id}");
        }
    }
    Ok(())
}

#[test]
fn new_command_defaults_yield_to_saved_operation_bindings() -> io::Result<()> {
    let operations: Arc<[OperationAction]> =
        OperationAction::from_registry(&Registry::builtin()).into();
    let mut saved = Profiles::new(operations.clone());
    let bindings = &mut saved.profiles.get_mut(PAINT_NET).unwrap().bindings;
    // As if Repeat came after the user gave its key to Invert Colors.
    bindings.remove(Command::RepeatOperation.id());
    bindings.insert("adjustments.invert_colors".into(), vec!["Ctrl+F".into()]);
    let directory = tempfile::tempdir()?;
    let path = directory.path().join(FILE_NAME);
    saved.write(&path, false)?;
    let loaded = Profiles::read_with(&path, operations)?;
    let bindings = &loaded.profiles[PAINT_NET].bindings;
    assert_eq!(bindings["adjustments.invert_colors"], ["Ctrl+F"]);
    assert!(bindings[Command::RepeatOperation.id()].is_empty());
    Ok(())
}

#[test]
fn panel_keys_win_over_operations_only_while_the_panel_has_focus() -> Result<(), String> {
    let operations = OperationAction::from_registry(&Registry::builtin());
    let mut shortcuts = Shortcuts::with_operations(operations.clone());
    let mut draft = shortcuts.config.clone();
    draft
        .profiles
        .get_mut(PAINT_NET)
        .unwrap()
        .bindings
        .insert("adjustments.invert_colors".into(), vec!["F2".into()]);
    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    shortcuts.path = Some(directory.path().join(FILE_NAME));
    shortcuts.save_draft(draft)?;
    let pressed = |shortcuts: &mut Shortcuts, focused: bool| {
        let ctx = egui::Context::default();
        let mut found = Vec::new();
        let event = egui::Event::Key {
            key: Key::F2,
            physical_key: Some(Key::F2),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let _ = ctx.run(
            egui::RawInput {
                events: vec![event],
                ..Default::default()
            },
            |ctx| found = shortcuts.operations(ctx, focused),
        );
        found
    };
    let invert = operations
        .iter()
        .find(|action| action.id == "adjustments.invert_colors")
        .expect("registered");
    assert_eq!(
        pressed(&mut shortcuts, false),
        std::slice::from_ref(&invert.operation)
    );
    assert!(
        pressed(&mut shortcuts, true).is_empty(),
        "F2 renames the layer"
    );
    Ok(())
}

#[test]
fn shift_s_cycles_backward_and_clipboard_release_uses_press_modifiers() -> Result<(), String> {
    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    let mut shortcuts = Shortcuts::load(user_file(directory.path().join(FILE_NAME)));
    let ctx = egui::Context::default();
    assert_eq!(
        send(&mut shortcuts, &ctx, "Shift+S", true, 0.0),
        [Command::Wand]
    );
    assert_eq!(send(&mut shortcuts, &ctx, "Shift+S", false, 0.05), []);
    assert_eq!(
        send(&mut shortcuts, &ctx, "Shift+S", true, 0.2),
        [Command::Ellipse]
    );
    assert_eq!(send(&mut shortcuts, &ctx, "Shift+S", false, 0.25), []);
    assert_eq!(
        send(&mut shortcuts, &ctx, "Shift+S", true, 0.4),
        [Command::Lasso]
    );
    assert_eq!(send(&mut shortcuts, &ctx, "Shift+S", false, 0.45), []);
    assert_eq!(
        send(&mut shortcuts, &ctx, "Shift+S", true, 0.6),
        [Command::Rectangle]
    );
    assert_eq!(send(&mut shortcuts, &ctx, "Shift+S", false, 0.65), []);

    let mut draft = shortcuts.config.clone();
    draft.active = ADOBE.into();
    shortcuts.save_draft(draft)?;
    // Press Ctrl+Shift+C (with modifiers), then release C after modifiers are released.
    assert_eq!(send(&mut shortcuts, &ctx, "Ctrl+Shift+C", true, 1.0), []);
    let mut released_actions = Vec::new();
    let _ = ctx.run(
        egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::C,
                physical_key: Some(Key::C),
                pressed: false,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            time: Some(1.1),
            modifiers: Modifiers::NONE,
            ..Default::default()
        },
        |ctx| {
            released_actions = shortcuts.commands(ctx, false);
        },
    );
    assert_eq!(released_actions, [Command::CopyComposite]);
    Ok(())
}

fn paint_net_bindings(profiles: &Profiles) -> &BTreeMap<String, Vec<String>> {
    &profiles.profiles[PAINT_NET].bindings
}
