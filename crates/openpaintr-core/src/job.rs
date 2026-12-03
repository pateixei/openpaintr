//! What bounds and interrupts the reading and writing of documents.

use std::{
    io,
    sync::atomic::{AtomicU32, Ordering},
};

use crate::{Diagnostic, diagnostic::msg};

/// Largest image file read whole into memory.
pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// A request to stop work in progress, which another thread may set.
#[derive(Debug, Default)]
pub struct CancelToken(AtomicU32);

impl CancelToken {
    pub const fn new() -> Self {
        Self(AtomicU32::new(0))
    }

    pub fn cancel(&self) {
        self.0.store(1, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed) != 0
    }

    /// The error that stops cancelled work.
    pub fn check(&self) -> io::Result<()> {
        if self.is_cancelled() {
            // Not `Interrupted`, which readers and writers retry.
            return Err(Diagnostic::io(io::ErrorKind::Other, msg::CANCELLED));
        }
        Ok(())
    }

    /// The flag that codecs of JFLib poll.
    pub fn flag(&self) -> &AtomicU32 {
        &self.0
    }
}

/// Limits on a file to read, beneath the application's own, which always apply:
/// these can only be stricter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadLimits {
    /// Pixels across all layers.
    pub max_pixels: u64,
    /// Width and height.
    pub max_side: u32,
    /// Bytes of the file.
    pub max_bytes: u64,
}

impl Default for ReadLimits {
    fn default() -> Self {
        Self {
            max_pixels: u64::MAX,
            max_side: u32::MAX,
            max_bytes: u64::MAX,
        }
    }
}

impl ReadLimits {
    /// Checks an image about to be decoded.
    pub fn check_image(&self, width: u32, height: u32, layers: usize) -> io::Result<()> {
        let pixels = u64::from(width) * u64::from(height);
        let total = pixels.saturating_mul(layers as u64);
        if width > self.max_side || height > self.max_side || total > self.max_pixels {
            return Err(crate::image_too_large());
        }
        Ok(())
    }

    /// Reads the whole of `input`, of at most `limit` bytes or these limits'.
    pub(crate) fn read(
        &self,
        input: impl io::Read,
        limit: u64,
        too_large: crate::Message,
    ) -> io::Result<Vec<u8>> {
        use io::Read as _;
        let limit = limit.min(self.max_bytes);
        let mut bytes = Vec::new();
        // Read one byte past the cap: the file can grow while it is read.
        input
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(Diagnostic::io(io::ErrorKind::InvalidData, too_large));
        }
        Ok(bytes)
    }

    /// Reads a whole file, of at most [`MAX_FILE_BYTES`] or these limits'.
    pub fn read_file(&self, input: impl io::Read) -> io::Result<Vec<u8>> {
        self.read(input, MAX_FILE_BYTES, msg::FILE_TOO_LARGE)
    }

    /// Checks the length of a seekable input, and leaves it where it was.
    pub(crate) fn check_length(&self, input: &mut impl io::Seek) -> io::Result<()> {
        let limit = self.max_bytes.min(MAX_FILE_BYTES);
        let start = input.stream_position()?;
        let end = input.seek(io::SeekFrom::End(0))?;
        input.seek(io::SeekFrom::Start(start))?;
        if end.saturating_sub(start) > limit {
            return Err(Diagnostic::io(
                io::ErrorKind::InvalidData,
                msg::FILE_TOO_LARGE,
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeSeek {
        pos: u64,
        len: u64,
    }

    impl io::Seek for FakeSeek {
        fn seek(&mut self, style: io::SeekFrom) -> io::Result<u64> {
            self.pos = match style {
                io::SeekFrom::Start(n) => n,
                io::SeekFrom::End(n) => self.len.saturating_add_signed(n),
                io::SeekFrom::Current(n) => self.pos.saturating_add_signed(n),
            };
            Ok(self.pos)
        }
    }

    #[test]
    fn check_length_enforces_max_file_bytes_even_when_limit_is_u64_max() {
        let limits = ReadLimits::default();
        assert_eq!(limits.max_bytes, u64::MAX);
        let mut ok_stream = FakeSeek {
            pos: 0,
            len: MAX_FILE_BYTES,
        };
        assert!(limits.check_length(&mut ok_stream).is_ok());

        let mut oversize = FakeSeek {
            pos: 0,
            len: MAX_FILE_BYTES + 1,
        };
        let err = limits.check_length(&mut oversize).expect_err("oversize");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let diag = err
            .get_ref()
            .and_then(|e| e.downcast_ref::<Diagnostic>())
            .expect("diagnostic");
        assert_eq!(diag.key(), "error.file-too-large");
    }
}
