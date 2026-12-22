//! Cancellable file work kept off the interface thread.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
};

use eframe::egui;
use openpaintr_codecs::{Job, Loss, Registry, keeps};
use openpaintr_core::{CancelToken, Document};
use openpaintr_engine::{
    editor::Editor,
    files::{self, Opened, SaveFormat},
};

use crate::{
    background::{BackgroundTask, TaskPoll},
    dialogs::SaveOptionsDialog,
};

/// The document produced by an import on its worker.
pub(crate) struct ImportCompletion {
    pub document: Document,
    pub layer: usize,
    pub converted: bool,
    pub losses: Vec<Loss>,
}

/// The result of an atomic save, including information for the status bar.
pub(crate) struct SaveCompletion {
    pub kept: bool,
    pub losses: Vec<Loss>,
}

pub(crate) enum FileIoResult {
    Open(Opened),
    Import(ImportCompletion),
    Save(SaveCompletion),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileIoKind {
    Open,
    Import,
    Save,
}

/// One file operation and the UI-owned data needed to finish it.
pub(crate) struct FileIoTask {
    pub task: BackgroundTask<io::Result<FileIoResult>>,
    progress_receiver: Receiver<f32>,
    pub progress: f32,
    pub kind: FileIoKind,
    pub tab: usize,
    pub path: PathBuf,
    pub format: Option<SaveFormat>,
    pub for_document: bool,
    pub direct_save: bool,
    pub dialog: Option<SaveOptionsDialog>,
}

impl FileIoTask {
    #[allow(clippy::too_many_arguments)]
    fn from_parts(
        task: BackgroundTask<io::Result<FileIoResult>>,
        progress_receiver: Receiver<f32>,
        kind: FileIoKind,
        tab: usize,
        path: PathBuf,
        format: Option<SaveFormat>,
        for_document: bool,
        direct_save: bool,
        dialog: Option<SaveOptionsDialog>,
    ) -> Self {
        Self {
            task,
            progress_receiver,
            progress: 0.0,
            kind,
            tab,
            path,
            format,
            for_document,
            direct_save,
            dialog,
        }
    }

    pub(crate) fn open(
        ctx: egui::Context,
        formats: Arc<Registry>,
        path: PathBuf,
        background_name: String,
    ) -> Self {
        let (progress_sender, progress_receiver) = mpsc::channel();
        let worker_path = path.clone();
        let task = BackgroundTask::spawn("file-open", ctx, move |cancel| {
            let mut opened = read_open(&formats, &worker_path, &cancel, &progress_sender)?;
            if !opened.project {
                // The name is supplied by the UI locale, not read from the
                // worker's global locale.
                opened.document.set_layer_name(0, background_name)?;
            }
            Ok(FileIoResult::Open(opened))
        });
        Self::from_parts(
            task,
            progress_receiver,
            FileIoKind::Open,
            0,
            path,
            None,
            false,
            false,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn import(
        ctx: egui::Context,
        formats: Arc<Registry>,
        path: PathBuf,
        background_name: String,
        current: Document,
        selected: usize,
        selection: Option<openpaintr_engine::selection::Selection>,
        limit: usize,
        limit_message: String,
        tab: usize,
    ) -> Self {
        let (progress_sender, progress_receiver) = mpsc::channel();
        let worker_path = path.clone();
        let task = BackgroundTask::spawn("file-import", ctx, move |cancel| {
            let mut opened = read_open(&formats, &worker_path, &cancel, &progress_sender)?;
            if !opened.project {
                opened.document.set_layer_name(0, background_name)?;
            }
            let imported = opened.document;
            let current_size = current.dimensions();
            let imported_size = imported.dimensions();
            if (current_size
                .0
                .max(imported_size.0)
                .max(current_size.1.max(imported_size.1)) as usize)
                > limit
            {
                return Err(io::Error::other(limit_message));
            }
            cancel.check()?;
            let mut editor = Editor::new(current);
            editor.selected = selected;
            editor.selection = selection;
            let converted = editor.import_document_layers(imported)?;
            cancel.check()?;
            Ok(FileIoResult::Import(ImportCompletion {
                document: editor.document,
                layer: editor.selected,
                converted,
                losses: opened.losses,
            }))
        });
        Self::from_parts(
            task,
            progress_receiver,
            FileIoKind::Import,
            tab,
            path,
            None,
            false,
            false,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn save(
        ctx: egui::Context,
        path: PathBuf,
        format: SaveFormat,
        document: Arc<Document>,
        replace: bool,
        tab: usize,
        for_document: bool,
        direct_save: bool,
        dialog: Option<SaveOptionsDialog>,
    ) -> Self {
        let (progress_sender, progress_receiver) = mpsc::channel();
        let worker_path = path.clone();
        let worker_format = format.clone();
        let task = BackgroundTask::spawn("file-save", ctx, move |cancel| {
            write_save(
                &worker_format,
                &document,
                &worker_path,
                replace,
                &cancel,
                &progress_sender,
            )
            .map(FileIoResult::Save)
        });
        Self::from_parts(
            task,
            progress_receiver,
            FileIoKind::Save,
            tab,
            path,
            Some(format),
            for_document,
            direct_save,
            dialog,
        )
    }

    pub(crate) fn cancel(&self) {
        self.task.cancel();
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.task.is_cancelled()
    }

    pub(crate) fn spawn_error(&self) -> Option<&str> {
        self.task.spawn_error()
    }

    pub(crate) fn poll(&mut self) -> TaskPoll<io::Result<FileIoResult>> {
        while let Ok(value) = self.progress_receiver.try_recv() {
            self.progress = value.clamp(0.0, 1.0);
        }
        self.task.poll()
    }

    pub(crate) fn label_key(&self) -> &'static str {
        match self.kind {
            FileIoKind::Open => "file-io-opening",
            FileIoKind::Import => "file-io-importing",
            FileIoKind::Save => "file-io-saving",
        }
    }
}

fn read_open(
    formats: &Registry,
    path: &Path,
    cancel: &CancelToken,
    progress: &mpsc::Sender<f32>,
) -> io::Result<Opened> {
    let notify = move |value| {
        let _ = progress.send(value);
    };
    let mut job = Job::new(cancel);
    job.progress = &notify;
    files::read_document_with(formats, path, &job)
}

fn write_save(
    format: &SaveFormat,
    document: &Document,
    path: &Path,
    replace: bool,
    cancel: &CancelToken,
    progress: &mpsc::Sender<f32>,
) -> io::Result<SaveCompletion> {
    cancel.check()?;
    let kept = keeps(&*format.codec, document, &format.options).unwrap_or(false);
    let losses = format.codec.losses(document, &format.options);
    cancel.check()?;
    let notify = move |value| {
        let _ = progress.send(value);
    };
    let mut job = Job::new(cancel);
    job.progress = &notify;
    let bytes = format.encode_with(document, &job)?;
    cancel.check()?;
    crate::storage::atomic_write_user_file(path, &bytes, replace)?;
    Ok(SaveCompletion { kept, losses })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait(task: &mut FileIoTask) -> TaskPoll<io::Result<FileIoResult>> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match task.poll() {
                TaskPoll::Running => {
                    assert!(Instant::now() < deadline, "file worker did not finish");
                    std::thread::sleep(Duration::from_millis(1));
                }
                result => return result,
            }
        }
    }

    #[test]
    fn open_worker_completes_with_a_decoded_document() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("input.png");
        Document::new(3, 2)?.write_png(std::fs::File::create(&path)?)?;
        let mut task = FileIoTask::open(
            egui::Context::default(),
            Arc::new(Registry::builtin()),
            path,
            "Background".to_owned(),
        );
        match wait(&mut task) {
            TaskPoll::Done(Ok(FileIoResult::Open(opened))) => {
                assert_eq!(opened.document.dimensions(), (3, 2));
            }
            _ => panic!("open worker did not return a document"),
        }
        Ok(())
    }

