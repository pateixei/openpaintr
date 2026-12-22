use std::{
    sync::mpsc::{self, TryRecvError},
    thread,
};

use eframe::egui;
use openpaintr_core::CancelToken;

pub(crate) struct RepaintOnDrop(pub(crate) egui::Context);

impl Drop for RepaintOnDrop {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

pub(crate) enum TaskPoll<T> {
    Running,
    Done(T),
    Cancelled,
    Failed(String),
}

pub(crate) struct BackgroundTask<T> {
    cancel: CancelToken,
    receiver: Option<std::sync::mpsc::Receiver<T>>,
    spawn_error: Option<String>,
}

impl<T> BackgroundTask<T> {
    pub(crate) fn spawn(
        name: &str,
        ctx: egui::Context,
        work: impl FnOnce(CancelToken) -> T + Send + 'static,
    ) -> Self
    where
        T: Send + 'static,
    {
        let cancel = CancelToken::new();
        let worker_cancel = cancel.clone();
        let (sender, receiver) = mpsc::channel();
        let spawned = thread::Builder::new().name(name.to_owned()).spawn(move || {
            let _repaint = RepaintOnDrop(ctx);
            let result = work(worker_cancel);
            let _ = sender.send(result);
        });
        match spawned {
            Ok(_) => Self {
                cancel,
                receiver: Some(receiver),
                spawn_error: None,
            },
            Err(error) => Self {
                cancel,
                receiver: None,
                spawn_error: Some(error.to_string()),
            },
        }
    }

    pub(crate) fn cancel(&self) {
        self.cancel.cancel();
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub(crate) fn spawn_error(&self) -> Option<&str> {
        self.spawn_error.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn from_receiver(receiver: std::sync::mpsc::Receiver<T>) -> Self {
        Self {
            cancel: CancelToken::new(),
            receiver: Some(receiver),
            spawn_error: None,
        }
    }

    pub(crate) fn poll(&mut self) -> TaskPoll<T> {
        if let Some(error) = self.spawn_error.take() {
            return TaskPoll::Failed(error);
        }
        if let Some(receiver) = &self.receiver {
            match receiver.try_recv() {
                Ok(value) => {
                    self.receiver = None;
                    if self.cancel.is_cancelled() {
                        TaskPoll::Cancelled
                    } else {
                        TaskPoll::Done(value)
                    }
                }
                Err(TryRecvError::Empty) => TaskPoll::Running,
                Err(TryRecvError::Disconnected) => {
                    self.receiver = None;
                    if self.cancel.is_cancelled() {
                        TaskPoll::Cancelled
                    } else {
                        TaskPoll::Failed("background task exited unexpectedly".to_owned())
                    }
                }
            }
        } else {
            TaskPoll::Cancelled
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    use super::*;

    fn wait_for_result<T>(task: &mut BackgroundTask<T>) -> TaskPoll<T> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match task.poll() {
                TaskPoll::Running => {
                    assert!(Instant::now() < deadline, "background task did not finish");
                    thread::sleep(Duration::from_millis(1));
                }
                result => return result,
            }
        }
    }

    #[test]
    fn done_is_delivered_cleanly() {
        let mut task = BackgroundTask::spawn("test-done", egui::Context::default(), |_| 42);
        assert!(matches!(wait_for_result(&mut task), TaskPoll::Done(42)));
    }

    #[test]
    fn cancelled_is_reported_when_cancelled_before_completion() {
        let (started_sender, started_receiver) = mpsc::channel();
        let (release_sender, release_receiver) = mpsc::channel();
        let mut task =
            BackgroundTask::spawn("test-cancelled", egui::Context::default(), move |_| {
                assert!(started_sender.send(()).is_ok());
                assert!(release_receiver.recv().is_ok());
            });
        assert!(
            started_receiver
                .recv_timeout(Duration::from_secs(5))
                .is_ok()
        );
        task.cancel();
        assert!(release_sender.send(()).is_ok());
        assert!(matches!(wait_for_result(&mut task), TaskPoll::Cancelled));
    }

    #[test]
    fn running_is_reported_while_the_worker_is_blocked() {
        let (started_sender, started_receiver) = mpsc::channel();
        let (release_sender, release_receiver) = mpsc::channel();
        let mut task = BackgroundTask::spawn("test-running", egui::Context::default(), move |_| {
            assert!(started_sender.send(()).is_ok());
            assert!(release_receiver.recv().is_ok());
        });
        assert!(
            started_receiver
                .recv_timeout(Duration::from_secs(5))
                .is_ok()
        );
        assert!(matches!(task.poll(), TaskPoll::Running));
        assert!(release_sender.send(()).is_ok());
        assert!(matches!(wait_for_result(&mut task), TaskPoll::Done(())));
    }

    #[test]
    fn disconnected_worker_without_a_result_is_failed() {
        let mut task = BackgroundTask::spawn("test-panic", egui::Context::default(), |_| -> () {
            panic!("intentional worker panic")
        });
        assert!(matches!(
            wait_for_result(&mut task),
            TaskPoll::Failed(message) if message == "background task exited unexpectedly"
        ));
    }
}
