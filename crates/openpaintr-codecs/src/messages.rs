//! The errors of the codec layer, which the interface translates by key.

use std::io;

use openpaintr_core::{Diagnostic, Message};

pub(crate) const UNSUPPORTED_FORMAT: Message = Message {
    key: "error.unsupported-format",
    text: "Unsupported file format.",
};
pub(crate) const INVALID_OPTION: Message = Message {
    key: "error.invalid-option",
    text: "Invalid save option.",
};

pub(crate) const INVALID_IMAGE: Message = Message {
    key: "error.invalid-image",
    text: "The image file is invalid or incomplete.",
};
pub(crate) const UNSUPPORTED_VARIANT: Message = Message {
    key: "error.unsupported-variant",
    text: "This variant of the format is not supported.",
};
pub(crate) const CUBE_CROSS_SHAPE: Message = Message {
    key: "error.dds-cube-cross",
    text: "A cube map needs the image laid out as a cross of 4 × 3 square faces.",
};

/// The file is not what its format says it should be.
pub(crate) fn invalid_image() -> io::Error {
    Diagnostic::io(io::ErrorKind::InvalidData, INVALID_IMAGE)
}

/// The file is valid, and of a kind that is not read.
pub(crate) fn unsupported_variant() -> io::Error {
    Diagnostic::io(io::ErrorKind::Unsupported, UNSUPPORTED_VARIANT)
}

/// No codec reads or writes the file.
pub fn unsupported_format() -> io::Error {
    Diagnostic::io(io::ErrorKind::Unsupported, UNSUPPORTED_FORMAT)
}

/// An option that the format does not have, or a value it does not accept.
pub fn invalid_option() -> io::Error {
    Diagnostic::io(io::ErrorKind::InvalidInput, INVALID_OPTION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_of_every_format_is_translated() {
        let catalog: std::collections::BTreeMap<String, String> =
            serde_json::from_str(include_str!("../../../translations/en-us.json"))
                .expect("valid catalog");
        for codec in crate::Registry::builtin().codecs() {
            let mut keys = vec![codec.format().name_key];
            for spec in codec.options() {
                keys.push(spec.label_key);
                keys.extend(spec.heading_key);
                if let crate::OptionKind::Choice { choices, .. } = spec.kind {
                    keys.extend(choices.iter().map(|choice| choice.label_key));
                }
            }
            for key in keys {
                assert!(catalog.contains_key(key), "{}: {key}", codec.format().id);
            }
        }
    }

    #[test]
    fn fallback_messages_match_the_english_catalog() {
        let catalog: std::collections::BTreeMap<String, String> =
            serde_json::from_str(include_str!("../../../translations/en-us.json"))
                .expect("valid catalog");
        let losses = crate::Loss::ALL.map(crate::Loss::message);
        for message in [
            UNSUPPORTED_FORMAT,
            INVALID_OPTION,
            INVALID_IMAGE,
            UNSUPPORTED_VARIANT,
            CUBE_CROSS_SHAPE,
        ]
        .into_iter()
        .chain(losses)
        {
            assert_eq!(
                catalog.get(message.key).map(String::as_str),
                Some(message.text),
                "{}",
                message.key
            );
        }
    }
}
