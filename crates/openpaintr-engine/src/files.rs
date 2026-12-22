//! How documents are read from files, encoded, and written.

use std::{
    fs,
    io::{self, BufReader, BufWriter, Read, Write},
    path::Path,
    sync::Arc,
};

use openpaintr_codecs::{
    CancelToken, Codec, Job, Loss, Options, Registry, invalid_option, unsupported_format,
};
use openpaintr_core::{Diagnostic, Document, Message};

use super::engine_messages::NOT_A_REGULAR_FILE;

const FILE_TOO_LARGE: Message = Message {
    key: "error.file-too-large",
    text: "The file is too large.",
};

/// Opens a file for reading without blocking, even when the path is a FIFO.
/// Callers check the open file's type before reading it.
pub fn open_nonblocking(path: &Path) -> io::Result<fs::File> {
    openpaintr_platform::open_without_blocking(fs::OpenOptions::new().read(true)).open(path)
}

/// Reads a regular file of at most `max` bytes.
pub fn read_capped(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let file = open_nonblocking(path)?;
    if !file.metadata()?.is_file() {
        return Err(Diagnostic::io(
            io::ErrorKind::InvalidInput,
            NOT_A_REGULAR_FILE,
        ));
    }
    let mut bytes = Vec::new();
    // Read one byte past the cap: the file can grow after it is opened.
    file.take(max.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(Diagnostic::io(io::ErrorKind::FileTooLarge, FILE_TOO_LARGE));
    }
    Ok(bytes)
}

/// The bytes of an ICC profile file (`.icc` or `.icm`), if the program can use
/// the profile. The file is read up to the size a document may hold.
pub fn read_profile(path: &Path) -> io::Result<Vec<u8>> {
    let bytes = read_capped(path, openpaintr_core::MAX_METADATA_BLOCK as u64)?;
    openpaintr_core::check_profile(&bytes)?;
    Ok(bytes)
}

pub fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}

/// A file read as a document.
pub struct Opened {
    pub document: Document,
    /// Whether the format keeps documents, so that the file can be saved back.
    pub project: bool,
    /// The identifier of the format that read the file.
    pub format: String,
    /// What the file held that the document does not.
    pub losses: Vec<Loss>,
}

/// Reads a file with the codec that recognizes it.
pub fn read_document(registry: &Registry, path: &Path) -> io::Result<Opened> {
    let cancel = CancelToken::new();
    read_document_with(registry, path, &Job::new(&cancel))
}

/// Opens `path` without blocking on FIFOs and rejects non-regular files.
fn open_regular(path: &Path) -> io::Result<BufReader<fs::File>> {
    let file = open_nonblocking(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() && !metadata.is_dir() {
        return Err(Diagnostic::io(
            io::ErrorKind::InvalidInput,
            NOT_A_REGULAR_FILE,
        ));
    }
    Ok(BufReader::new(file))
}

/// [`read_document`] under the limits and cancellation of `job`.
pub fn read_document_with(registry: &Registry, path: &Path, job: &Job) -> io::Result<Opened> {
    let mut file = open_regular(path)?;
    let extension = path.extension().and_then(|extension| extension.to_str());
    let (codec, decoded) = registry.decode(&mut file, extension, job)?;
    Ok(Opened {
        document: decoded.document,
        project: codec.format().keeps_document(),
        format: codec.format().id.to_owned(),
        losses: decoded.losses,
    })
}

/// Reads `path` using the specific codec `format_id`, with non-blocking
/// regular-file protection.
pub fn read_document_as(registry: &Registry, path: &Path, format_id: &str) -> io::Result<Opened> {
    let cancel = CancelToken::new();
    let mut file = open_regular(path)?;
    let codec = registry.by_id(format_id).ok_or_else(unsupported_format)?;
    let decoded = codec.decode(&mut file, &Job::new(&cancel))?;
    Ok(Opened {
        document: decoded.document,
        project: codec.format().keeps_document(),
        format: codec.format().id.to_owned(),
        losses: decoded.losses,
    })
}

/// A format to save in, with a value for each of its options.
#[derive(Clone)]
pub struct SaveFormat {
    pub codec: Arc<dyn Codec>,
    pub options: Options,
}

impl SaveFormat {
    /// The format with identifier `id`, at its default options.
    pub fn new(registry: &Registry, id: &str) -> io::Result<Self> {
        let codec = registry.shared(id).ok_or_else(unsupported_format)?;
        Ok(Self::of(codec))
    }

    /// `codec` at its default options.
    pub fn of(codec: Arc<dyn Codec>) -> Self {
        let options = Options::defaults(codec.options());
        Self { codec, options }
    }

    /// Sets an option from its text, as the command line writes it.
    pub fn set_text(&mut self, key: &str, text: &str) -> io::Result<()> {
        let specs = self.codec.options();
        let spec = specs
            .iter()
            .find(|spec| spec.key == key)
            .ok_or_else(invalid_option)?;
        let value = spec.parse(text)?;
        self.options.set(specs, key, value)
    }

    /// The bytes of `document` in this format.
    pub fn encode(&self, document: &Document) -> io::Result<Vec<u8>> {
        let cancel = CancelToken::new();
        self.encode_with(document, &Job::new(&cancel))
    }

    /// [`Self::encode`] until `job` is cancelled.
    pub fn encode_with(&self, document: &Document, job: &Job) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.codec
            .encode(document, &self.options, &mut bytes, job)?;
        job.cancel.check()?;
        Ok(bytes)
    }
}

