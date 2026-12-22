use std::{
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
};

use openpaintr_codecs::{CancelToken, Job, ReadLimits, Registry};
use openpaintr_core::{Diagnostic, Pixel};
#[cfg(target_os = "linux")]
use url::Url;

use openpaintr_engine::files::open_nonblocking;

use crate::{i18n::text as tr, selection::Point};

/// Largest image taken from the clipboard or from a copied file.
pub(crate) const MAX_IMAGE_BYTES: u64 = 512 * 1024 * 1024;

#[cfg(not(target_os = "linux"))]
/// The clipboard behavior shared by systems without a dedicated reader.
pub(crate) struct SystemClipboard;

#[cfg(not(target_os = "linux"))]
impl SystemClipboard {
    pub(crate) fn new() -> Self {
        Self
    }

    pub(crate) fn attach_window(&mut self, _window: &eframe::CreationContext<'_>) {}

    pub(crate) fn poll(&mut self) {}

    pub(crate) fn supersede_selection(&mut self) {}

    pub(crate) fn get_image(&mut self) -> io::Result<Option<(Point, Vec<Pixel>)>> {
        Ok(None)
    }

    /// The image file that a file manager copied, when the clipboard holds no
    /// image itself.
    pub(crate) fn image_from_files(
        &mut self,
        system: &mut arboard::Clipboard,
    ) -> io::Result<Option<(Point, Vec<Pixel>)>> {
        let Ok(paths) = system.get().file_list() else {
            return Ok(None);
        };
        read_image_files(&paths)
    }
}

#[cfg(not(target_os = "linux"))]
/// The graphics interface of the native renderer. `WGPU_BACKEND` overrides it,
/// to diagnose a driver.
pub(crate) fn graphics_instance() -> wgpu::InstanceDescriptor {
    let mut backend_options = wgpu::BackendOptions::from_env_or_default();
    backend_options.dx12.presentation_system = wgpu::wgt::Dx12SwapchainKind::from_env()
        .unwrap_or(wgpu::wgt::Dx12SwapchainKind::DxgiFromVisual);
    wgpu::InstanceDescriptor {
        backends: wgpu::Backends::from_env()
            .unwrap_or(wgpu::Backends::DX12 | wgpu::Backends::METAL),
        flags: wgpu::InstanceFlags::from_build_config().with_env(),
        backend_options,
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
    }
}

#[cfg(not(target_os = "linux"))]
/// File dialogs on systems whose native dialog matcher is case-insensitive.
pub(crate) fn dialog_pattern(extension: &str) -> String {
    extension.to_owned()
}

#[cfg(target_os = "linux")]
/// The desktop portal and GTK match patterns case by case, so each letter
/// stands for both cases: `PHOTO.JPG` is listed with the `jpg` files.
pub(crate) fn dialog_pattern_case_insensitive(extension: &str) -> String {
    extension
        .chars()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// Reads the one image file a file manager copied, when the clipboard holds
/// no image itself. Multiple files are not an image paste.
pub(crate) fn read_image_files(paths: &[PathBuf]) -> io::Result<Option<(Point, Vec<Pixel>)>> {
    if let [path] = paths {
        return read_image(path);
    }
    Ok(None)
}

#[cfg(target_os = "linux")]
pub(crate) fn read_uri_list(bytes: &[u8]) -> io::Result<Option<(Point, Vec<Pixel>)>> {
    let Ok(list) = str::from_utf8(bytes) else {
        return Ok(None);
    };
    let mut entries = list
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    let Some(uri) = entries.next().and_then(|entry| Url::parse(entry).ok()) else {
        return Ok(None);
    };
    if entries.next().is_some() || uri.scheme() != "file" {
        return Ok(None);
    }
    let Ok(path) = uri.to_file_path() else {
        return Ok(None);
    };
    read_image(&path)
}

pub(crate) fn read_image(path: &Path) -> io::Result<Option<(Point, Vec<Pixel>)>> {
    if !path.is_absolute() {
        return Ok(None);
    }
    // Open once, then inspect the open file, so it can't be swapped in between.
    let Ok(file) = open_nonblocking(path) else {
        return Ok(None);
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Ok(None);
    }
    if metadata.len() > MAX_IMAGE_BYTES {
        return Err(io::Error::other(tr("clipboard-image-too-large")));
    }
    // Formats that keep documents are opened, not pasted.
    let extension = path.extension().and_then(|extension| extension.to_str());
    if extension.is_some_and(|ext| ext.eq_ignore_ascii_case("pdn")) {
        return Ok(None);
    }
    let mut reader = BufReader::new(file);
    if reader.fill_buf()?.starts_with(b"PDN3") {
        return Ok(None);
    }
    let formats = Registry::builtin();
    let cancel = CancelToken::new();
    let job = Job {
        limits: ReadLimits {
            max_bytes: MAX_IMAGE_BYTES,
            ..ReadLimits::default()
        },
        ..Job::new(&cancel)
    };
    let decoded = match formats.decode(&mut reader, extension, &job) {
        Ok((codec, _)) if codec.format().keeps_document() => return Ok(None),
        Ok((_, decoded)) => decoded,
        Err(error) if is(&error, "error.unsupported-format") => return Ok(None),
        Err(error) if is(&error, "error.image-too-large") => return Err(error),
        Err(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                tr("clipboard-image-invalid"),
            ));
        }
    };
    let size = decoded.document.dimensions();
    Ok(Some((size, decoded.document.composite()?)))
}

