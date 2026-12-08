use std::{fs, path::Path};

#[test]
fn the_wit_copy_is_identical_to_the_prototype() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let crate_wit = fs::read(crate_dir.join("wit/operation.wit")).expect("read crate wit");
    let proto_wit =
        fs::read(crate_dir.join("../../prototypes/operation-registry/wit/operation.wit"))
            .expect("read prototype wit");
    assert_eq!(crate_wit, proto_wit);
}