/// Writes a file of the user's data in one step: it appears complete or not at
/// all. Only its owner may read it.
pub fn atomic_write_bytes(path: &Path, bytes: &[u8], replace: bool) -> io::Result<()> {
    write_through(tempfile::Builder::new(), path, bytes, replace)
}

/// Writes a user image or document file atomically, preserving existing
/// permissions when replacing or applying the user's default file permissions.
pub fn atomic_write_user_file(path: &Path, bytes: &[u8], replace: bool) -> io::Result<()> {
    let mut builder = tempfile::Builder::new();
    match fs::symlink_metadata(path) {
        Ok(_) if !replace => return Err(io::Error::from(io::ErrorKind::AlreadyExists)),
        Ok(meta) if meta.file_type().is_symlink() => {
            let target = fs::canonicalize(path)?;
            let permissions = fs::metadata(&target)?.permissions();
            builder.permissions(permissions);
            return write_through(builder, &target, bytes, true);
        }
        Ok(meta) => {
            builder.permissions(meta.permissions());
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if let Some(permissions) = openpaintr_platform::new_file_permissions() {
                builder.permissions(permissions);
            }
        }
        Err(error) => return Err(error),
    }
    write_through(builder, path, bytes, replace)
}

/// A temporary file kept alive by holding it and removed on drop.
pub struct TempFile {
    file: tempfile::NamedTempFile,
}

impl TempFile {
    pub fn as_file(&self) -> &fs::File {
        self.file.as_file()
    }

    pub fn as_file_mut(&mut self) -> &mut fs::File {
        self.file.as_file_mut()
    }
}

/// Writes `bytes` to a temporary file with the given suffix. Anonymous
/// (no suffix) when `suffix` is empty.
pub fn write_temp_file(bytes: &[u8], suffix: &str) -> io::Result<TempFile> {
    let mut builder = tempfile::Builder::new();
    if !suffix.is_empty() {
        builder.suffix(suffix);
    }
    let mut file = builder.tempfile()?;
    file.write_all(bytes)?;
    Ok(TempFile { file })
}

fn write_through(
    builder: tempfile::Builder,
    path: &Path,
    bytes: &[u8],
    replace: bool,
) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    let parent = parent.unwrap_or(Path::new("."));
    // A missing directory is reported as such, without a temporary file's name.
    std::fs::metadata(parent)?;
    let mut file = builder.tempfile_in(parent)?;
    {
        let mut output = BufWriter::new(file.as_file_mut());
        output.write_all(bytes)?;
        output.flush()?;
    }
    file.as_file().sync_all()?;
    if replace {
        file.persist(path)?;
    } else {
        file.persist_noclobber(path)?;
    }
    openpaintr_platform::sync_dir(parent)?;
    Ok(())
}

