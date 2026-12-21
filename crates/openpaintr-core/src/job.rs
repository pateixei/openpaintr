//! What bounds and interrupts the reading and writing of documents.

use std::{
    io,
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicU32, Ordering},
    },
};

use crate::{Diagnostic, diagnostic::msg};

/// Largest image file read whole into memory.
pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug)]
struct CancelNode {
    flag: AtomicU32,
    children: Mutex<Vec<Weak<CancelNode>>>,
}

/// A request to stop work in progress, which another thread may set.
///
/// Cloning a token shares its cancellation state; [`Self::child`] creates a
/// derived token that is cancelled when any ancestor or the child itself is
/// cancelled, without cancelling any ancestor.
#[derive(Clone, Debug)]
pub struct CancelToken(Arc<CancelNode>);

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelToken {
    pub fn new() -> Self {
        Self(Arc::new(CancelNode {
            flag: AtomicU32::new(0),
            children: Mutex::new(Vec::new()),
        }))
    }

    /// Creates a child token cancelled when either `self` (or any ancestor of
    /// `self`) or the child is cancelled. Cancelling the child leaves `self`
    /// untouched.
    pub fn child(&self) -> Self {
        let child = Arc::new(CancelNode {
            flag: AtomicU32::new(0),
            children: Mutex::new(Vec::new()),
        });
        let mut guard = self
            .0
            .children
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.0.flag.load(Ordering::Acquire) != 0 {
            child.flag.store(1, Ordering::Release);
            return Self(child);
        }
        guard.retain(|weak| weak.strong_count() > 0);
        guard.push(Arc::downgrade(&child));
        Self(child)
    }

    pub fn cancel(&self) {
        let mut stack = vec![Arc::clone(&self.0)];
        while let Some(node) = stack.pop() {
            if node.flag.swap(1, Ordering::AcqRel) != 0 {
                continue;
            }
            let children = {
                let mut guard = node.children.lock().unwrap_or_else(PoisonError::into_inner);
                std::mem::take(&mut *guard)
            };
            for weak in children {
                if let Some(child) = weak.upgrade() {
                    stack.push(child);
                }
            }
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.flag.load(Ordering::Acquire) != 0
    }

    /// The error returned when work is cancelled.
    pub fn cancelled_error() -> io::Error {
        // Not `Interrupted`, which readers and writers retry.
        Diagnostic::io(io::ErrorKind::Other, msg::CANCELLED)
    }

    /// The error that stops cancelled work.
    pub fn check(&self) -> io::Result<()> {
        if self.is_cancelled() {
            return Err(Self::cancelled_error());
        }
        Ok(())
    }

    /// The flag that codecs of JFLib poll. Parent cancellations cascade into
    /// child flags as well.
    pub fn flag(&self) -> &AtomicU32 {
        &self.0.flag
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

    #[test]
    fn cancel_token_clone_shares_state_and_child_isolates_parent() {
        let parent = CancelToken::new();
        let clone = parent.clone();
        let child = parent.child();

        assert!(!parent.is_cancelled());
        assert!(!clone.is_cancelled());
        assert!(!child.is_cancelled());

        child.cancel();
        assert!(child.is_cancelled());
        assert!(
            !parent.is_cancelled(),
            "cancelling child must not cancel parent"
        );
        assert!(!clone.is_cancelled());

        let child2 = parent.child();
        let grandchild = child2.child();
        assert_eq!(grandchild.flag().load(Ordering::Relaxed), 0);

        parent.cancel();
        assert!(clone.is_cancelled());
        assert!(
            child2.is_cancelled(),
            "cancelling parent must cancel existing child"
        );
        assert!(
            grandchild.is_cancelled(),
            "cancelling root must cascade through multi-level children"
        );
        assert_eq!(
            grandchild.flag().load(Ordering::Relaxed),
            1,
            "raw flag() on descendant must reflect ancestor cancellation for JFLib"
        );
        assert!(
            parent.child().is_cancelled(),
            "child created from cancelled parent starts cancelled"
        );
        assert_eq!(parent.child().flag().load(Ordering::Relaxed), 1);
    }

    #[test]
    fn cancelled_error_is_other_diagnostic_not_interrupted() {
        let err = CancelToken::cancelled_error();
        assert_eq!(err.kind(), io::ErrorKind::Other);
        assert_ne!(err.kind(), io::ErrorKind::Interrupted);
        let diag = err
            .get_ref()
            .and_then(|e| e.downcast_ref::<Diagnostic>())
            .expect("diagnostic");
        assert_eq!(diag.key(), "error.cancelled");

        let token = CancelToken::new();
        token.cancel();
        let checked = token.check().expect_err("cancelled");
        assert_eq!(checked.kind(), io::ErrorKind::Other);
        let diag = checked
            .get_ref()
            .and_then(|e| e.downcast_ref::<Diagnostic>())
            .expect("diagnostic");
        assert_eq!(diag.key(), "error.cancelled");
    }
}
