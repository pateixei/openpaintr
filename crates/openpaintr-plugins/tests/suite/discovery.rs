//! Finding packages in several directories, and the collision rules.

use crate::common;

use std::{fs, io};

use openpaintr_plugins::discovery::{Location, Search, discover};

fn search(dir: &std::path::Path, location: Location) -> Search {
    Search {
        dir: dir.to_path_buf(),
        location,
    }
}

fn loaded_ids(discovery: &openpaintr_plugins::discovery::Discovery) -> Vec<String> {
    let mut ids: Vec<String> = discovery
        .loaded
        .iter()
        .filter(|provider| provider.location() != Location::BuiltIn)
        .map(|provider| provider.id().to_owned())
        .collect();
    ids.sort();
    ids
}

fn refusal_keys(discovery: &openpaintr_plugins::discovery::Discovery) -> Vec<&'static str> {
    let mut keys: Vec<&'static str> = discovery
        .refused
        .iter()
        .filter_map(|refusal| common::diagnostic_key(&refusal.error))
        .collect();
    keys.sort();
    keys
}

#[test]
fn a_valid_package_loads_and_a_broken_one_does_not_stop_the_others() -> io::Result<()> {
    let wasm = b"\0asm".to_vec();
    let system = tempfile::tempdir()?;
    common::package_file(
        system.path(),
        "a.openpdnr-plugin",
        "org.example.a",
        "1.0.0",
        &wasm,
    );
    fs::write(system.path().join("broken.openpdnr-plugin"), b"not a zip")?;

    let discovery = discover(&[search(system.path(), Location::System)]);
    assert_eq!(loaded_ids(&discovery), vec!["org.example.a"]);
    assert_eq!(refusal_keys(&discovery), vec!["plugin-error-package"]);
    Ok(())
}

#[test]
fn packages_sharing_an_id_in_one_directory_are_all_refused() -> io::Result<()> {
    let wasm = b"\0asm".to_vec();
    let system = tempfile::tempdir()?;
    common::package_file(
        system.path(),
        "one.openpdnr-plugin",
        "org.example.same",
        "1.0.0",
        &wasm,
    );
    common::package_file(
        system.path(),
        "two.openpdnr-plugin",
        "org.example.same",
        "1.0.0",
        &wasm,
    );

    let discovery = discover(&[search(system.path(), Location::System)]);
    assert!(loaded_ids(&discovery).is_empty());
    assert_eq!(
        refusal_keys(&discovery),
        vec!["plugin-error-collision", "plugin-error-collision"]
    );
    Ok(())
}

#[test]
fn a_newer_user_package_needs_confirmation_and_an_older_one_collides() -> io::Result<()> {
    let wasm = b"\0asm".to_vec();
    let system = tempfile::tempdir()?;
    let user = tempfile::tempdir()?;
    common::package_file(
        system.path(),
        "s.openpdnr-plugin",
        "org.example.shared",
        "1.0.0",
        &wasm,
    );
    common::package_file(
        user.path(),
        "newer.openpdnr-plugin",
        "org.example.shared",
        "2.0.0",
        &wasm,
    );

    let discovery = discover(&[
        search(system.path(), Location::System),
        search(user.path(), Location::User),
    ]);
    assert_eq!(loaded_ids(&discovery), vec!["org.example.shared"]);
    assert_eq!(
        refusal_keys(&discovery),
        vec!["plugin-error-override-unconfirmed"]
    );

    let older = tempfile::tempdir()?;
    common::package_file(
        older.path(),
        "older.openpdnr-plugin",
        "org.example.shared",
        "0.9.0",
        &wasm,
    );
    let discovery = discover(&[
        search(system.path(), Location::System),
        search(older.path(), Location::User),
    ]);
    assert_eq!(refusal_keys(&discovery), vec!["plugin-error-collision"]);
    Ok(())
}

#[test]
fn an_explicit_directory_replaces_the_search_list() -> io::Result<()> {
    let wasm = b"\0asm".to_vec();
    let system = tempfile::tempdir()?;
    let explicit = tempfile::tempdir()?;
    common::package_file(
        system.path(),
        "s.openpdnr-plugin",
        "org.example.system",
        "1.0.0",
        &wasm,
    );
    common::package_file(
        explicit.path(),
        "e.openpdnr-plugin",
        "org.example.explicit",
        "1.0.0",
        &wasm,
    );

    let discovery = discover(&[search(explicit.path(), Location::Explicit)]);
    assert_eq!(loaded_ids(&discovery), vec!["org.example.explicit"]);
    Ok(())
}

#[test]
fn a_missing_directory_is_not_an_error() -> io::Result<()> {
    let parent = tempfile::tempdir()?;
    let discovery = discover(&[search(&parent.path().join("absent"), Location::User)]);
    assert!(loaded_ids(&discovery).is_empty());
    assert!(discovery.refused.is_empty());
    Ok(())
}
