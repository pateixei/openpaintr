use std::{collections::HashMap, io, path::PathBuf};

use eframe::egui::{self, Key, Modifiers};

use super::{
    Base, Command, FILE_NAME, LEGACY_FILE_NAME, ModFlags, OperationAction, parse_key,
    profiles::{OperationBindings, Profiles},
};
use crate::{
    i18n::{self, text as tr},
    mouse_shortcuts::{self, MouseBindings},
    operations::OperationId,
    storage::{self, UserFile},
    tool_icons,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct Chord {
    pub(super) key: Key,
    pub(super) mods: ModFlags,
}

impl Chord {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (modifiers, key) = if text == "+" {
            ("", "Plus")
        } else if let Some(modifiers) = text.strip_suffix("++") {
            (modifiers, "Plus")
        } else {
            text.rsplit_once('+').unwrap_or(("", text))
        };
        let key = parse_key(key.trim())?;
        let mut chord = Self::from_input(key, Modifiers::NONE);
        for value in modifiers
            .split('+')
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            if !chord.mods.apply_token(value) {
                return None;
            }
        }
        Some(chord)
    }

    fn from_input(key: Key, modifiers: Modifiers) -> Self {
        Self {
            key,
            mods: ModFlags::from_modifiers(modifiers),
        }
    }

    pub(super) fn label(self) -> String {
        let mut label = String::new();
        self.mods.push_to(&mut label);
        label.push_str(self.key.name());
        label
    }

    fn clipboard_release(self) -> bool {
        matches!(self.key, Key::Copy | Key::Cut | Key::Paste)
            || (self.mods.ctrl && matches!(self.key, Key::C | Key::X | Key::V))
            || (self.mods.shift && matches!(self.key, Key::Delete | Key::Insert))
            || (self.mods.ctrl && self.key == Key::Insert)
    }
}

pub(super) type Bindings = HashMap<(Chord, bool), Vec<Command>>;

/// The commands of `chord`: those of the layers panel first while it has
/// focus, then the global ones.
fn scoped(bindings: &Bindings, chord: Chord, layers_focused: bool) -> Option<&Vec<Command>> {
    layers_focused
        .then(|| bindings.get(&(chord, true)))
        .flatten()
        .or_else(|| bindings.get(&(chord, false)))
}

pub struct Shortcuts {
    pub(super) path: Option<PathBuf>,
    pub storage_error: Option<String>,
    pub(super) config: Profiles,
    pub(super) bindings: Bindings,
    pub(super) operation_bindings: OperationBindings,
    pub mouse: MouseBindings,
    pub(super) last_cycle: Option<(Chord, f64, usize)>,
    adobe_group_current: HashMap<u8, Command>,
    clipboard_pressed: HashMap<Key, (Chord, Option<u64>)>,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self::with_operations(Vec::new())
    }
}

impl Shortcuts {
    /// Shortcuts with the default profiles and the actions of `operations`.
    pub fn with_operations(operations: Vec<OperationAction>) -> Self {
        let config = Profiles::new(operations.into());
        let (bindings, operation_bindings, mouse) =
            config.compile_active().expect("valid default shortcuts");
        Self {
            path: None,
            storage_error: None,
            config,
            bindings,
            operation_bindings,
            mouse,
            last_cycle: None,
            adobe_group_current: HashMap::new(),
            clipboard_pressed: HashMap::new(),
        }
    }

    pub fn from_user_files(operations: Vec<OperationAction>) -> Self {
        match storage::config_file(FILE_NAME) {
            Ok(path) => Self::load_with(
                storage::migrate(
                    path,
                    storage::exe_adjacent(LEGACY_FILE_NAME),
                    storage::JSON_LIMIT,
                ),
                operations,
            ),
            Err(_) => Self {
                storage_error: Some(tr("settings-dir-unavailable").to_owned()),
                ..Self::with_operations(operations)
            },
        }
    }

    #[cfg(test)]
    pub(super) fn load(file: UserFile) -> Self {
        Self::load_with(file, Vec::new())
    }

