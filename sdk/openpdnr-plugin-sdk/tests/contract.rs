//! The SDK's WIT file is the frozen 1.0 contract, byte for byte.

use std::{fs, path::Path};

fn read(relative: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    fs::read(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

#[test]
fn the_sdk_wit_is_identical_to_the_prototype() {
    assert_eq!(
        read("wit/operation.wit"),
        read("../../prototypes/operation-registry/wit/operation.wit")
    );
}

#[test]
fn the_sdk_wit_is_identical_to_the_host_copy() {
    assert_eq!(
        read("wit/operation.wit"),
        read("../../crates/openpaintr-plugins/wit/operation.wit")
    );
}
