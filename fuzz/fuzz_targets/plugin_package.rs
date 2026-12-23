#![no_main]

use libfuzzer_sys::fuzz_target;
use openpaintr_plugins::{check::check_entries, package::read_entries_from_bytes};

const MAX_INPUT_BYTES: usize = 256 * 1024;

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_INPUT_BYTES {
        return;
    }

    // Archive reading applies the package's entry, ratio, and total-size
    // limits. `check_entries` parses metadata and statically compiles/inspects
    // Wasm; it never instantiates a component or executes guest code.
    if let Ok(entries) = read_entries_from_bytes(data) {
        let _ = check_entries(&entries);
    }
});
