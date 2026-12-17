use std::{fmt, io};

/// Carries a stable localization key while preserving the core error's diagnostic text.
pub struct Diagnostic {
    key: &'static str,
    message: &'static str,
    args: Vec<(&'static str, String)>,
}

/// A stable localization key with its English fallback text, which matches
/// `translations/en-us.json` (checked by a test).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    pub key: &'static str,
    pub text: &'static str,
}

macro_rules! messages {
    ($($name:ident = $key:literal => $text:literal;)*) => {
        $(pub(crate) const $name: super::Message = super::Message { key: $key, text: $text };)*

        #[cfg(test)]
        pub(crate) const ALL: &[super::Message] = &[$($name),*];
    };
}

/// Core error messages, one entry per localization key.
pub(crate) mod msg {
    messages! {
        CANCELLED = "error.cancelled" => "The operation was cancelled.";
        EMPTY_CANVAS = "error.empty-canvas" => "The canvas is empty.";
        FILE_TOO_LARGE = "error.file-too-large" => "The file is too large.";
        IMAGE_TOO_LARGE = "error.image-too-large" => "The image exceeds the size limit.";
        INCOMPATIBLE_LAYER_DATA = "error.incompatible-layer-data" => "Incompatible layer data.";
        INVALID_COMPOSITE_REGION = "error.invalid-composite-region" => "Invalid compositing region.";
        INVALID_LAYER_INDEX = "error.invalid-layer-index" => "Invalid layer index.";
        INVALID_LAYER_NAME = "error.invalid-layer-name" => "Invalid layer name.";
        INVALID_LAYER_POSITION = "error.invalid-layer-position" => "Invalid layer position.";
        INVALID_LAYER_SIZE = "error.invalid-layer-size" => "Invalid layer size.";
        INVALID_PNG_SIZE = "error.invalid-png-size" => "Invalid PNG dimensions.";
        LAST_LAYER = "error.last-layer" => "The document must have at least one layer.";
        LAYER_MISSING = "error.layer-missing" => "Layer not found.";
        METADATA_TOO_LARGE = "error.metadata-too-large" => "The file's metadata exceeds the size limit.";
        NO_LAYER_BELOW = "error.no-layer-below" => "There is no layer below to merge with.";
        OUT_OF_MEMORY = "error.out-of-memory" => "Not enough memory.";
        PDN_DECODE_LIMIT = "error.pdn-decode-limit" => "PDN decoding limit exceeded.";
        PDN_EMPTY = "error.pdn-empty" => "The PDN contains no image or layers.";
        PDN_ENCODE = "error.pdn-encode" => "Could not encode the PDN document.";
        PDN_FILE_SIZE = "error.pdn-file-size" => "PDN file exceeds 256 MiB.";
        PDN_INVALID = "error.pdn-invalid" => "The PDN file is invalid, incomplete, or incompatible.";
        PDN_LAYER_LIMIT = "error.pdn-layer-limit" => "The PDN layers exceed the pixel limit.";
        PDN_LAYER_NAME_MODE = "error.pdn-layer-name-mode" => "A layer name or blend mode is incompatible with PDN.";
        PDN_LAYER_SIZE = "error.pdn-layer-size" => "Invalid PDN layer dimensions.";
        PDN_OUT_OF_MEMORY = "error.pdn-out-of-memory" => "Not enough memory to open the PDN.";
        PDN_SAVE_MEMORY = "error.pdn-save-memory" => "Not enough memory to save the PDN.";
        PDN_VARIANT = "error.pdn-variant" => "Unsupported PDN variant.";
        PIXEL_OUTSIDE = "error.pixel-outside" => "The pixel is outside the canvas.";
        PNG_INVALID = "error.png-invalid" => "The PNG file is invalid, incomplete, or incompatible.";
        REGION_TOO_LARGE = "error.region-too-large" => "The region is too large.";
        TOTAL_LAYER_LIMIT = "error.total-layer-limit" => "The layers exceed the total pixel limit.";
        UNSUPPORTED_PROFILE = "error.unsupported-profile" => "The color profile cannot be used.";
    }
}

impl Diagnostic {
    /// An I/O error that carries `message`, for the interface to translate.
    pub fn io(kind: io::ErrorKind, message: Message) -> io::Error {
        Self::io_with_args(kind, message, Vec::new())
    }

    /// An I/O error that carries `message` and named placeholder arguments.
    pub fn io_with_args(
        kind: io::ErrorKind,
        message: Message,
        args: Vec<(&'static str, String)>,
    ) -> io::Error {
        io::Error::new(
            kind,
            Self {
                key: message.key,
                message: message.text,
                args,
            },
        )
    }

    pub fn key(&self) -> &'static str {
        self.key
    }

