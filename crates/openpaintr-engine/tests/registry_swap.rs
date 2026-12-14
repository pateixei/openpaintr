use std::{
    io,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use openpaintr_core::{CancelToken, Document, Pixel};
use openpaintr_engine::{
    editor::{Editor, HistoryLabel},
    operations::{
        DefaultShortcuts, DialogKind, Operation, OperationContext, OperationDescriptor,
        OperationId, OperationKind, OperationProvider, OperationSession, Origin, ParamBag,
        Registry, TileView, UiSchema, apply_to_editor,
    },
};

struct SwapFill {
    descriptor: OperationDescriptor,
    schema: UiSchema,
    fill: Pixel,
    gate: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
}

impl SwapFill {
    fn new(id: &str, fill: Pixel, gate: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>) -> Self {
        Self {
            descriptor: OperationDescriptor {
                id: OperationId::new(id.to_owned()),
                label_key: "test-swap-fill".into(),
                kind: OperationKind::Effect,
                category_key: Some("test".into()),
                shortcut_action: None,
                shortcuts: DefaultShortcuts::default(),
                dialog: DialogKind::Schema,
                supports_repeat: true,
                order: 200,
            },
            schema: UiSchema::default(),
            fill,
            gate: Mutex::new(gate),
        }
    }
}

impl Operation for SwapFill {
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
        _src: &TileView<'_>,
        out: &mut [Pixel],
        _cancel: &CancelToken,
    ) -> io::Result<()> {
        if let Some((started_tx, proceed_rx)) = self.gate.lock().unwrap().take() {
            let _ = started_tx.send(());
            let _ = proceed_rx.recv();
        }
        out.fill(self.fill);
        Ok(())
    }
}

struct SingleEntryProvider(Arc<dyn Operation>);

impl OperationProvider for SingleEntryProvider {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        vec![self.0.clone()]
    }
}

#[test]
fn open_session_survives_registry_swap() -> io::Result<()> {
    let expected_pixel = Pixel([12, 34, 56, 255]);
    let (started_tx, started_rx) = mpsc::channel();
    let (proceed_tx, proceed_rx) = mpsc::channel();
    let entry = Arc::new(SwapFill::new(
        "com.example.swap_fill",
        expected_pixel,
        Some((started_tx, proceed_rx)),
    ));
    let provider = SingleEntryProvider(entry);

    let (registry_a, rejected_a) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected_a.is_empty());

    let op = registry_a
        .get("com.example.swap_fill")
        .expect("entry present in registry A")
        .clone();

    let size = (4, 4);
    let source = vec![Pixel([0, 0, 0, 255]); 16];
    let ctx = OperationContext {
        size,
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel::default(),
        secondary: Pixel::default(),
        selection_bounds: None,
        seed: 0,
    };
    let mut session = OperationSession::new(op, ctx, &source, None);
    let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    session.start_render(notify.clone());

    started_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("worker started render_tile");

    let (registry_b, rejected_b) = Registry::from_providers(&[]);
    assert!(rejected_b.is_empty());
    drop(registry_a);

    assert!(registry_b.get("com.example.swap_fill").is_none());
    assert!(registry_b.get("openpaintr.invert_colors").is_some());

    proceed_tx.send(()).expect("resume worker");

    let deadline = Instant::now() + Duration::from_secs(3);
    while session.rendering() {
        let _ = session.poll(notify.clone());
        assert!(Instant::now() < deadline, "render timed out");
        thread::sleep(Duration::from_millis(2));
    }

    let (pixels, _) = session.take_finished().expect("session finished");
    assert_eq!(pixels, vec![expected_pixel; 16]);
    Ok(())
}

#[test]
fn from_providers_adds_in_order_and_collects_rejections() {
    let first_valid = Arc::new(SwapFill::new(
        "com.example.first",
        Pixel([1, 2, 3, 255]),
        None,
    ));
    let duplicate = Arc::new(SwapFill::new(
        "com.example.first",
        Pixel([4, 5, 6, 255]),
        None,
    ));
    let reserved = Arc::new(SwapFill::new(
        "openpaintr.reserved",
        Pixel([7, 8, 9, 255]),
        None,
    ));
    let second_valid = Arc::new(SwapFill::new(
        "com.example.second",
        Pixel([10, 11, 12, 255]),
        None,
    ));

    struct ListProvider(Vec<Arc<dyn Operation>>);
    impl OperationProvider for ListProvider {
        fn entries(&self) -> Vec<Arc<dyn Operation>> {
            self.0.clone()
        }
    }

    let p1 = ListProvider(vec![first_valid]);
    let p2 = ListProvider(vec![duplicate, reserved, second_valid]);
    let (registry, rejected) =
        Registry::from_providers(&[(&p1, Origin::External), (&p2, Origin::External)]);

    let rejected_ids: Vec<_> = rejected.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(rejected_ids, ["com.example.first", "openpaintr.reserved"]);
    assert!(registry.get("com.example.first").is_some());
    assert!(registry.get("com.example.second").is_some());
    assert!(registry.get("openpaintr.reserved").is_none());
}

#[test]
fn history_entries_keep_owned_label_and_kind_after_registry_rebuild() -> io::Result<()> {
    let entry = Arc::new(SwapFill::new(
        "com.example.swap_fill",
        Pixel([12, 34, 56, 255]),
        None,
    ));
    let provider = SingleEntryProvider(entry);
    let (registry_a, rejected_a) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected_a.is_empty());

    let mut document = Document::new(4, 4)?;
    document.layer_pixels_mut(0)?.fill(Pixel([10, 20, 30, 255]));
    let mut editor = Editor::new(document);

    let swap_op = registry_a
        .get("com.example.swap_fill")
        .expect("entry present in registry A")
        .clone();
    let colors = (Pixel::default(), Pixel::default(), 0);
    apply_to_editor(
        &mut editor,
        swap_op.as_ref(),
        colors,
        &ParamBag::new(),
        &CancelToken::default(),
    )?;

    let invert_op = registry_a
        .get("openpaintr.invert_colors")
        .expect("native invert_colors present")
        .clone();
    apply_to_editor(
        &mut editor,
        invert_op.as_ref(),
        colors,
        &ParamBag::new(),
        &CancelToken::default(),
    )?;

    editor.add_layer()?;

    let (registry_b, rejected_b) = Registry::from_providers(&[]);
    assert!(rejected_b.is_empty());
    drop(registry_a);
    assert!(registry_b.get("com.example.swap_fill").is_none());

    let expected = vec![
        HistoryLabel::for_operation(
            "com.example.swap_fill",
            "test-swap-fill",
            OperationKind::Effect,
        ),
        HistoryLabel::for_operation(
            "openpaintr.invert_colors",
            "invert-colors",
            OperationKind::Adjustment,
        ),
        HistoryLabel::new("add-layer"),
    ];
    assert_eq!(
        editor.history_entries().cloned().collect::<Vec<_>>(),
        expected
    );

    while editor.undo()? {}
    assert_eq!(editor.history_entries().count(), 0);
    assert_eq!(
        editor.redo_entries().rev().cloned().collect::<Vec<_>>(),
        expected
    );

    while editor.redo()? {}
    assert_eq!(
        editor.history_entries().cloned().collect::<Vec<_>>(),
        expected
    );
    Ok(())
}
