use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::Path,
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use super::{
    ADOBE, Base, Command, OperationAction, PAINT_NET, VERSION, backfill_entries, backfill_missing,
    binding_conflict_error, binding_value_error, labeled_conflict_error, labeled_value_error,
    resolve::{Bindings, Chord},
};
use crate::{
    i18n::{self, text as tr},
    mouse_shortcuts::{self, MouseBindings},
    storage::{self, JsonWrite},
};

/// The operations each chord runs, as indexes into the operation actions.
pub(super) type OperationBindings = HashMap<Chord, usize>;
pub(super) type Compiled = (Bindings, OperationBindings, MouseBindings);

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Profile {
    pub(super) base: Base,
    #[serde(default)]
    pub(super) bindings: BTreeMap<String, Vec<String>>,
}

impl Profile {
    fn new(base: Base, operations: &[OperationAction]) -> Self {
        let mut profile = Self {
            base,
            bindings: BTreeMap::new(),
        };
        profile.add_missing_actions(operations);
        profile
    }

    pub(super) fn add_missing_actions(&mut self, operations: &[OperationAction]) {
        let base = self.base;
        // A new command's default also yields to a saved operation binding.
        backfill_missing::<Command>(&mut self.bindings, base, |bindings| {
            Self::actions_for(base, bindings, operations).is_ok()
        });
        // Operations come after commands, so that their defaults yield to any
        // binding a command or a customization already holds.
        backfill_entries(
            &mut self.bindings,
            operations
                .iter()
                .map(|action| (action.id.as_str(), action.defaults(base))),
            |bindings| Self::actions_for(base, bindings, operations).is_ok(),
        );
        mouse_shortcuts::add_missing(&mut self.bindings, self.base);
    }

    fn actions(
        &self,
        operations: &[OperationAction],
    ) -> Result<(Bindings, OperationBindings), String> {
        Self::actions_for(self.base, &self.bindings, operations)
    }

    fn actions_for(
        base: Base,
        all_bindings: &BTreeMap<String, Vec<String>>,
        operations: &[OperationAction],
    ) -> Result<(Bindings, OperationBindings), String> {
        let mut mapped = Bindings::default();
        for &action in Command::ALL {
            for binding in all_bindings.get(action.id()).into_iter().flatten() {
                let chord = Chord::parse(binding)
                    .ok_or_else(|| binding_value_error("invalid-binding", action, binding))?;
                let candidates = mapped.entry((chord, action.layers_only())).or_default();
                if candidates.contains(&action) {
                    continue;
                }
                let native_group = |member: Command| {
                    member
                        .cycle_group(base)
                        .filter(|_| {
                            member
                                .defaults(base)
                                .iter()
                                .any(|value| Chord::parse(value) == Some(chord))
                        })
                        .unwrap_or(0)
                };
                let group = native_group(action);
                if let Some(other) = candidates
                    .iter()
                    .find(|&&other| group == 0 || native_group(other) != group)
                {
                    return Err(binding_conflict_error(
                        "binding-conflict",
                        &chord.label(),
                        *other,
                        action,
                    ));
                }
                candidates.push(action);
            }
        }
        let mut operation_bindings = OperationBindings::new();
        for (index, action) in operations.iter().enumerate() {
            for binding in all_bindings.get(&action.id).into_iter().flatten() {
                let chord = Chord::parse(binding).ok_or_else(|| {
                    labeled_value_error("invalid-binding", action.label_key, binding)
                })?;
                let other = match operation_bindings.get(&chord) {
                    Some(&other) if other == index => continue,
                    Some(&other) => Some(operations[other].label_key),
                    None => mapped
                        .get(&(chord, false))
                        .and_then(|commands| commands.first())
                        .map(|command| command.label_key()),
                };
                if let Some(other) = other {
                    return Err(labeled_conflict_error(
                        "binding-conflict",
                        &chord.label(),
                        other,
                        action.label_key,
                    ));
                }
                operation_bindings.insert(chord, index);
            }
        }
        Ok((mapped, operation_bindings))
    }

    fn compile(&self, operations: &[OperationAction]) -> Result<Compiled, String> {
        let (bindings, operation_bindings) = self.actions(operations)?;
        Ok((
            bindings,
            operation_bindings,
            MouseBindings::compile(&self.bindings)?,
        ))
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Profiles {
    version: u32,
    pub(super) active: String,
    pub(super) profiles: BTreeMap<String, Profile>,
    /// The operation actions known to this run; not saved.
    #[serde(skip)]
    pub(super) operations: Arc<[OperationAction]>,
}

impl Default for Profiles {
    fn default() -> Self {
        Self::new(Arc::from([]))
    }
}

impl Profiles {
    pub(super) fn new(operations: Arc<[OperationAction]>) -> Self {
        Self {
            version: VERSION,
            active: PAINT_NET.into(),
            profiles: BTreeMap::from([
                (PAINT_NET.into(), Profile::new(Base::PaintNet, &operations)),
                (ADOBE.into(), Profile::new(Base::Adobe, &operations)),
            ]),
            operations,
        }
    }

    pub(super) fn compile_active(&self) -> Result<Compiled, String> {
        self.profiles[&self.active].compile(&self.operations)
    }

    pub(super) fn validate_all(&self) -> Result<(), String> {
        for (name, profile) in &self.profiles {
            profile
                .compile(&self.operations)
                .map_err(|error| format!("{name}: {error}"))?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn read(path: &Path) -> io::Result<Self> {
        Self::read_with(path, Arc::from([]))
    }

    pub(super) fn read_with(path: &Path, operations: Arc<[OperationAction]>) -> io::Result<Self> {
        let mut config: Self = storage::read_json(path)?;
        config.operations = operations;
        if config.version != VERSION {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                i18n::format_logical("unsupported-shortcuts-version", &[&config.version]),
            ));
        }
        for (name, base) in [(PAINT_NET, Base::PaintNet), (ADOBE, Base::Adobe)] {
            config
                .profiles
                .entry(name.into())
                .or_insert_with(|| Profile::new(base, &config.operations));
        }
        if !config.profiles.contains_key(&config.active) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                tr("no-active-profile"),
            ));
        }
        for profile in config.profiles.values_mut() {
            profile.add_missing_actions(&config.operations);
        }
        config
            .validate_all()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Ok(config)
    }

    pub(super) fn write(&self, path: &Path, replace: bool) -> io::Result<()> {
        storage::write_json_atomic(
            path,
            self,
            JsonWrite {
                trailing_newline: true,
                replace,
                ..JsonWrite::PRETTY
            },
        )
    }
}