/// Like [`atomic_write_bytes`] for a new file with the usual permissions, which
/// the user's mask restricts. An existing file is an error and stays as it is.
pub fn create_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut builder = tempfile::Builder::new();
    if let Some(permissions) = openpaintr_platform::new_file_permissions() {
        builder.permissions(permissions);
    }
    write_through(builder, path, bytes, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_are_capped_and_limited_to_regular_files() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("data");
        fs::write(&path, [b'a'; 8])?;
        assert_eq!(read_capped(&path, 8)?, [b'a'; 8]);
        let error = read_capped(&path, 7).expect_err("oversized");
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
        assert_eq!(error.to_string(), "The file is too large.");

        let pipe = temp.path().join("pipe");
        let mut unreadable = vec![temp.path()];
        if openpaintr_platform::testing::make_fifo(&pipe)? {
            unreadable.push(&pipe);
        }
        // A device that never ends must not be read either.
        unreadable.extend(openpaintr_platform::testing::endless_file());
        for path in unreadable {
            let error = read_capped(path, 8).expect_err("not a regular file");
            // Windows refuses to open a directory as a file, before the check.
            if openpaintr_platform::System::CURRENT == openpaintr_platform::System::Windows
                && path.is_dir()
            {
                assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{path:?}");
                continue;
            }
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{path:?}");
            assert_eq!(error.to_string(), "The path is not a regular file.");
        }
        Ok(())
    }

    #[test]
    fn read_capped_reads_file_at_exact_limit() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let empty = temp.path().join("empty");
        fs::write(&empty, b"")?;
        assert_eq!(read_capped(&empty, 0)?, b"");

        let exact = temp.path().join("exact");
        let content = [b'x'; 16];
        fs::write(&exact, content)?;
        assert_eq!(read_capped(&exact, 16)?, content);
        Ok(())
    }

    #[test]
    fn read_capped_refuses_file_over_limit_with_diagnostic() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("over");
        fs::write(&path, [b'z'; 9])?;
        let error = read_capped(&path, 8).expect_err("oversized");
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
        assert_eq!(error.to_string(), "The file is too large.");
        let diagnostic = error
            .get_ref()
            .and_then(|source| source.downcast_ref::<Diagnostic>())
            .expect("Diagnostic inside io::Error");
        assert_eq!(diagnostic.key(), "error.file-too-large");
        Ok(())
    }

    #[test]
    fn read_capped_refuses_fifo_without_blocking() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let pipe = temp.path().join("pipe");
        if !openpaintr_platform::testing::make_fifo(&pipe)? {
            return Ok(());
        }
        let _file = open_nonblocking(&pipe)?;
        let error = read_capped(&pipe, 8).expect_err("fifo");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "The path is not a regular file.");
        let diagnostic = error
            .get_ref()
            .and_then(|source| source.downcast_ref::<Diagnostic>())
            .expect("Diagnostic inside io::Error");
        assert_eq!(diagnostic.key(), "error.not-a-regular-file");
        Ok(())
    }

    #[test]
    fn file_too_large_message_matches_english_catalog() {
        let catalog: std::collections::BTreeMap<String, String> =
            serde_json::from_str(include_str!("../../../translations/en-us.json"))
                .expect("valid catalog");
        assert_eq!(
            catalog.get(FILE_TOO_LARGE.key).map(String::as_str),
            Some(FILE_TOO_LARGE.text),
        );
    }

    #[test]
    fn atomic_write_user_file_replaces_absolute_symlink_target() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = fs::canonicalize(temp.path())?;
        let target = root.join("target");
        let link = root.join("link");
        fs::write(&target, b"original")?;
        if !openpaintr_platform::testing::set_mode(&target, 0o640)? {
            return Ok(());
        }
        if !openpaintr_platform::testing::make_symlink(&target, &link)? {
            return Ok(());
        }
        let permissions = fs::metadata(&target)?.permissions();

        atomic_write_user_file(&link, b"replacement", true)?;

        assert_eq!(fs::read(&target)?, b"replacement");
        assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
        assert_eq!(fs::metadata(&target)?.permissions(), permissions);
        Ok(())
    }

    #[test]
    fn atomic_write_user_file_resolves_relative_symlink_target() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = fs::canonicalize(temp.path())?;
        let link_dir = root.join("links");
        let target_dir = root.join("targets");
        fs::create_dir(&link_dir)?;
        fs::create_dir(&target_dir)?;
        let target = target_dir.join("target");
        let link = link_dir.join("link");
        fs::write(&target, b"original")?;
        if !openpaintr_platform::testing::make_symlink(Path::new("../targets/target"), &link)? {
            return Ok(());
        }

        atomic_write_user_file(&link, b"replacement", true)?;

        assert_eq!(fs::read(&target)?, b"replacement");
        assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
        Ok(())
    }

    #[test]
    fn atomic_write_user_file_leaves_broken_symlink_intact() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = fs::canonicalize(temp.path())?;
        let target = root.join("missing");
        let link = root.join("broken");
        if !openpaintr_platform::testing::make_symlink(&target, &link)? {
            return Ok(());
        }

        atomic_write_user_file(&link, b"replacement", true)
            .expect_err("broken symlink must not be replaced");

        assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
        assert_eq!(fs::read_link(&link)?, target);
        assert!(!target.exists());
        Ok(())
    }

    #[test]
    fn atomic_write_user_file_does_not_replace_symlinks_without_replace() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = fs::canonicalize(temp.path())?;
        let target = root.join("target");
        let missing = root.join("missing");
        let link = root.join("link");
        let broken = root.join("broken");
        fs::write(&target, b"original")?;
        if !openpaintr_platform::testing::make_symlink(&target, &link)? {
            return Ok(());
        }
        if !openpaintr_platform::testing::make_symlink(&missing, &broken)? {
            return Ok(());
        }

        for link in [&link, &broken] {
            let error = atomic_write_user_file(link, b"replacement", false)
                .expect_err("existing symlink must not be replaced");
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
            assert!(fs::symlink_metadata(link)?.file_type().is_symlink());
        }
        assert_eq!(fs::read_link(&link)?, target);
        assert_eq!(fs::read_link(&broken)?, missing);
        assert_eq!(fs::read(&target)?, b"original");
        assert!(!missing.exists());
        Ok(())
    }
}
