//! `plugin check` and `plugin pack` on the SDK test packages.

use crate::common;

use openpaintr_plugins::{check_directory, check_file, pack_directory, package::read_entries};

#[test]
fn a_valid_package_has_no_problems() {
    let (_dir, path) = common::sdk_package("invert-colors");
    assert_eq!(check_file(&path), Vec::new());
}

#[test]
fn a_package_with_a_forbidden_import_is_refused_by_name() {
    let (_dir, path) = common::sdk_package("misbehaving-imports-fs");
    let problems = check_file(&path);
    assert!(
        problems.iter().any(|problem| {
            problem.location == "plugin.wasm"
                && problem.message.starts_with("imports wasi:")
                && problem.message.ends_with("which a package may not use")
        }),
        "{problems:?}"
    );
}

#[test]
fn a_package_that_loops_passes_the_static_checks() {
    // Behavior is found by running the package (`plugin test`), not by checking it.
    let (_dir, path) = common::sdk_package("misbehaving-loop");
    assert_eq!(check_file(&path), Vec::new());
}

#[test]
fn a_directory_packs_to_the_default_name_and_the_same_bytes_each_time() {
    let (_dir, root) = common::sdk_directory("invert-colors");
    let first = pack_directory(&root).expect("packs");
    let second = pack_directory(&root).expect("packs again");
    assert_eq!(
        first.file_name,
        "org.example.invert-colors-1.0.0.openpdnr-plugin"
    );
    assert_eq!(first.bytes, second.bytes);

    let out = tempfile::tempdir().expect("tempdir");
    let path = out.path().join(&first.file_name);
    std::fs::write(&path, &first.bytes).expect("write archive");
    let names: Vec<_> = read_entries(&path)
        .expect("reads back")
        .into_keys()
        .collect();
    assert_eq!(
        names,
        ["i18n/en-us.json", "manifest.json", "plugin.wasm", "ui.json"]
    );
    assert_eq!(check_file(&path), Vec::new());
}

#[test]
fn a_directory_with_a_broken_interface_is_not_packed() {
    let (_dir, root) = common::sdk_directory("invert-colors");
    std::fs::write(root.join("ui.json"), "{}").expect("break ui.json");
    let problems = pack_directory(&root).expect_err("refused");
    assert!(
        problems.iter().any(|problem| problem.location == "ui.json"),
        "{problems:?}"
    );
    assert!(
        check_directory(&root)
            .iter()
            .any(|problem| problem.location == "ui.json")
    );
}

#[test]
fn far_mirror_and_row_diffusion_check_and_pack_cleanly() {
    for (name, expected_file) in [
        ("far-mirror", "org.example.far-mirror-1.0.0.openpdnr-plugin"),
        (
            "row-diffusion",
            "org.example.row-diffusion-1.0.0.openpdnr-plugin",
        ),
    ] {
        let (_dir, root) = common::sdk_directory(name);
        assert_eq!(check_directory(&root), Vec::new(), "{name} check_directory");
        let packed = pack_directory(&root).expect("packs");
        assert_eq!(packed.file_name, expected_file);

        let out = tempfile::tempdir().expect("tempdir");
        let path = out.path().join(&packed.file_name);
        std::fs::write(&path, &packed.bytes).expect("write archive");
        assert_eq!(check_file(&path), Vec::new(), "{name} check_file");
    }
}
