#![no_main]

use libfuzzer_sys::fuzz_target;
use openpaintr_core::check_profile;

const MAX_INPUT_BYTES: usize = 64 * 1024;

fuzz_target!(|data: &[u8]| {
    if data.len() <= MAX_INPUT_BYTES {
        let _ = check_profile(data);
    }
});
