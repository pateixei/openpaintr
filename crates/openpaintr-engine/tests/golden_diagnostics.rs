//! Pins the `Diagnostic` errors (`ErrorKind`, localization key, and rendered
//! `Display` text) produced through public core, codec, and engine APIs before
//! plugin-engine changes add named arguments to `Diagnostic`.

use std::{fs, io, path::Path, sync::Arc};

use openpaintr_codecs::{Job, Registry as CodecRegistry};
use openpaintr_core::{CancelToken, Diagnostic, Document, Pixel, ReadLimits};
use openpaintr_engine::{
    files::{self, SaveFormat},
    operations::{
        DefaultShortcuts, DialogKind, Operation, OperationContext, OperationDescriptor,
        OperationId, OperationKind, OperationProvider, Origin, ParamBag, ParamValue, Registry,
        TileView, UiSchema, apply, apply_to_document,
    },
};

struct TestOp {
    descriptor: OperationDescriptor,
    schema: UiSchema,
}

impl TestOp {
    fn new(id: &str) -> Self {
        Self {
            descriptor: OperationDescriptor {
                id: OperationId::new(id.to_owned()),
                label_key: "test".into(),
                kind: OperationKind::Adjustment,
                category_key: None,
                shortcut_action: None,
                shortcuts: DefaultShortcuts::default(),
                dialog: DialogKind::None,
                supports_repeat: false,
                order: 0,
            },
            schema: UiSchema::default(),
        }
    }
}

impl Operation for TestOp {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn render_tile(
        &self,
        _: &OperationContext,
        _: &ParamBag,
        _: Option<&[u8]>,
        _: &TileView<'_>,
        _: &mut [Pixel],
        _: &CancelToken,
    ) -> io::Result<()> {
        Ok(())
    }
}

struct SingleProvider(&'static str);

impl OperationProvider for SingleProvider {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        vec![Arc::new(TestOp::new(self.0))]
    }
}

fn describe(case: &str, error: &io::Error) -> String {
    let diagnostic = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Diagnostic>())
        .unwrap_or_else(|| panic!("{case}: expected Diagnostic inside io::Error, got {error:?}"));
    assert_eq!(error.to_string(), diagnostic.to_string(), "{case}");
    format!(
        "{case} | {:?} | {} | {}",
        error.kind(),
        diagnostic.key(),
        diagnostic
    )
}

const EXPECTED: &str = "\
invalid_parameter | InvalidInput | operation-invalid-parameter | Invalid operation parameter
invalid_preview_size | InvalidInput | invalid-preview-size | Invalid preview size
cancelled_operation | Other | error.cancelled | The operation was cancelled.
reserved_operation_id | InvalidInput | operation-reserved-id | This identifier is reserved for OpenPaintR's own operations
duplicate_operation_id | InvalidInput | operation-duplicate | An operation with this identifier is already registered
invalid_operation_description | InvalidInput | operation-invalid-description | The operation describes itself incorrectly
missing_layer_index | InvalidInput | error.layer-missing | Layer not found.
empty_canvas | InvalidData | error.empty-canvas | The canvas is empty.
unknown_save_format | Unsupported | error.unsupported-format | Unsupported file format.
invalid_save_option | InvalidInput | error.invalid-option | Invalid save option.
invalid_png_file | InvalidData | error.png-invalid | The PNG file is invalid, incomplete, or incompatible.
oversized_file_read | InvalidData | error.file-too-large | The file is too large.";

