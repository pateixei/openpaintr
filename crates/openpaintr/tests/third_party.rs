//! The list of third-party packages that the Credits window shows matches what
//! the program is built from.
//!
//! After changing dependencies, rewrite the list with
//! `OPENPAINTR_UPDATE_THIRD_PARTY=1 cargo test -p openpaintr --test third_party`.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

const UPDATE: &str = "OPENPAINTR_UPDATE_THIRD_PARTY";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

/// One line per package the program links on Linux, itself and the workspace
/// excepted: name, version, license, and where to read about it.
fn inventory() -> String {
    let platform = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--locked", "--offline"])
        .args(["--filter-platform", &platform])
        .current_dir(root())
        .output()
        .expect("run cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Value = serde_json::from_slice(&output.stdout).expect("valid metadata");
    let packages: BTreeMap<_, _> = list(&metadata, "packages")
        .iter()
        .map(|package| (text(package, "id"), package))
        .collect();
    let nodes: BTreeMap<_, _> = list(&metadata["resolve"], "nodes")
        .iter()
        .map(|node| (text(node, "id"), node))
        .collect();
    let members: BTreeSet<_> = list(&metadata, "workspace_members")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let program = members
        .iter()
        .find(|id| text(packages[*id], "name") == "openpaintr")
        .expect("the program");
    let mut seen = BTreeSet::from([*program]);
    let mut pending = vec![*program];
    while let Some(id) = pending.pop() {
        for dependency in list(nodes[id], "deps") {
            // Only what is built into the program: not tests or build scripts.
            let linked = list(dependency, "dep_kinds")
                .iter()
                .any(|kind| kind["kind"].is_null());
            let next = text(dependency, "pkg");
            if linked && seen.insert(next) {
                pending.push(next);
            }
        }
    }
    let lines: BTreeSet<_> = seen
        .into_iter()
        .filter(|id| !members.contains(id))
        .map(|id| {
            let package = packages[id];
            let (name, version) = (text(package, "name"), text(package, "version"));
            let page = package["repository"]
                .as_str()
                .filter(|page| page.starts_with("https://"))
                .map_or_else(|| format!("https://crates.io/crates/{name}"), str::to_owned);
            let license = package["license"]
                .as_str()
                .unwrap_or_else(|| panic!("{name} declares no license"));
            format!("{name}\t{version}\t{license}\t{page}\n")
        })
        .collect();
    lines.into_iter().collect()
}

#[test]
fn the_credits_list_matches_the_dependencies() {
    // The inventory queries the Linux target offline, so its crates are only
    // guaranteed to be in Cargo's local cache on Linux hosts.
    if openpaintr_platform::System::CURRENT != openpaintr_platform::System::Linux {
        return;
    }
    let path = root().join("crates/openpaintr-gui/src/credits/packages.tsv");
    let current = inventory();
    if std::env::var_os(UPDATE).is_some() {
        fs::write(&path, &current).expect("write the list");
    }
    let listed = fs::read_to_string(&path).unwrap_or_default();
    let (listed, current): (BTreeSet<_>, BTreeSet<_>) =
        (listed.lines().collect(), current.lines().collect());
    let added: Vec<_> = current.difference(&listed).collect();
    let removed: Vec<_> = listed.difference(&current).collect();
    assert!(
        added.is_empty() && removed.is_empty(),
        "the credits list is out of date; run with {UPDATE}=1\nadded: {added:#?}\nremoved: {removed:#?}"
    );
}
