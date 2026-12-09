use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};

use openpaintr_core::{CancelToken, Diagnostic, Pixel};
use openpaintr_engine::operations::{
    BorderMode, DefaultShortcuts, DialogKind, Operation, OperationContext, OperationDescriptor,
    OperationId, OperationKind, OperationProvider, Origin, ParamBag, Reduction, Registry,
    RenderPlan, TileView, UiSchema, apply,
};

struct RowCancellable {
    descriptor: OperationDescriptor,
    schema: UiSchema,
    rows_processed: Arc<AtomicUsize>,
    pause_after_row: usize,
    handshake: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
}

impl RowCancellable {
    fn new(
        rows_processed: Arc<AtomicUsize>,
        pause_after_row: usize,
        entered_tx: mpsc::Sender<()>,
        cancelled_rx: mpsc::Receiver<()>,
    ) -> Self {
        Self {
            descriptor: OperationDescriptor {
                id: OperationId::new("com.example.row_cancellable"),
                label_key: "test-row-cancellable".into(),
                kind: OperationKind::Effect,
                category_key: Some("test".into()),
                shortcut_action: None,
                shortcuts: DefaultShortcuts::default(),
                dialog: DialogKind::None,
                supports_repeat: false,
                order: 100,
            },
            schema: UiSchema::default(),
            rows_processed,
            pause_after_row,
            handshake: Mutex::new(Some((entered_tx, cancelled_rx))),
        }
    }
}

impl Operation for RowCancellable {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn render_tile(
        &self,
        _ctx: &OperationContext,
        _params: &ParamBag,
        _reduction: Option<&[u8]>,
        src: &TileView<'_>,
        out: &mut [Pixel],
        cancel: &CancelToken,
    ) -> io::Result<()> {
        let width = src.size.0 as usize;
        for y in 0..src.size.1 as usize {
            if cancel.is_cancelled() {
                return cancel.check();
            }
            let row = &mut out[y * width..(y + 1) * width];
            for (x, pixel) in row.iter_mut().enumerate() {
                let s = src.at(x as i64, y as i64);
                *pixel = Pixel([255 - s.0[0], s.0[1], s.0[2], s.0[3]]);
            }
            let count = self.rows_processed.fetch_add(1, Ordering::SeqCst) + 1;
            if count == self.pause_after_row
                && let Some((entered_tx, cancelled_rx)) = self.handshake.lock().unwrap().take()
            {
                let _ = entered_tx.send(());
                let _ = cancelled_rx.recv();
            }
        }
        Ok(())
    }
}

struct RowCancellableProvider(Arc<RowCancellable>);

impl OperationProvider for RowCancellableProvider {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        vec![self.0.clone()]
    }
}

#[test]
fn cancellation_stops_operation_inside_render_tile_call() {
    let total_rows = 100_u32;
    let size = (16, total_rows);
    let source = vec![Pixel([10, 20, 30, 255]); (size.0 * size.1) as usize];

    let rows_processed = Arc::new(AtomicUsize::new(0));
    let (entered_tx, entered_rx) = mpsc::channel();
    let (cancelled_tx, cancelled_rx) = mpsc::channel();
    let entry = Arc::new(RowCancellable::new(
        rows_processed.clone(),
        5,
        entered_tx,
        cancelled_rx,
    ));

    let (registry, rejected) =
        Registry::from_providers(&[(&RowCancellableProvider(entry), Origin::External)]);
    assert!(rejected.is_empty());
    let op = registry
        .get("com.example.row_cancellable")
        .expect("registered")
        .clone();

    let cancel = Arc::new(CancelToken::new());
    let cancel_thread = {
        let cancel = cancel.clone();
        thread::spawn(move || {
            entered_rx.recv().expect("render_tile reached pause point");
            cancel.cancel();
            cancelled_tx.send(()).expect("notify worker");
        })
    };

    let ctx = OperationContext {
        size,
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel::default(),
        secondary: Pixel::default(),
        selection_bounds: None,
        seed: 0,
    };
    let error = apply(op.as_ref(), ctx, &ParamBag::new(), &source, None, &cancel)
        .expect_err("cancelled inside render_tile");
    cancel_thread.join().expect("cancel thread");

    let processed = rows_processed.load(Ordering::SeqCst);
    assert_eq!(processed, 5);
    assert!(processed < total_rows as usize);

    let diagnostic = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Diagnostic>())
        .expect("Diagnostic error");
    assert_eq!(diagnostic.key(), "error.cancelled");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Validate,
    Plan,
    ReduceTile,
    Finish,
}

