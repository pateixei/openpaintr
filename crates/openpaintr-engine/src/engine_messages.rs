//! The errors of the editing engine, which the interface translates by key.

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
    CARRY_TOO_LARGE = "operation-carry-too-large" => "The operation passed more data between strips than allowed";
    DUPLICATE_OPERATION = "operation-duplicate" => "An operation with this identifier is already registered";
    OPERATION_FAILED = "operation-failed" => "The operation stopped unexpectedly";
    EMPTY_SELECTION = "empty-selection" => "Empty selection";
    INVALID_OPERATION = "operation-invalid-description" => "The operation describes itself incorrectly";
    INVALID_PARAMETER = "operation-invalid-parameter" => "Invalid operation parameter";
    INVALID_MASK_SIZE = "invalid-mask-size" => "Invalid mask size";
    INVALID_PREVIEW_SIZE = "invalid-preview-size" => "Invalid preview size";
    MISSING_ACTIVE_LAYER = "missing-active-layer" => "No active layer";
    NOT_A_REGULAR_FILE = "error.not-a-regular-file" => "The path is not a regular file.";
    REDUCTION_TOO_LARGE = "operation-reduction-too-large" => "The operation produced more summary data than allowed";
    RESERVED_OPERATION_ID = "operation-reserved-id" => "This identifier is reserved for OpenPaintR's own operations";
    SOURCE_TOO_LARGE = "operation-source-too-large" => "The operation asked to read more of the image than one call may read";
}

pub fn invalid_input(message: Message) -> io::Error {
    Diagnostic::io(io::ErrorKind::InvalidInput, message)
}

pub fn failed(message: Message) -> io::Error {
    Diagnostic::io(io::ErrorKind::Other, message)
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
