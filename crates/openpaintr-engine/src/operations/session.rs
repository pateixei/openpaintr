//! Background preview session for an adjustment or effect, reusing prepared
//! operation plans and recycled layer buffers across parameter changes.

use std::{
    io,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

use openpaintr_core::{CancelToken, Pixel, try_vec_with_capacity};

use super::{
    host::{OperationContext, prepare},
    registry::Operation,
    schema::ParamBag,
};
use crate::{
    paint::crop,
    selection::{Bounds, Point, Selection},
};

enum WorkerDone {
    Finished {
        result: io::Result<(Vec<Pixel>, ParamBag)>,
        spare: Option<Vec<Pixel>>,
    },
    Cancelled(Vec<Pixel>),
}

/// An adjustment or effect whose parameters are being adjusted, previewed on
/// a worker thread off the UI loop.
pub struct OperationSession {
    pub operation: Arc<dyn Operation>,
    pub params: ParamBag,
    ctx: OperationContext,
    /// The active layer when the session started.
    source: Arc<[Pixel]>,
    selection: Option<Arc<Selection>>,
    /// The whole layer rendered, with its generation and validated parameters.
    rendered: Option<(u64, Vec<Pixel>, ParamBag)>,
    /// A spare buffer equal in length to `source`, recycled across renders to
    /// avoid reallocating the whole layer when sliders move.
    spare: Option<Vec<Pixel>>,
    /// Counts parameter changes, to recognize outdated renders.
    generation: u64,
    /// The one render in progress; a change while it runs cancels it and waits
    /// for it to stop, so that threads never pile up.
    running: Option<(u64, Arc<CancelToken>, Receiver<WorkerDone>)>,
    pending: bool,
    error: Option<io::Error>,
    /// Whether the picture shows the result; otherwise it shows the layer as
    /// it was, for comparison.
    pub preview: bool,
}

impl OperationSession {
    pub fn new(
        operation: Arc<dyn Operation>,
        ctx: OperationContext,
        source: &[Pixel],
        selection: Option<&Selection>,
    ) -> Self {
        let params = operation.schema().defaults();
        Self {
            operation,
            params,
            ctx,
            source: Arc::from(source),
            selection: selection.cloned().map(Arc::new),
            rendered: None,
            spare: None,
            generation: 0,
            running: None,
            pending: false,
            error: None,
            preview: true,
        }
    }

    pub fn label_key(&self) -> &'static str {
        self.operation.descriptor().label_key
    }

    pub fn context(&self) -> &OperationContext {
        &self.ctx
    }

    pub fn source(&self) -> &[Pixel] {
        &self.source
    }

    pub fn selection(&self) -> Option<&Selection> {
        self.selection.as_deref()
    }

    /// What the preview may change.
    pub fn area(&self) -> Option<Bounds> {
        self.ctx.area()
    }

    /// `region` of the layer as the latest render leaves it, or as it was until
    /// the first render arrives.
    pub fn region(&self, size: Point, region: Bounds) -> io::Result<Vec<Pixel>> {
        let layer = match &self.rendered {
            Some((_, pixels, _)) if self.preview => pixels.as_slice(),
            _ => &self.source,
        };
        crop(layer, size, region)
    }

    /// Renders the current parameters: at once when nothing is rendering,
    /// otherwise once the render of earlier ones has stopped.
    pub fn start_render(&mut self, notify: Arc<dyn Fn() + Send + Sync>) {
        self.generation += 1;
        match &self.running {
            Some((_, cancel, _)) => {
                cancel.cancel();
                self.pending = true;
            }
            None => self.spawn(notify),
        }
    }

    fn spawn(&mut self, notify: Arc<dyn Fn() + Send + Sync>) {
        let (sender, receiver) = mpsc::channel();
        let cancel = Arc::new(CancelToken::default());
        let spare = self.spare.take();
        let job = (
            self.operation.clone(),
            self.ctx.clone(),
            self.params.clone(),
            self.source.clone(),
            self.selection.clone(),
            spare,
            cancel.clone(),
            notify,
        );
        let spawned = thread::Builder::new()
            .name("operation-preview".into())
            .spawn(move || {
                let (operation, ctx, params, source, selection, spare, cancel, notify) = job;
                let done = run_worker(
                    operation.as_ref(),
                    ctx,
                    &params,
                    &source,
                    selection.as_deref(),
                    spare,
                    &cancel,
                );
                let _ = sender.send(done);
                drop(sender);
                notify();
            });
        match spawned {
            Ok(_) => self.running = Some((self.generation, cancel, receiver)),
            Err(error) => self.error = Some(error),
        }
    }

    /// Collects a finished render and starts a waiting one; `true` when the
    /// preview changed.
    pub fn poll(&mut self, notify: Arc<dyn Fn() + Send + Sync>) -> bool {
        let mut changed = false;
        if let Some((generation, _, receiver)) = &self.running {
            let generation = *generation;
            match receiver.try_recv() {
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => self.running = None,
                Ok(done) => {
                    self.running = None;
                    match done {
                        WorkerDone::Cancelled(buf) => {
                            self.recycle(buf);
                        }
                        WorkerDone::Finished { result, spare } => {
                            if let Some(buf) = spare {
                                self.recycle(buf);
                            }
                            if generation == self.generation {
                                match result {
                                    Ok((pixels, validated)) => {
                                        if let Some((_, old, _)) = self.rendered.take() {
                                            self.recycle(old);
                                        }
                                        self.rendered = Some((generation, pixels, validated));
                                        self.error = None;
                                        changed = true;
                                    }
                                    Err(error) => self.error = Some(error),
                                }
                            } else if let Ok((pixels, _)) = result {
                                self.recycle(pixels);
                            }
                        }
                    }
                }
            }
        }
        if self.running.is_none() && self.pending {
            self.pending = false;
            self.spawn(notify);
        }
        changed
    }

    fn recycle(&mut self, buf: Vec<Pixel>) {
        if buf.len() == self.source.len() {
            self.spare = Some(buf);
        }
    }

    pub fn rendering(&self) -> bool {
        self.running.is_some() || self.pending
    }

    pub fn error(&self) -> Option<&io::Error> {
        self.error.as_ref()
    }

    /// The whole layer rendered with the current parameters (and its validated
    /// parameters), once finished.
    pub fn take_finished(&mut self) -> Option<(Vec<Pixel>, ParamBag)> {
        match self.rendered.take() {
            Some((generation, pixels, params))
                if generation == self.generation && !self.rendering() =>
            {
                Some((pixels, params))
            }
            other => {
                self.rendered = other;
                None
            }
        }
    }
}

