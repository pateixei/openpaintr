//! The codecs there are, and the one for each file.

use std::{
    io::{self, Read as _, SeekFrom},
    sync::Arc,
};

use crate::{
    BmpCodec, Codec, DdsCodec, Decoded, GifCodec, Job, JpegCodec, JxlCodec, JxrCodec, PdnCodec,
    PngCodec, Probe, Source, TgaCodec, TiffCodec, WebpCodec, unsupported_format,
};

/// Bytes that codecs see to recognize a file.
const HEAD: u64 = 64;

/// The available formats, in the order in which they are offered.
#[derive(Clone, Default)]
pub struct Registry {
    codecs: Vec<Arc<dyn Codec>>,
}

impl Registry {
    /// A registry without formats.
    pub fn empty() -> Self {
        Self::default()
    }

    /// The formats that come with the program.
    pub fn builtin() -> Self {
        Self {
            codecs: vec![
                Arc::new(PdnCodec),
                Arc::new(PngCodec),
                Arc::new(JpegCodec),
                Arc::new(BmpCodec),
                Arc::new(TgaCodec),
                Arc::new(TiffCodec),
                Arc::new(GifCodec),
                Arc::new(WebpCodec),
                Arc::new(DdsCodec),
                Arc::new(JxlCodec),
                Arc::new(JxrCodec),
            ],
        }
    }

    /// Adds a format, whose identifier no other may have.
    pub fn register(&mut self, codec: Arc<dyn Codec>) -> io::Result<()> {
        if self.by_id(codec.format().id).is_some() {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        self.codecs.push(codec);
        Ok(())
    }

    pub fn codecs(&self) -> impl Iterator<Item = &dyn Codec> {
        self.codecs.iter().map(Arc::as_ref)
    }

    /// The formats that open files.
    pub fn readable(&self) -> impl Iterator<Item = &dyn Codec> {
        self.codecs()
            .filter(|codec| codec.format().capabilities.read)
    }

    /// The formats that save files.
    pub fn writable(&self) -> impl Iterator<Item = &dyn Codec> {
        self.codecs()
            .filter(|codec| codec.format().capabilities.write)
    }

    pub fn by_id(&self, id: &str) -> Option<&dyn Codec> {
        self.codecs().find(|codec| codec.format().id == id)
    }

    /// A codec to keep, as a save in progress does.
    pub fn shared(&self, id: &str) -> Option<Arc<dyn Codec>> {
        self.codecs
            .iter()
            .find(|codec| codec.format().id == id)
            .cloned()
    }

    /// The first format with files that end in `extension`.
    pub fn by_extension(&self, extension: &str) -> Option<&dyn Codec> {
        self.codecs()
            .find(|codec| codec.format().has_extension(extension))
    }

    /// The codec that reads a file beginning with `head`. The contents decide;
    /// `extension` breaks ties, and identifies formats without a signature.
    pub fn detect(&self, head: &[u8], extension: Option<&str>) -> io::Result<&dyn Codec> {
        let named = |codec: &dyn Codec| {
            extension.is_some_and(|extension| codec.format().has_extension(extension))
        };
        let candidates: Vec<_> = self
            .readable()
            .map(|codec| (codec.probe(head), codec))
            .collect();
        let of = |probe: Probe| {
            candidates
                .iter()
                .filter(move |(found, _)| *found == probe)
                .map(|(_, codec)| *codec)
        };
        of(Probe::Certain)
            .find(|codec| named(*codec))
            .or_else(|| of(Probe::Certain).next())
            .or_else(|| of(Probe::Possible).find(|codec| named(*codec)))
            .ok_or_else(unsupported_format)
    }

    /// Reads a file from its current position with the codec that recognizes it.
    pub fn decode(
        &self,
        input: &mut dyn Source,
        extension: Option<&str>,
        job: &Job,
    ) -> io::Result<(&dyn Codec, Decoded)> {
        job.cancel.check()?;
        let start = input.stream_position()?;
        let mut head = Vec::new();
        (&mut *input).take(HEAD).read_to_end(&mut head)?;
        input.seek(SeekFrom::Start(start))?;
        let codec = self.detect(&head, extension)?;
        let decoded = codec.decode(input, job)?;
        // A codec that could not stop midway: its result is not wanted.
        job.cancel.check()?;
        Ok((codec, decoded))
    }
}
