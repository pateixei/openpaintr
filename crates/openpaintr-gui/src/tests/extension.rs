//! A format registered only by this test works in the interface, which knows
//! formats through the registry alone.

use std::{io::Write, sync::Arc};

use openpaintr_codecs::{
    Alpha, Capabilities, Choice, Codec, Decoded, Format, Job, Loss, MetadataKinds, OptionKind,
    OptionSpec, Options, Probe, Source,
};

use crate::file_actions::{open_filters, save_formats};

use super::*;

struct Flat;

const FLAT: Format = Format {
    id: "test.flat",
    name_key: "pencil",
    name: "Flat test image",
    extensions: &["flat", "fl"],
    media_type: "image/x-test-flat",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: false,
        blend_modes: false,
        alpha: Alpha::None,
        animation: false,
        lossy: true,
        metadata: MetadataKinds {
            resolution: false,
            color_profile: false,
            exif: false,
            xmp: false,
            iptc: false,
            blocks: openpaintr_codecs::Blocks::None,
        },
        max_side: None,
    },
};

// Translation keys that exist, so that the dialog shows readable text.
const OPTIONS: &[OptionSpec] = &[
    OptionSpec {
        key: "level",
        label_key: "hardness",
        heading_key: Some("tolerance"),
        kind: OptionKind::Integer {
            min: 0,
            max: 100,
            default: 42,
        },
    },
    OptionSpec {
        key: "shade",
        label_key: "blend-mode",
        heading_key: None,
        kind: OptionKind::Choice {
            choices: &[Choice {
                value: "dark",
                label_key: "theme-dark",
            }],
            default: "dark",
        },
    },
    OptionSpec {
        key: "smooth",
        label_key: "contiguous",
        heading_key: None,
        kind: OptionKind::Toggle { default: true },
    },
    OptionSpec {
        key: "background",
        label_key: "secondary-color",
        heading_key: None,
        kind: OptionKind::Color { default: [1, 2, 3] },
    },
];

impl Codec for Flat {
    fn format(&self) -> &Format {
        &FLAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if head.starts_with(b"FLAT") {
            Probe::Certain
        } else {
            Probe::No
        }
    }

    fn decode(&self, _input: &mut dyn Source, _job: &Job) -> io::Result<Decoded> {
        Ok(Decoded {
            document: Document::new(6, 4)?,
            losses: vec![Loss::Animation, Loss::Depth],
        })
    }

    fn options(&self) -> &[OptionSpec] {
        OPTIONS
    }

    fn encode(
        &self,
        _document: &Document,
        _options: &Options,
        output: &mut dyn Write,
        _job: &Job,
    ) -> io::Result<()> {
        output.write_all(b"FLAT")
    }
}

#[test]
fn a_registered_format_appears_in_the_interface() -> io::Result<()> {
    let mut registry = Registry::builtin();
    registry.register(Arc::new(Flat))?;
    let registry = Arc::new(registry);
    let name = tr(FLAT.name_key);

    // Open and import.
    let filters = open_filters(&registry);
    assert!(filters[0].1.starts_with(&["pdn", "png"]), "{filters:?}");
    assert!(filters[0].1.ends_with(&["flat", "fl"]), "{filters:?}");
    assert!(filters.contains(&(name, vec!["flat", "fl"])), "{filters:?}");
    let directory = tempfile::tempdir()?;
    let input = directory.path().join("in.fl");
    std::fs::write(&input, b"FLAT")?;
    let mut driver = TestDriver::new(Document::new(8, 8)?);
    driver.app.formats = Arc::clone(&registry);
    driver.step();
    driver.app.open_path(&driver.ctx, input.clone());
    let _ = driver.app.settle_file_io(&driver.ctx);
    assert_eq!(driver.app.tab().editor.document.dimensions(), (6, 4));
    // What the file lost on opening is said, and not as an error.
    let lost = format!("{} {}", tr("loss.animation"), tr("loss.depth"));
    let opened = format!("{} {lost}", tr("file-opened"));
    assert_eq!(driver.app.notice, Some((opened, false)));
    driver.app.import_layer(&driver.ctx, &input);
    let _ = driver.app.settle_file_io(&driver.ctx);
    assert_eq!(driver.app.notice, Some((lost, false)));
    // It keeps no layers, so it is not a project file.
    assert_eq!(driver.app.tab().project_path, None);

    // Export, not Save.
    let ids = |project| -> Vec<&str> {
        save_formats(&registry, project)
            .map(|codec| codec.format().id)
            .collect()
    };
    assert_eq!(ids(false).first(), Some(&"openpaintr.png"));
    assert_eq!(ids(false).last(), Some(&"test.flat"));
    assert_eq!(ids(true), ["openpaintr.pdn"]);

    // Its dialog: every option, and what the format cannot keep.
    driver.app.tab_mut().editor.add_layer()?;
    let output = directory.path().join("out.flat");
    let format = SaveFormat::new(&registry, "test.flat")?;
    let dialog = save_dialog(
        output.clone(),
        format,
        WritePolicy::CreateNew,
        &driver.app.tab().editor.document,
        &driver.ctx,
    );
    driver.app.save_dialog = Some(dialog);
    let mut shown = Vec::new();
    for _ in 0..6 {
        let frame = driver.step();
        shown = frame
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect();
    }
    for key in [
        "tolerance",
        "hardness",
        "blend-mode",
        "theme-dark",
        "contiguous",
        "secondary-color",
        "loss.layers-merged",
        "loss.transparency-removed",
        "loss.lossy",
    ] {
        let text = tr(key);
        assert!(
            shown.iter().any(|line| line.contains(text)),
            "{key} missing from {shown:?}"
        );
    }
    assert!(shown.iter().any(|line| line.contains(".flat")), "{shown:?}");
    let mut dialog = driver.app.save_dialog.take().expect("dialog");
    dialog.write_to_disk()?;
    assert_eq!(std::fs::read(output)?, b"FLAT");
    Ok(())
}