    pub(super) fn load_with(file: UserFile, operations: Vec<OperationAction>) -> Self {
        let mut shortcuts = Self {
            storage_error: file.migration_error.map(|error| error.to_string()),
            ..Self::with_operations(operations)
        };
        let path = file.path;
        match Profiles::read_with(&file.read_from, shortcuts.config.operations.clone()) {
            Ok(config) => {
                let (bindings, operation_bindings, mouse) =
                    config.compile_active().expect("validated configuration");
                shortcuts.bindings = bindings;
                shortcuts.operation_bindings = operation_bindings;
                shortcuts.mouse = mouse;
                shortcuts.config = config;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound && file.read_from == path => {
                if let Err(error) = shortcuts.config.write(&path, false) {
                    shortcuts.storage_error = Some(error.to_string());
                }
            }
            Err(error) => shortcuts.storage_error = Some(error.to_string()),
        }
        shortcuts.path = Some(path);
        shortcuts
    }

    /// Merges late actions (such as those from loaded plugins) into the live
    /// shortcut profiles without rewriting `shortcuts.json`. Already-known
    /// action IDs are skipped so re-registration is idempotent.
    #[allow(dead_code)]
    pub fn register_actions(&mut self, actions: impl IntoIterator<Item = OperationAction>) {
        use crate::mouse_shortcuts::MouseAction;

        let mut operations: Vec<OperationAction> = self.config.operations.iter().cloned().collect();
        let mut added = Vec::new();
        for action in actions {
            let taken = Command::ALL.iter().any(|command| command.id() == action.id)
                || MouseAction::ALL.iter().any(|mouse| mouse.id() == action.id)
                || operations.iter().any(|existing| existing.id == action.id);
            if taken {
                continue;
            }
            operations.push(action.clone());
            added.push(action);
        }
        if added.is_empty() {
            return;
        }
        for action in &added {
            self.config.late_actions.insert(action.id.clone());
        }
        let operations: std::sync::Arc<[OperationAction]> = operations.into();
        self.config.operations = operations.clone();
        for (name, profile) in &mut self.config.profiles {
            let before: std::collections::BTreeSet<String> =
                profile.bindings.keys().cloned().collect();
            profile.add_late_actions(&added, &operations);
            let synthesized = self.config.late_defaults.entry(name.clone()).or_default();
            for action in &added {
                if !before.contains(&action.id)
                    && let Some(values) = profile.bindings.get(&action.id)
                {
                    synthesized.insert(action.id.clone(), values.clone());
                }
            }
        }
        let (bindings, operation_bindings, mouse) = self
            .config
            .compile_active()
            .expect("valid shortcuts after registering late actions");
        self.bindings = bindings;
        self.operation_bindings = operation_bindings;
        self.mouse = mouse;
        self.last_cycle = None;
    }

    fn hint_for(&self, id: &str) -> String {
        self.config.profiles[&self.config.active]
            .bindings
            .get(id)
            .map(|values| values.join(" / "))
            .unwrap_or_default()
    }

    pub fn hint(&self, action: Command) -> String {
        self.hint_for(action.id())
    }

    pub fn mouse_hint(&self, action: mouse_shortcuts::MouseAction) -> String {
        self.hint_for(action.id())
    }

    /// The bindings of the operation `id`, for its menu item.
    pub fn operation_hint(&self, id: &OperationId) -> String {
        self.config
            .operations
            .iter()
            .find(|action| action.operation == *id)
            .map(|action| self.hint_for(&action.id))
            .unwrap_or_default()
    }

    fn resolve_key_event(
        &mut self,
        key: Key,
        physical_key: Option<Key>,
        pressed: bool,
        modifiers: Modifiers,
        layers_focused: bool,
        pass_nr: u64,
    ) -> Option<Chord> {
        let logical = Chord::from_input(key, modifiers);
        let chord = if scoped(&self.bindings, logical, layers_focused).is_some()
            || self.operation_bindings.contains_key(&logical)
        {
            logical
        } else {
            Chord::from_input(physical_key?, modifiers)
        };
        let key_id = physical_key.unwrap_or(key);
        if pressed {
            if chord.clipboard_release() {
                self.clipboard_pressed.insert(key_id, (chord, None));
                return None;
            }
            self.clipboard_pressed.remove(&key_id);
            Some(chord)
        } else if chord.clipboard_release() {
            if let Some(entry) = self.clipboard_pressed.get_mut(&key_id)
                && entry.1.is_none()
            {
                entry.1 = Some(pass_nr);
            }
            Some(chord)
        } else if let Some(&(saved, released_pass)) = self.clipboard_pressed.get(&key_id) {
            if released_pass.is_none_or(|pass| pass == pass_nr) {
                self.clipboard_pressed
                    .insert(key_id, (saved, Some(pass_nr)));
                Some(saved)
            } else {
                self.clipboard_pressed.remove(&key_id);
                None
            }
        } else {
            None
        }
    }

    /// The operations whose bindings were pressed this frame.
    pub fn operations(&mut self, ctx: &egui::Context, layers_focused: bool) -> Vec<OperationId> {
        let pass_nr = ctx.cumulative_pass_nr();
        let events: Vec<_> = ctx.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match *event {
                    egui::Event::Key {
                        key,
                        physical_key,
                        pressed,
                        modifiers,
                        repeat: false,
                    } => Some((key, physical_key, pressed, modifiers)),
                    _ => None,
                })
                .collect()
        });
        events
            .into_iter()
            .filter_map(|(key, physical_key, pressed, modifiers)| {
                // The same chord as `commands` reads, so that one key press
                // never runs a command and an operation.
                let chord = self.resolve_key_event(
                    key,
                    physical_key,
                    pressed,
                    modifiers,
                    layers_focused,
                    pass_nr,
                )?;
                // Like global commands, operations run while the layers
                // panel has the keyboard, unless the panel uses the key.
                if layers_focused && self.bindings.contains_key(&(chord, true)) {
                    return None;
                }
                let index = self.operation_bindings.get(&chord)?;
                Some(self.config.operations[*index].operation.clone())
            })
            .collect()
    }

    pub fn tooltip(&self, label_key: &str, action: Command) -> String {
        i18n::format(
            "shortcut-with-hint",
            &[&i18n::logical_text(label_key), &self.hint(action)],
        )
    }

    pub fn button(&self, ui: &egui::Ui, action: Command) -> egui::Button<'static> {
        let button = match tool_icons::command_image(ui, action) {
            Some(image) => egui::Button::image_and_text(image, action.label()),
            None => egui::Button::new(action.label()),
        };
        button.shortcut_text(self.hint(action))
    }

    pub fn held(&self, ctx: &egui::Context, action: Command) -> bool {
        ctx.input(|input| {
            self.bindings.iter().any(|((chord, layers_only), actions)| {
                !layers_only
                    && actions.contains(&action)
                    && input.key_down(chord.key)
                    && *chord == Chord::from_input(chord.key, input.modifiers)
            })
        })
    }

    pub fn remember_tool(&mut self, action: Command) {
        let base = self.config.profiles[&self.config.active].base;
        if base == Base::Adobe
            && let Some(group) = action.cycle_group(base)
        {
            self.adobe_group_current.insert(group, action);
        }
    }

    pub fn commands(&mut self, ctx: &egui::Context, layers_focused: bool) -> Vec<Command> {
        let pass_nr = ctx.cumulative_pass_nr();
        let (time, events): (f64, Vec<_>) = ctx.input(|input| {
            let events = input
                .events
                .iter()
                .filter_map(|event| match *event {
                    egui::Event::Key {
                        key,
                        physical_key,
                        pressed,
                        modifiers,
                        repeat,
                    } => Some((key, physical_key, pressed, modifiers, repeat)),
                    _ => None,
                })
                .collect();
            (input.time, events)
        });
        events
            .into_iter()
            .filter_map(|(key, physical_key, pressed, modifiers, repeat)| {
                let chord = self.resolve_key_event(
                    key,
                    physical_key,
                    pressed,
                    modifiers,
                    layers_focused,
                    pass_nr,
                )?;
                let actions = scoped(&self.bindings, chord, layers_focused)?.clone();
                if repeat
                    && !matches!(
                        actions.as_slice(),
                        [Command::ZoomIn
                            | Command::ZoomOut
                            | Command::PanelGoUp
                            | Command::PanelGoDown
                            | Command::BrushSmaller
                            | Command::BrushLarger
                            | Command::BrushSmallerFast
                            | Command::BrushLargerFast]
                    )
                {
                    return None;
                }
                if actions.len() == 1 {
                    self.last_cycle = None;
                    return Some(actions[0]);
                }
                let base = self.config.profiles[&self.config.active].base;
                let index = if base == Base::Adobe {
                    let active = actions[0]
                        .cycle_group(base)
                        .and_then(|g| self.adobe_group_current.get(&g).copied())
                        .unwrap_or(actions[0]);
                    let current = actions
                        .iter()
                        .position(|action| *action == active)
                        .unwrap_or(0);
                    (current + usize::from(chord.mods.shift)) % actions.len()
                } else if let Some((previous, at, index)) = self.last_cycle
                    && previous.key == chord.key
                    && previous.mods.ctrl == chord.mods.ctrl
                    && previous.mods.alt == chord.mods.alt
                    && time - at <= 1.0
                {
                    (index
                        + if chord.mods.shift {
                            actions.len() - 1
                        } else {
                            1
                        })
                        % actions.len()
                } else if chord.mods.shift {
                    actions.len() - 1
                } else {
                    0
                };
                self.last_cycle = Some((chord, time, index));
                let action = actions[index];
                self.remember_tool(action);
                Some(action)
            })
            .collect()
    }
}
