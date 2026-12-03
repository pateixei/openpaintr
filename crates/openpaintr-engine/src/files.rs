//! How documents are read from files, encoded, and written.

use std::{
    fs,
    io::{self, BufReader, BufWriter, Write},
    path::Path,
    sync::Arc,
};

use openpaintr_codecs::{
    CancelToken, Codec, Job, Loss, Options, Registry, invalid_option, unsupported_format,
};
use openpaintr_core::{Diagnostic, Document};

use super::engine_messages::NOT_A_REGULAR_FILE;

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

/// [`read_document`] under the limits and cancellation of `job`.
pub fn read_document_with(registry: &Registry, path: &Path, job: &Job) -> io::Result<Opened> {
    let file =
        openpaintr_platform::open_without_blocking(fs::OpenOptions::new().read(true)).open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() && !metadata.is_dir() {
        return Err(Diagnostic::io(
            io::ErrorKind::InvalidInput,
            NOT_A_REGULAR_FILE,
        ));
    }
    let mut file = BufReader::new(file);
    let extension = path.extension().and_then(|extension| extension.to_str());
    let (codec, decoded) = registry.decode(&mut file, extension, job)?;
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
    let permissions = match fs::symlink_metadata(path) {
        Ok(meta) if replace => Some(meta.permissions()),
        Ok(_) => return Err(io::Error::from(io::ErrorKind::AlreadyExists)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            openpaintr_platform::new_file_permissions()
        }
        Err(error) => return Err(error),
    };
    if let Some(permissions) = permissions {
        builder.permissions(permissions);
    }
    write_through(builder, path, bytes, replace)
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
