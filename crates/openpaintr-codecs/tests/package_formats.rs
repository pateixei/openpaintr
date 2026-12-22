//! Packaging must offer every file format in the built-in codec registry.

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

use openpaintr_codecs::Registry;

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn package_file_associations_match_the_builtin_registry() -> io::Result<()> {
    let registry = Registry::builtin();
    // Paint.NET is part of core as well as the built-in registry. Including it
    // explicitly keeps this packaging check tied to both sources of formats.
    let extensions: BTreeSet<String> = registry
        .codecs()
        .flat_map(|codec| {
            codec
                .format()
                .extensions
                .iter()
                .map(|extension| (*extension).to_owned())
        })
        .chain(std::iter::once("pdn".to_owned()))
        .collect();
    assert!(!extensions.is_empty(), "the built-in registry is empty");

    let root = repository_root();
    let wxs = fs::read_to_string(root.join("packaging/windows/openpaintr.wxs"))?;
    let mime_xml = fs::read_to_string(root.join("packaging/openpaintr.xml"))?;
    let desktop = fs::read_to_string(root.join("packaging/openpaintr.desktop"))?;

    for extension in &extensions {
        let capability = format!(
            "Key=\"Software\\OpenPaintR\\Capabilities\\FileAssociations\" Name=\".{extension}\" Type=\"string\" Value=\"OpenPaintR.Image\""
        );
        assert!(
            wxs.contains(&capability),
            "Windows Capabilities/FileAssociations is missing .{extension}"
        );

        let class_association = format!(
            "<RegistryValue Root=\"HKLM\" Key=\"Software\\Classes\\.{extension}\\OpenWithProgids\" Name=\"OpenPaintR.Image\" Type=\"string\" Value=\"\" />"
        );
        assert!(
            wxs.contains(&class_association),
            "Windows ProgId/class association is missing .{extension}"
        );

        let default_association =
            format!("Key=\"Software\\Classes\\.{extension}\" Type=\"string\"");
        assert!(
            !wxs.contains(&default_association),
            "Windows must not write a user default for .{extension}"
        );

        let glob = format!("pattern=\"*.{extension}\"");
        assert!(
            mime_xml.contains(&glob),
            "shared-mime-info is missing *.{extension}"
        );
    }

    let declared_mime_types: BTreeSet<&str> = mime_xml
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("<mime-type type=\"")?
                .split('"')
                .next()
        })
        .collect();
    let desktop_mime_types: BTreeSet<&str> = desktop
        .lines()
        .find_map(|line| line.strip_prefix("MimeType="))
        .expect("desktop entry has no MimeType")
        .split(';')
        .filter(|mime_type| !mime_type.is_empty())
        .collect();

    for codec in registry.codecs() {
        let format = codec.format();
        assert!(
            declared_mime_types.contains(format.media_type),
            "shared-mime-info is missing {}",
            format.media_type
        );
        assert!(
            desktop_mime_types.contains(format.media_type),
            "desktop entry is missing {}",
            format.media_type
        );
    }
    for mime_type in declared_mime_types {
        assert!(
            desktop_mime_types.contains(mime_type),
            "desktop entry does not cover {mime_type} declared in openpaintr.xml"
        );
    }

    Ok(())
}