    pub fn args(&self) -> &[(&'static str, String)] {
        &self.args
    }

    /// Formats `template` by replacing `{name}` placeholders using `args` in a single pass.
    pub fn format_template(template: &str, args: &[(&'static str, String)]) -> String {
        if args.is_empty() {
            return template.to_owned();
        }
        let mut rendered = String::with_capacity(template.len());
        let _ = write_with_args(&mut rendered, template, args);
        rendered
    }
}

fn write_with_args(
    out: &mut (impl fmt::Write + ?Sized),
    template: &str,
    args: &[(&'static str, String)],
) -> fmt::Result {
    let mut remaining = template;
    while let Some((prefix, rest)) = remaining.split_once('{') {
        out.write_str(prefix)?;
        if let Some((name, tail)) = rest.split_once('}')
            && !name.contains('{')
            && let Some((_, value)) = args.iter().find(|(key, _)| *key == name)
        {
            out.write_str(value)?;
            remaining = tail;
        } else {
            out.write_char('{')?;
            remaining = rest;
        }
    }
    out.write_str(remaining)
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.args.is_empty() {
            fmt.write_str(self.message)
        } else {
            write_with_args(fmt, self.message, &self.args)
        }
    }
}

impl fmt::Debug for Diagnostic {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.args.is_empty() {
            fmt::Debug::fmt(self.message, fmt)
        } else {
            fmt::Debug::fmt(&self.to_string(), fmt)
        }
    }
}

impl std::error::Error for Diagnostic {}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn fallback_messages_match_the_english_catalog() {
        let catalog: std::collections::BTreeMap<String, String> =
            serde_json::from_str(include_str!("../../../translations/en-us.json"))
                .expect("valid catalog");
        for message in super::msg::ALL {
            assert_eq!(
                catalog.get(message.key).map(String::as_str),
                Some(message.text),
                "{}",
                message.key
            );
        }
    }

    #[test]
    fn display_with_no_args_matches_english_text() {
        let err = Diagnostic::io(io::ErrorKind::InvalidData, msg::EMPTY_CANVAS);
        let diagnostic = err
            .get_ref()
            .and_then(|source| source.downcast_ref::<Diagnostic>())
            .expect("Diagnostic inside io::Error");
        assert!(diagnostic.args().is_empty());
        assert_eq!(diagnostic.to_string(), msg::EMPTY_CANVAS.text);
        assert_eq!(err.to_string(), msg::EMPTY_CANVAS.text);
    }

    #[test]
    fn display_with_two_args_substitutes_both() {
        let message = Message {
            key: msg::EMPTY_CANVAS.key,
            text: "Plugin {package} failed: {reason}",
        };
        let err = Diagnostic::io_with_args(
            io::ErrorKind::Other,
            message,
            vec![
                ("package", "org.example.blur".to_owned()),
                ("reason", "bad header".to_owned()),
            ],
        );
        let diagnostic = err
            .get_ref()
            .and_then(|source| source.downcast_ref::<Diagnostic>())
            .expect("Diagnostic inside io::Error");
        assert_eq!(
            diagnostic.args(),
            &[
                ("package", "org.example.blur".to_owned()),
                ("reason", "bad header".to_owned()),
            ]
        );
        assert_eq!(
            diagnostic.to_string(),
            "Plugin org.example.blur failed: bad header"
        );
        assert_eq!(
            err.to_string(),
            "Plugin org.example.blur failed: bad header"
        );
    }

    #[test]
    fn unknown_placeholder_stays_as_written() {
        let message = Message {
            key: msg::EMPTY_CANVAS.key,
            text: "Plugin {package} {missing} { {package} {other}",
        };
        let err = Diagnostic::io_with_args(
            io::ErrorKind::Other,
            message,
            vec![
                ("package", "{other}".to_owned()),
                ("other", "expanded".to_owned()),
            ],
        );
        assert_eq!(
            err.to_string(),
            "Plugin {other} {missing} { {other} expanded"
        );
    }

    #[test]
    fn debug_without_args_is_unchanged() {
        let err = Diagnostic::io(io::ErrorKind::InvalidData, msg::EMPTY_CANVAS);
        let diagnostic = err
            .get_ref()
            .and_then(|source| source.downcast_ref::<Diagnostic>())
            .expect("Diagnostic inside io::Error");
        assert_eq!(
            format!("{diagnostic:?}"),
            format!("{:?}", msg::EMPTY_CANVAS.text)
        );
    }

    #[test]
    fn io_error_carries_diagnostic_key_and_is_send_sync() {
        assert_send_sync::<Diagnostic>();

        let plain = Diagnostic::io(io::ErrorKind::InvalidData, msg::EMPTY_CANVAS);
        let plain_diag = plain
            .get_ref()
            .and_then(|source| source.downcast_ref::<Diagnostic>())
            .expect("Diagnostic inside io::Error");
        assert_eq!(plain_diag.key(), msg::EMPTY_CANVAS.key);

        let with_args = Diagnostic::io_with_args(
            io::ErrorKind::InvalidData,
            msg::EMPTY_CANVAS,
            vec![("package", "org.example.blur".to_owned())],
        );
        let args_diag = with_args
            .get_ref()
            .and_then(|source| source.downcast_ref::<Diagnostic>())
            .expect("Diagnostic inside io::Error");
        assert_eq!(args_diag.key(), msg::EMPTY_CANVAS.key);
    }
}
