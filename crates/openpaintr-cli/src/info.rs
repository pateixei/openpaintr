//! What `info` reports about a document.

use std::fmt::Write as _;

use openpaintr_core::Document;
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    width: u32,
    height: u32,
    dpi_x: f64,
    dpi_y: f64,
    /// The description of the color profile, if there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    color_profile: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    metadata: Vec<&'static str>,
    /// From the bottom of the stack to the top.
    layers: Vec<LayerInfo>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LayerInfo {
    index: usize,
    name: String,
    visible: bool,
    /// From 0 to 255.
    opacity: u8,
    blend_mode: &'static str,
}

impl Info {
    pub fn new(document: &Document) -> Self {
        let (width, height) = document.dimensions();
        let (dpi_x, dpi_y) = document.resolution_dpi();
        let layers = (0..document.layer_count())
            .filter_map(|index| Some((index, document.layer_meta(index)?)))
            .map(|(index, layer)| LayerInfo {
                index,
                name: layer.name,
                visible: layer.visible,
                opacity: layer.opacity,
                blend_mode: layer.blend.name(),
            })
            .collect();
        Self {
            width,
            height,
            dpi_x,
            dpi_y,
            color_profile: {
                let metadata = document.metadata();
                (!metadata.color_profile.is_empty())
                    .then(|| metadata.profile_name().unwrap_or_else(|| "unnamed".into()))
            },
            metadata: document.metadata().kinds(),
            layers,
        }
    }

    /// The report as text. Layer names come from the file, so their control
    /// characters are escaped.
    pub fn text(&self) -> String {
        let mut text = format!(
            "Size: {} x {}\nResolution: {} x {} DPI",
            self.width, self.height, self.dpi_x, self.dpi_y,
        );
        // The name comes from the file, like layer names.
        if let Some(profile) = &self.color_profile {
            let _ = write!(text, "\nColor profile: {}", escaped(profile));
        }
        if !self.metadata.is_empty() {
            let _ = write!(text, "\nMetadata: {}", self.metadata.join(", "));
        }
        let hidden = self.layers.iter().filter(|layer| !layer.visible).count();
        let _ = write!(text, "\nLayers: {}", self.layers.len());
        if hidden > 0 {
            let _ = write!(text, ", {hidden} hidden");
        }
        text.push_str(" (bottom to top)");
        for layer in &self.layers {
            let name = escaped(&layer.name);
            let _ = write!(
                text,
                "\n  {}: {name} | {} | opacity {} | {}",
                layer.index,
                if layer.visible { "visible" } else { "hidden" },
                layer.opacity,
                layer.blend_mode
            );
        }
        text
    }
}

/// `text` from a file, with its control characters escaped.
fn escaped(text: &str) -> String {
    text.chars()
        .flat_map(|character| {
            let escaped = character.is_control().then(|| character.escape_default());
            let plain = escaped.is_none().then_some(character);
            escaped.into_iter().flatten().chain(plain)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io;

    use openpaintr_codecs::{CancelToken, Job, Registry};
    use openpaintr_core::LayerProps;

    use super::*;

    #[test]
    fn the_hidden_layer_count_is_reported() -> io::Result<()> {
        let mut document = Document::new(1, 1)?;
        let middle = document.add_layer("Middle")?;
        let top = document.add_layer("Top")?;

        let layers_line = |document: &Document| {
            let report = Info::new(document);
            report
                .text()
                .lines()
                .find(|line| line.starts_with("Layers:"))
                .map(str::to_owned)
        };

        document.set_layer_properties(
            middle,
            LayerProps {
                visible: true,
                opacity: 0,
            },
        )?;
        assert_eq!(
            layers_line(&document).as_deref(),
            Some("Layers: 3 (bottom to top)")
        );

        document.set_layer_properties(
            middle,
            LayerProps {
                visible: false,
                opacity: 255,
            },
        )?;
        assert_eq!(
            layers_line(&document).as_deref(),
            Some("Layers: 3, 1 hidden (bottom to top)")
        );

        document.set_layer_properties(
            0,
            LayerProps {
                visible: false,
                opacity: 255,
            },
        )?;
        document.set_layer_properties(
            top,
            LayerProps {
                visible: false,
                opacity: 128,
            },
        )?;
        assert_eq!(
            layers_line(&document).as_deref(),
            Some("Layers: 3, 3 hidden (bottom to top)")
        );

        Ok(())
    }

    #[test]
    fn the_color_profile_and_metadata_are_reported() -> io::Result<()> {
        let photo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/images/metadata/full.jpg");
        let mut file = io::BufReader::new(std::fs::File::open(photo)?);
        let cancel = CancelToken::new();
        let (_, decoded) =
            Registry::builtin().decode(&mut file, Some("jpg"), &Job::new(&cancel))?;
        let report = Info::new(&decoded.document);
        let text = report.text();
        for line in [
            "\nColor profile: sRGB",
            "\nMetadata: EXIF, XMP, Photoshop resources, other blocks\n",
        ] {
            assert!(text.contains(line), "{text}");
        }
        let json = serde_json::to_string(&report)?;
        assert!(json.contains("\"colorProfile\":") && json.contains("\"metadata\":["));
        let plain = Info::new(&Document::new(1, 1)?);
        assert!(!plain.text().contains("Metadata") && !plain.text().contains("profile"));
        Ok(())
    }
}