impl Drop for OperationSession {
    fn drop(&mut self) {
        if let Some((_, cancel, _)) = &self.running {
            cancel.cancel();
        }
    }
}

fn run_worker(
    operation: &dyn Operation,
    ctx: OperationContext,
    params: &ParamBag,
    source: &[Pixel],
    selection: Option<&Selection>,
    spare: Option<Vec<Pixel>>,
    cancel: &CancelToken,
) -> WorkerDone {
    let prepared = match prepare(operation, ctx, params, source, selection, cancel) {
        Ok(prepared) => prepared,
        Err(error) => {
            if cancel.is_cancelled()
                && let Some(buf) = spare
            {
                return WorkerDone::Cancelled(buf);
            }
            return WorkerDone::Finished {
                result: Err(error),
                spare,
            };
        }
    };
    let mut out = match spare {
        Some(mut buf) if buf.len() == source.len() => {
            buf.copy_from_slice(source);
            buf
        }
        _ => match try_vec_with_capacity(source.len()) {
            Ok(mut buf) => {
                buf.extend_from_slice(source);
                buf
            }
            Err(error) => {
                return WorkerDone::Finished {
                    result: Err(error),
                    spare: None,
                };
            }
        },
    };
    if let Some(area) = prepared.ctx.area()
        && let Err(error) = prepared.render(source, selection, area, &mut out, cancel)
    {
        if cancel.is_cancelled() {
            return WorkerDone::Cancelled(out);
        }
        return WorkerDone::Finished {
            result: Err(error),
            spare: Some(out),
        };
    }
    if cancel.is_cancelled() {
        return WorkerDone::Cancelled(out);
    }
    WorkerDone::Finished {
        result: Ok((out, prepared.params)),
        spare: None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::operations::{
        ControlKind, ControlSpec, DefaultShortcuts, DialogKind, OperationDescriptor, OperationId,
        OperationKind, ParamValue, RenderPlan, TileView, UiNode, UiSchema,
    };

    struct DelayOp {
        descriptor: OperationDescriptor,
        schema: UiSchema,
        delay: Duration,
        started: Arc<AtomicBool>,
    }

    impl DelayOp {
        fn new(delay: Duration) -> Self {
            Self {
                descriptor: OperationDescriptor {
                    id: OperationId::new("test.delay"),
                    label_key: "test-delay",
                    kind: OperationKind::Adjustment,
                    category_key: None,
                    shortcut_action: None,
                    shortcuts: DefaultShortcuts::default(),
                    dialog: DialogKind::Schema,
                    supports_repeat: true,
                    order: 0,
                },
                schema: UiSchema {
                    nodes: vec![UiNode::Control(ControlSpec {
                        key: "value".into(),
                        label_key: "test-value".into(),
                        enabled_if: None,
                        kind: ControlKind::Int {
                            min: 0,
                            max: 255,
                            default: 10,
                        },
                    })],
                },
                delay,
                started: Arc::new(AtomicBool::new(false)),
            }
        }
    }

    impl Operation for DelayOp {
        fn descriptor(&self) -> &OperationDescriptor {
            &self.descriptor
        }

        fn schema(&self) -> &UiSchema {
            &self.schema
        }

        fn plan(
            &self,
            _ctx: &OperationContext,
            _params: &ParamBag,
            _cancel: &CancelToken,
        ) -> io::Result<RenderPlan> {
            Ok(RenderPlan::default())
        }

        fn render_tile(
            &self,
            _ctx: &OperationContext,
            params: &ParamBag,
            _reduction: Option<&[u8]>,
            src: &TileView<'_>,
            out: &mut [Pixel],
            _cancel: &CancelToken,
        ) -> io::Result<()> {
            self.started.store(true, Ordering::Release);
            if !self.delay.is_zero() {
                thread::sleep(self.delay);
            }
            let v = params.int("value").unwrap_or(0).clamp(0, 255) as u8;
            for (dst, s) in out.iter_mut().zip(src.pixels) {
                *dst = Pixel([v, s.0[1], s.0[2], s.0[3]]);
            }
            Ok(())
        }
    }

    #[test]
    fn session_renders_cancels_reuses_buffers_and_returns_finished() -> io::Result<()> {
        let op = Arc::new(DelayOp::new(Duration::from_millis(25)));
        let size = (4, 4);
        let source = vec![Pixel([1, 2, 3, 255]); 16];
        let ctx = OperationContext {
            size,
            dpi_x: 96.0,
            dpi_y: 96.0,
            primary: Pixel::default(),
            secondary: Pixel::default(),
            selection_bounds: Some(((1, 1), (2, 2))),
            seed: 0,
        };
        let mut session = OperationSession::new(op.clone(), ctx, &source, None);
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});

        session.start_render(notify.clone());
        let deadline = Instant::now() + Duration::from_secs(2);
        while !op.started.load(Ordering::Acquire) {
            assert!(Instant::now() < deadline, "worker did not start");
            thread::sleep(Duration::from_millis(2));
        }

        session.params.set("value", ParamValue::Int(77));
        session.start_render(notify.clone());

        let deadline = Instant::now() + Duration::from_secs(3);
        while session.rendering() {
            let _ = session.poll(notify.clone());
            assert!(Instant::now() < deadline, "render timed out");
            thread::sleep(Duration::from_millis(2));
        }

        let reg = session.region(size, ((1, 1), (2, 2)))?;
        assert_eq!(reg, vec![Pixel([77, 2, 3, 255]); 4]);

        session.preview = false;
        assert_eq!(
            session.region(size, ((1, 1), (2, 2)))?,
            vec![Pixel([1, 2, 3, 255]); 4]
        );
        session.preview = true;

        let (pixels, params) = session.take_finished().expect("finished");
        assert_eq!(params.int("value"), Some(77));
        assert_eq!(pixels[0], Pixel([1, 2, 3, 255]));
        assert_eq!(pixels[4 + 1], Pixel([77, 2, 3, 255]));
        Ok(())
    }
}