#[test]
fn diagnostics_match_golden_keys_kinds_and_messages() -> io::Result<()> {
    let registry = Registry::builtin();
    let codec_registry = CodecRegistry::builtin();
    let cancel = CancelToken::default();
    let ctx_1x1 = OperationContext {
        size: (1, 1),
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel::default(),
        secondary: Pixel::default(),
        selection_bounds: None,
        seed: 0,
    };

    let mut actual = Vec::new();

    // 1. Parameter value of wrong type for schema validation.
    let err = apply(
        registry
            .get("openpaintr.brightness_contrast")
            .expect("registered")
            .as_ref(),
        ctx_1x1.clone(),
        &ParamBag::new().with("brightness", ParamValue::Bool(true)),
        &[Pixel::default()],
        None,
        &cancel,
    )
    .expect_err("wrong parameter type");
    actual.push(describe("invalid_parameter", &err));

    // 2. Source pixel buffer length does not match OperationContext::size.
    let err = apply(
        registry
            .get("openpaintr.invert_colors")
            .expect("registered")
            .as_ref(),
        OperationContext {
            size: (4, 4),
            ..ctx_1x1.clone()
        },
        &ParamBag::new(),
        &[],
        None,
        &cancel,
    )
    .expect_err("mismatched buffer size");
    actual.push(describe("invalid_preview_size", &err));

    // 3. Pre-cancelled token stops reduction/preparation.
    let cancelled = CancelToken::new();
    cancelled.cancel();
    let err = apply(
        registry
            .get("openpaintr.auto_level")
            .expect("registered")
            .as_ref(),
        ctx_1x1,
        &ParamBag::new(),
        &[Pixel::default()],
        None,
        &cancelled,
    )
    .expect_err("cancelled operation");
    actual.push(describe("cancelled_operation", &err));

    // 4. External provider attempts to register under reserved `openpaintr.` prefix.
    let mut reg = Registry::builtin();
    let rejected = reg.add(&SingleProvider("openpaintr.custom"), Origin::External);
    assert_eq!(rejected.len(), 1);
    actual.push(describe("reserved_operation_id", &rejected[0].1));

    // 5. External provider registers the same operation identifier twice.
    let mut reg = Registry::builtin();
    assert!(
        reg.add(&SingleProvider("com.example.dup"), Origin::External)
            .is_empty()
    );
    let rejected = reg.add(&SingleProvider("com.example.dup"), Origin::External);
    assert_eq!(rejected.len(), 1);
    actual.push(describe("duplicate_operation_id", &rejected[0].1));

    // 6. External provider registers an entry with an empty identifier.
    let mut reg = Registry::builtin();
    let rejected = reg.add(&SingleProvider(""), Origin::External);
    assert_eq!(rejected.len(), 1);
    actual.push(describe("invalid_operation_description", &rejected[0].1));

    // 7. Missing layer index passed to `apply_to_document`.
    let mut doc = Document::new(4, 4)?;
    let err = apply_to_document(
        registry
            .get("openpaintr.invert_colors")
            .expect("registered")
            .as_ref(),
        &mut doc,
        Some(99),
        (Pixel::default(), Pixel::default(), 0),
        &ParamBag::new(),
        &cancel,
    )
    .expect_err("missing layer index");
    actual.push(describe("missing_layer_index", &err));

    // 8. Zero-sized document creation.
    let err = match Document::new(0, 0) {
        Ok(_) => panic!("expected empty canvas error"),
        Err(err) => err,
    };
    actual.push(describe("empty_canvas", &err));

    // 9. Unknown save format identifier.
    let err = match SaveFormat::new(&codec_registry, "unknown.format") {
        Ok(_) => panic!("expected unsupported format error"),
        Err(err) => err,
    };
    actual.push(describe("unknown_save_format", &err));

    // 10. Unknown save option key on a valid format.
    let mut png = SaveFormat::new(&codec_registry, "openpaintr.png")?;
    let err = png
        .set_text("nonexistent", "1")
        .expect_err("invalid save option");
    actual.push(describe("invalid_save_option", &err));

    // 11 & 12. Corrupted PNG file and oversized file read through `files::read_document*`.
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("golden-diagnostics-{}", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory)?;

    let valid_png_bytes = png.encode(&doc)?;
    let truncated_path = directory.join("truncated.png");
    let valid_path = directory.join("valid.png");
    fs::write(
        &truncated_path,
        &valid_png_bytes[..valid_png_bytes.len() / 2],
    )?;
    fs::write(&valid_path, &valid_png_bytes)?;

    let truncated_err = match files::read_document(&codec_registry, &truncated_path) {
        Ok(_) => panic!("expected invalid PNG error"),
        Err(err) => err,
    };
    actual.push(describe("invalid_png_file", &truncated_err));

    let strict_job = Job {
        limits: ReadLimits {
            max_bytes: 8,
            ..ReadLimits::default()
        },
        cancel: &cancel,
        progress: &|_| {},
    };
    let oversized_err = match files::read_document_with(&codec_registry, &valid_path, &strict_job) {
        Ok(_) => panic!("expected file too large error"),
        Err(err) => err,
    };
    actual.push(describe("oversized_file_read", &oversized_err));

    fs::remove_dir_all(&directory)?;

    let actual_text = actual.join("\n");
    assert_eq!(actual_text, EXPECTED, "actual diagnostics:\n{actual_text}");
    Ok(())
}
