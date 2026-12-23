#![no_main]

use std::io::Cursor;

use libfuzzer_sys::fuzz_target;
use openpaintr_codecs::{CancelToken, Job, ReadLimits, Registry};

const MAX_INPUT_BYTES: usize = 64 * 1024;
const MAX_FILE_BYTES: u64 = 64 * 1024;
const MAX_PIXELS: u64 = 256 * 256;
const MAX_SIDE: u32 = 256;

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_INPUT_BYTES {
        return;
    }

    // `default()` is an empty registry; `builtin()` exercises sniffing and
    // every registered decoder through the same public entry point as the app.
    let registry = Registry::builtin();
    let cancel = CancelToken::new();
    let job = Job {
        limits: ReadLimits {
            max_pixels: MAX_PIXELS,
            max_side: MAX_SIDE,
            max_bytes: MAX_FILE_BYTES,
        },
        ..Job::new(&cancel)
    };
    let _ = registry.decode(&mut Cursor::new(data), None, &job);
});
