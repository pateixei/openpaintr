//! Localized error messages for plugin loading and execution.

use std::io;

use openpaintr_core::{Diagnostic, Message};

macro_rules! messages {
    ($($name:ident = $key:literal => $text:literal;)*) => {
        $(pub const $name: Message = Message { key: $key, text: $text };)*

        #[cfg(test)]
        const ALL: &[Message] = &[$($name),*];
    };
}

messages! {
    PACKAGE = "plugin-error-package" => "The plugin package could not be read: {0}";
    PATH = "plugin-error-path" => "The plugin package contains an invalid path: {0}";
    MANIFEST = "plugin-error-manifest" => "The plugin manifest is invalid: {0}";
    FIELD = "plugin-error-field" => "The plugin manifest has an invalid field: {0}";
    INTERFACE = "plugin-error-interface" => "The plugin interface file is invalid: {0}";
    TRANSLATION = "plugin-error-translation" => "The plugin translation file is invalid: {0}";
    CAPABILITY = "plugin-error-capability" => "The plugin uses an unsupported capability: {0}";
    RUN = "plugin-error-run" => "Plugin {0} failed: {1}";
    COMPILE = "plugin-error-compile" => "Plugin {0} could not be compiled: {1}";
    IMPORT = "plugin-error-import" => "Plugin {0} imports {1}, which plugins may not use";
    COLLISION = "plugin-error-collision" => "Plugin {0} has the same identifier as another plugin: {1}";
    OVERRIDE = "plugin-error-override-unconfirmed" => "Plugin {0} would replace an installed plugin, which needs the user's confirmation";
    CANCELLED = "plugin-error-cancelled" => "Plugin {0} was cancelled";
    EARLIER_CONTRACT = "plugin-error-earlier-contract" => "Plugin {0} was built for an earlier draft of the plugin contract; rebuild it with the current SDK";
}

pub fn package_error(detail: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(
        io::ErrorKind::InvalidData,
        PACKAGE,
        vec![("0", detail.into())],
    )
}

pub fn path_error(path: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(io::ErrorKind::InvalidData, PATH, vec![("0", path.into())])
}

pub fn manifest_error(detail: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(
        io::ErrorKind::InvalidData,
        MANIFEST,
        vec![("0", detail.into())],
    )
}

pub fn field_error(field: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(io::ErrorKind::InvalidData, FIELD, vec![("0", field.into())])
}

pub fn interface_error(detail: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(
        io::ErrorKind::InvalidData,
        INTERFACE,
        vec![("0", detail.into())],
    )
}

pub fn translation_error(detail: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(
        io::ErrorKind::InvalidData,
        TRANSLATION,
        vec![("0", detail.into())],
    )
}

pub fn capability_error(detail: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(
        io::ErrorKind::InvalidData,
        CAPABILITY,
        vec![("0", detail.into())],
    )
}

pub fn run_error(entry_id: impl Into<String>, message: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(
        io::ErrorKind::Other,
        RUN,
        vec![("0", entry_id.into()), ("1", message.into())],
    )
}

pub fn compile_error(plugin_id: impl Into<String>, detail: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(
        io::ErrorKind::InvalidData,
        COMPILE,
        vec![("0", plugin_id.into()), ("1", detail.into())],
    )
}

pub fn import_error(entry_id: impl Into<String>, import: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(
        io::ErrorKind::PermissionDenied,
        IMPORT,
        vec![("0", entry_id.into()), ("1", import.into())],
    )
}

pub fn collision_error(plugin_id: impl Into<String>, detail: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(
        io::ErrorKind::AlreadyExists,
        COLLISION,
        vec![("0", plugin_id.into()), ("1", detail.into())],
    )
}

pub fn override_error(plugin_id: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(
        io::ErrorKind::AlreadyExists,
        OVERRIDE,
        vec![("0", plugin_id.into())],
    )
}

pub fn cancelled_error(entry_id: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(
        io::ErrorKind::Interrupted,
        CANCELLED,
        vec![("0", entry_id.into())],
    )
}

pub fn earlier_contract_error(plugin_id: impl Into<String>) -> io::Error {
    Diagnostic::io_with_args(
        io::ErrorKind::InvalidData,
        EARLIER_CONTRACT,
        vec![("0", plugin_id.into())],
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn fallback_messages_match_the_english_catalog() {
        let catalog: std::collections::BTreeMap<String, String> =
            serde_json::from_str(include_str!("../../../translations/en-us.json"))
                .expect("valid catalog");
        for message in super::ALL {
            assert_eq!(
                catalog.get(message.key).map(String::as_str),
                Some(message.text),
                "{}",
                message.key
            );
        }
    }
}