/// Whether `error` is the diagnostic with translation key `key`.
fn is(error: &io::Error, key: &str) -> bool {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Diagnostic>())
        .is_some_and(|diagnostic| diagnostic.key() == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn copied_local_image_uri_decodes_jpeg_and_png() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        for extension in ["jpg", "png"] {
            let path = directory.path().join(format!("example #1.{extension}"));
            let color = [124, 62, 10];
            let mut document = openpaintr_core::Document::new(3, 2)?;
            document.fill_layer(0, Pixel([color[0], color[1], color[2], 255]))?;
            let format = Registry::builtin()
                .by_extension(extension)
                .and_then(|codec| Registry::builtin().shared(codec.format().id))
                .expect("built in");
            let bytes = openpaintr_engine::files::SaveFormat::of(format).encode(&document)?;
            std::fs::write(&path, bytes)?;
            let uri = Url::from_file_path(&path).unwrap();
            let list = format!("# Copied file\r\n{uri}\r\n");
            let (size, pixels) = read_uri_list(list.as_bytes())?.unwrap();
            assert_eq!(size, (3, 2));
            assert_eq!(pixels.len(), 6);
            for pixel in pixels {
                assert!(
                    pixel.0[..3]
                        .iter()
                        .zip(color)
                        .all(|(&a, b)| a.abs_diff(b) <= 2)
                );
                assert_eq!(pixel.0[3], 255);
            }
            assert!(read_uri_list(format!("{uri}\n{uri}\n").as_bytes())?.is_none());
        }
        assert!(read_uri_list(b"file://remote.example/tmp/image.png\r\n")?.is_none());
        assert!(read_uri_list(b"https://example.com/image.png\n")?.is_none());
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn oversized_images_are_rejected_from_files_and_from_bytes() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        for (width, height) in [(32768, 32768), (65535, 1)] {
            let mut bytes = Vec::new();
            let mut encoder = png::Encoder::new(&mut bytes, width, height);
            encoder.set_color(png::ColorType::Rgba);
            let mut writer = encoder.write_header()?;
            writer.write_chunk(png::chunk::IDAT, &[0x78, 0x9c, 0x03, 0, 0, 0, 0, 1])?;
            writer.finish()?;
            let path = directory.path().join(format!("{width}x{height}.png"));
            std::fs::write(&path, &bytes)?;
            let uri = Url::from_file_path(&path).unwrap();

            for error in [
                read_uri_list(uri.as_str().as_bytes()).map(drop),
                openpaintr_core::decode_png_rgba(io::Cursor::new(&bytes)).map(drop),
            ] {
                let error = error.expect_err("oversized image accepted");
                assert_eq!(
                    crate::i18n::error_message(&error),
                    tr("error.image-too-large"),
                    "{width}x{height}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn a_copied_image_file_path_decodes_and_multiple_paths_are_ignored() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("copied.png");
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header()?;
            writer.write_image_data(&[10, 20, 30, 255])?;
        }
        std::fs::write(&path, bytes)?;

        let (size, pixels) = read_image_files(std::slice::from_ref(&path))?.unwrap();
        assert_eq!(size, (1, 1));
        assert_eq!(pixels, [Pixel([10, 20, 30, 255])]);
        assert!(read_image_files(&[])?.is_none());
        assert!(read_image_files(&[path.clone(), path])?.is_none());
        Ok(())
    }

    #[test]
    fn a_fifo_is_ignored_without_blocking() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("pipe.png");
        if openpaintr_platform::testing::make_fifo(&path)? {
            assert!(read_image(&path)?.is_none());
        }
        Ok(())
    }

    #[test]
    fn read_image_skips_pdn_by_extension_and_magic_bytes() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let mut doc = openpaintr_core::Document::new(2, 2)?;
        doc.fill_layer(0, Pixel([10, 20, 30, 255]))?;
        let mut pdn_bytes = Vec::new();
        doc.write_pdn(&mut pdn_bytes)?;

        let pdn_path = directory.path().join("project.pdn");
        std::fs::write(&pdn_path, &pdn_bytes)?;
        assert!(read_image(&pdn_path)?.is_none());

        let disguised_path = directory.path().join("project.png");
        std::fs::write(&disguised_path, &pdn_bytes)?;
        assert!(read_image(&disguised_path)?.is_none());
        Ok(())
    }
}
