#![no_main]

use std::io::Cursor;

use libfuzzer_sys::fuzz_target;
use openpaintr_core::{CancelToken, Document, ReadLimits};

const MAX_INPUT_BYTES: usize = 64 * 1024;
const MAX_FILE_BYTES: u64 = 64 * 1024;
const MAX_PIXELS: u64 = 256 * 256;
const MAX_SIDE: u32 = 256;

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_INPUT_BYTES {
        return;
    }

    let limits = ReadLimits {
        max_pixels: MAX_PIXELS,
        max_side: MAX_SIDE,
        max_bytes: MAX_FILE_BYTES,
    };
    let cancel = CancelToken::new();
    let _ = Document::read_pdn_within(Cursor::new(data), &limits, &cancel);
});