    #[test]
    fn save_worker_completes_an_atomic_write() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("output.png");
        let format = SaveFormat::new(&Registry::builtin(), "openpaintr.png")?;
        let document = Arc::new(Document::new(3, 2)?);
        let mut task = FileIoTask::save(
            egui::Context::default(),
            path.clone(),
            format,
            document,
            true,
            0,
            true,
            true,
            None,
        );
        match wait(&mut task) {
            TaskPoll::Done(Ok(FileIoResult::Save(saved))) => assert!(saved.kept),
            _ => panic!("save worker did not return a result"),
        }
        assert!(path.exists());
        Ok(())
    }

    #[test]
    fn cancelled_open_leaves_the_current_document_untouched() -> io::Result<()> {
        let ctx = egui::Context::default();
        let mut app = crate::App::new(&ctx, Document::new(4, 4)?);
        let opened = Opened {
            document: Document::new(1, 1)?,
            project: false,
            format: "test".to_owned(),
            losses: Vec::new(),
        };
        let (started_sender, started_receiver) = mpsc::channel();
        let (release_sender, release_receiver) = mpsc::channel();
        let task = BackgroundTask::spawn("test-open-cancel", ctx.clone(), move |_| {
            let _ = started_sender.send(());
            let _ = release_receiver.recv();
            Ok(FileIoResult::Open(opened))
        });
        let (_progress_sender, progress_receiver) = mpsc::channel();
        app.file_io = Some(FileIoTask::from_parts(
            task,
            progress_receiver,
            FileIoKind::Open,
            0,
            PathBuf::from("replacement.png"),
            None,
            false,
            false,
            None,
        ));
        assert!(
            started_receiver
                .recv_timeout(Duration::from_secs(5))
                .is_ok()
        );
        app.cancel_file_io();
        let _ = release_sender.send(());
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.file_io.is_some() {
            assert!(Instant::now() < deadline);
            let _ = app.poll_file_io(&ctx);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tab().editor.document.dimensions(), (4, 4));
        Ok(())
    }

    #[test]
    fn disconnected_file_worker_is_an_error() {
        let (sender, receiver) = mpsc::channel();
        drop(sender);
        let task = BackgroundTask::from_receiver(receiver);
        let (_progress_sender, progress_receiver) = mpsc::channel();
        let mut task = FileIoTask::from_parts(
            task,
            progress_receiver,
            FileIoKind::Open,
            0,
            PathBuf::new(),
            None,
            false,
            false,
            None,
        );
        assert!(matches!(wait(&mut task), TaskPoll::Failed(_)));
    }

    #[test]
    fn cancelled_file_worker_does_not_deliver_its_result() {
        let (started_sender, started_receiver) = mpsc::channel();
        let (release_sender, release_receiver) = mpsc::channel();
        let task = BackgroundTask::spawn("test-file-cancel", egui::Context::default(), move |_| {
            let _ = started_sender.send(());
            let _ = release_receiver.recv();
            Ok(FileIoResult::Save(SaveCompletion {
                kept: true,
                losses: Vec::new(),
            }))
        });
        assert!(
            started_receiver
                .recv_timeout(Duration::from_secs(5))
                .is_ok()
        );
        task.cancel();
        let _ = release_sender.send(());
        let (_progress_sender, progress_receiver) = mpsc::channel();
        let mut task = FileIoTask::from_parts(
            task,
            progress_receiver,
            FileIoKind::Save,
            0,
            PathBuf::new(),
            None,
            true,
            true,
            None,
        );
        assert!(matches!(wait(&mut task), TaskPoll::Cancelled));
    }
}