struct StagedOp {
    descriptor: OperationDescriptor,
    schema: UiSchema,
    cancel_at: Stage,
    observed: Mutex<Vec<Stage>>,
}

impl StagedOp {
    fn new(cancel_at: Stage) -> Self {
        Self {
            descriptor: OperationDescriptor {
                id: OperationId::new("com.example.staged"),
                label_key: "test-staged".into(),
                kind: OperationKind::Effect,
                category_key: Some("test".into()),
                shortcut_action: None,
                shortcuts: DefaultShortcuts::default(),
                dialog: DialogKind::None,
                supports_repeat: false,
                order: 100,
            },
            schema: UiSchema::default(),
            cancel_at,
            observed: Mutex::new(Vec::new()),
        }
    }
}

impl Reduction for StagedOp {
    fn reduce_tile(
        &self,
        _ctx: &OperationContext,
        _params: &ParamBag,
        _src: &TileView<'_>,
        _coverage: Option<&[u8]>,
        cancel: &CancelToken,
    ) -> io::Result<Vec<u8>> {
        if self.cancel_at == Stage::ReduceTile {
            cancel.cancel();
        }
        if cancel.is_cancelled() {
            self.observed.lock().unwrap().push(Stage::ReduceTile);
            return Err(cancel.check().unwrap_err());
        }
        Ok(vec![1])
    }

    fn finish(
        &self,
        _ctx: &OperationContext,
        _params: &ParamBag,
        _partials: Vec<Vec<u8>>,
        cancel: &CancelToken,
    ) -> io::Result<Vec<u8>> {
        if self.cancel_at == Stage::Finish {
            cancel.cancel();
        }
        if cancel.is_cancelled() {
            self.observed.lock().unwrap().push(Stage::Finish);
            return Err(cancel.check().unwrap_err());
        }
        Ok(vec![1])
    }
}

impl Operation for StagedOp {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn validate(
        &self,
        _ctx: &OperationContext,
        params: &ParamBag,
        cancel: &CancelToken,
    ) -> io::Result<ParamBag> {
        if self.cancel_at == Stage::Validate {
            cancel.cancel();
        }
        if cancel.is_cancelled() {
            self.observed.lock().unwrap().push(Stage::Validate);
            return Err(cancel.check().unwrap_err());
        }
        self.schema.validate(params)
    }

    fn plan(
        &self,
        _ctx: &OperationContext,
        _params: &ParamBag,
        cancel: &CancelToken,
    ) -> io::Result<RenderPlan> {
        if self.cancel_at == Stage::Plan {
            cancel.cancel();
        }
        if cancel.is_cancelled() {
            self.observed.lock().unwrap().push(Stage::Plan);
            return Err(cancel.check().unwrap_err());
        }
        Ok(RenderPlan {
            halo: 0,
            border: BorderMode::Clamp,
            schedule: openpaintr_engine::operations::Schedule::ParallelTiles,
        })
    }

    fn reduction(&self) -> Option<&dyn Reduction> {
        Some(self)
    }

    fn render_tile(
        &self,
        _ctx: &OperationContext,
        _params: &ParamBag,
        _reduction: Option<&[u8]>,
        src: &TileView<'_>,
        out: &mut [Pixel],
        _cancel: &CancelToken,
    ) -> io::Result<()> {
        out.copy_from_slice(src.pixels);
        Ok(())
    }
}

#[test]
fn cancellation_reaches_validate_plan_reduce_tile_and_finish() {
    let size = (4, 4);
    let source = vec![Pixel([1, 2, 3, 255]); 16];
    let ctx = OperationContext {
        size,
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel::default(),
        secondary: Pixel::default(),
        selection_bounds: None,
        seed: 0,
    };

    for stage in [
        Stage::Validate,
        Stage::Plan,
        Stage::ReduceTile,
        Stage::Finish,
    ] {
        let op = StagedOp::new(stage);
        let cancel = CancelToken::new();
        let error = apply(&op, ctx.clone(), &ParamBag::new(), &source, None, &cancel)
            .expect_err("cancelled at stage");
        let diagnostic = error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<Diagnostic>())
            .expect("Diagnostic error");
        assert_eq!(diagnostic.key(), "error.cancelled");
        assert_eq!(*op.observed.lock().unwrap(), vec![stage]);
    }
}
