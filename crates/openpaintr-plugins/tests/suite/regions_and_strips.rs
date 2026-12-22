//! Integration tests for `far-mirror` (declared source regions),
//! `row-diffusion` (ordered strips with carry), and earlier-contract rejection.

use crate::common;

use std::{
    fs, io,
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::{
    operations::{
        DefaultShortcuts, DialogKind, Operation, OperationContext, OperationDescriptor,
        OperationId, OperationKind, OperationSession, Origin, ParamBag, Registry, TileView,
        UiSchema, apply,
    },
    selection::{Selection, Shape},
};
use openpaintr_plugins::load_package;

fn entry(path: &Path, id: &str) -> io::Result<Arc<dyn Operation>> {
    let provider = load_package(path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    Ok(registry.get(id).expect("package entry").clone())
}

fn picture((width, height): (u32, u32)) -> Vec<Pixel> {
    (0..height)
        .flat_map(|y| {
            (0..width).map(move |x| {
                let r = ((x * 7 + y * 13 + ((x ^ y) & 0x3f)) % 256) as u8;
                let g = ((x * 11 + y * 5 + 31) % 256) as u8;
                let b = (((x * 3) ^ (y * 19)) % 256) as u8;
                let a = match (x + y * 3) % 5 {
                    0 => 0,
                    1 => 72,
                    2 => 180,
                    _ => 255,
                };
                Pixel([r, g, b, a])
            })
        })
        .collect()
}

fn context(size: (u32, u32), selection: Option<&Selection>) -> OperationContext {
    OperationContext {
        size,
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel([0, 0, 0, 255]),
        secondary: Pixel([255, 255, 255, 255]),
        selection_bounds: selection.and_then(|sel| sel.bounds(size)),
        seed: 0,
    }
}

fn mirror_reference(source: &[Pixel], (width, height): (u32, u32)) -> Vec<Pixel> {
    let mut out = Vec::with_capacity(source.len());
    for y in 0..height {
        let my = height - 1 - y;
        for x in 0..width {
            let mx = width - 1 - x;
            out.push(source[(my * width + mx) as usize]);
        }
    }
    out
}

/// Native reference operation that writes precomputed expected pixels per tile,
/// so the host applies the exact same selection compositing.
struct ExpectedOverlay {
    descriptor: OperationDescriptor,
    schema: UiSchema,
    width: u32,
    expected: Vec<Pixel>,
}

impl ExpectedOverlay {
    fn new(width: u32, expected: Vec<Pixel>) -> Self {
        Self {
            descriptor: OperationDescriptor {
                id: OperationId::native("openpaintr.test_mirror_ref"),
                label_key: "test-mirror-ref".into(),
                kind: OperationKind::Effect,
                category_key: Some("distort".into()),
                shortcut_action: None,
                shortcuts: DefaultShortcuts::default(),
                dialog: DialogKind::None,
                supports_repeat: false,
                order: 0,
            },
            schema: UiSchema::default(),
            width,
            expected,
        }
    }
}

impl Operation for ExpectedOverlay {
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
        _cancel: &CancelToken,
    ) -> io::Result<()> {
        let w = src.size.0 as usize;
        for y in 0..src.size.1 {
            let doc_row = (src.origin.1 + y) as usize * self.width as usize + src.origin.0 as usize;
            let dst_row = y as usize * w;
            out[dst_row..dst_row + w].copy_from_slice(&self.expected[doc_row..doc_row + w]);
        }
        Ok(())
    }
}

fn row_diffusion_reference(source: &[Pixel], (width, height): (u32, u32)) -> Vec<Pixel> {
    let mut out = source.to_vec();
    for x in 0..width as usize {
        let mut error: i16 = 0;
        for y in 0..height as usize {
            let idx = y * width as usize + x;
            let [r, _, _, a] = source[idx].0;
            let adjusted = i32::from(r) + i32::from(error);
            let q = if adjusted >= 128 { 255_u8 } else { 0_u8 };
            error =
                (adjusted - i32::from(q)).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
            out[idx] = Pixel([q, q, q, a]);
        }
    }
    out
}

#[test]
fn far_mirror_through_the_host() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("far-mirror");
    let op = entry(&path, "org.example.far-mirror/far-mirror")?;
    let size = (2600, 300);
    let source = picture(size);
    let expected = mirror_reference(&source, size);
    let params = ParamBag::new();

    let full = apply(
        op.as_ref(),
        context(size, None),
        &params,
        &source,
        None,
        &CancelToken::new(),
    )?;
    assert_eq!(full, expected);
    assert_ne!(full, source);

    let selection = Selection::new(Shape::Ellipse, (100, 20), (2500, 280));
    let mut partial_count = 0usize;
    for y in 0..size.1 {
        for x in 0..size.0 {
            if !matches!(selection.coverage_u8((x, y)), 0 | 255) {
                partial_count += 1;
            }
        }
    }
    assert!(partial_count > 0, "ellipse selection must be antialiased");

    let native_ref = ExpectedOverlay::new(size.0, expected);
    let expected_selected = apply(
        &native_ref,
        context(size, Some(&selection)),
        &params,
        &source,
        Some(&selection),
        &CancelToken::new(),
    )?;
    let actual_selected = apply(
        op.as_ref(),
        context(size, Some(&selection)),
        &params,
        &source,
        Some(&selection),
        &CancelToken::new(),
    )?;
    assert_eq!(actual_selected, expected_selected);
    Ok(())
}

#[test]
fn far_mirror_is_independent_of_threads() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("far-mirror");
    let op = entry(&path, "org.example.far-mirror/far-mirror")?;
    let size = (2600, 300);
    let source = picture(size);
    let params = ParamBag::new();
    let ctx = context(size, None);

    let first = apply(
        op.as_ref(),
        ctx.clone(),
        &params,
        &source,
        None,
        &CancelToken::new(),
    )?;
    let second = apply(
        op.as_ref(),
        ctx.clone(),
        &params,
        &source,
        None,
        &CancelToken::new(),
    )?;
    assert_eq!(first, second);

    let mut session = OperationSession::new(op, ctx, &source, None);
    let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    session.start_render(notify.clone());
    let deadline = Instant::now() + Duration::from_secs(30);
    while session.rendering() {
        let _ = session.poll(notify.clone());
        assert!(Instant::now() < deadline, "session render timed out");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        session.error().is_none(),
        "session failed: {:?}",
        session.error()
    );
    let (session_pixels, _) = session.take_finished().expect("session finished");
    assert_eq!(session_pixels, first);
    Ok(())
}

#[test]
fn row_diffusion_through_the_host() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("row-diffusion");
    let op = entry(&path, "org.example.row-diffusion/row-diffusion")?;
    let size = (70, 600);
    let source = picture(size);
    let expected = row_diffusion_reference(&source, size);

    let actual = apply(
        op.as_ref(),
        context(size, None),
        &ParamBag::new(),
        &source,
        None,
        &CancelToken::new(),
    )?;
    assert_eq!(actual, expected);
    assert_ne!(actual, source);

    // Verify strip boundaries (rows >= 256) depend on carry from earlier strips.
    let strip_two_independent =
        row_diffusion_reference(&source[(256 * 70) as usize..], (70, 600 - 256));
    assert_ne!(
        &actual[(256 * 70) as usize..],
        strip_two_independent.as_slice(),
        "carry must change subsequent strips"
    );
    Ok(())
}

#[test]
fn row_diffusion_with_a_selection() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("row-diffusion");
    let op = entry(&path, "org.example.row-diffusion/row-diffusion")?;
    let size = (70, 600);
    let source = picture(size);
    let selection = Selection::new(Shape::Ellipse, (10, 100), (60, 550));

    let out = apply(
        op.as_ref(),
        context(size, Some(&selection)),
        &ParamBag::new(),
        &source,
        Some(&selection),
        &CancelToken::new(),
    )?;
    assert_ne!(out, source);

    let ((x0, y0), (x1, y1)) = selection.bounds(size).expect("selection bounds");
    let mut outside_checked = 0usize;
    for y in 0..size.1 {
        for x in 0..size.0 {
            if x < x0 || x > x1 || y < y0 || y > y1 {
                let idx = (y * size.0 + x) as usize;
                assert_eq!(
                    out[idx], source[idx],
                    "pixel outside selection bounds ({x}, {y}) changed"
                );
                outside_checked += 1;
            }
        }
    }
    assert!(outside_checked > 0);
    Ok(())
}

/// The preview path (`OperationSession`) gives the same strips as a commit,
/// with a selection whose top is not on the 256-pixel grid.
#[test]
fn row_diffusion_preview_matches_the_commit() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("row-diffusion");
    let op = entry(&path, "org.example.row-diffusion/row-diffusion")?;
    let size = (70, 600);
    let source = picture(size);
    let selection = Selection::new(Shape::Rectangle, (5, 37), (64, 590));
    let ctx = context(size, Some(&selection));
    let params = ParamBag::new();

    let committed = apply(
        op.as_ref(),
        ctx.clone(),
        &params,
        &source,
        Some(&selection),
        &CancelToken::new(),
    )?;

    let mut session = OperationSession::new(op, ctx, &source, Some(&selection));
    let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
    session.start_render(notify.clone());
    let deadline = Instant::now() + Duration::from_secs(30);
    while session.rendering() {
        let _ = session.poll(notify.clone());
        assert!(Instant::now() < deadline, "session render timed out");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        session.error().is_none(),
        "session failed: {:?}",
        session.error()
    );
    let (preview, _) = session.take_finished().expect("session finished");
    assert_eq!(preview, committed);
    Ok(())
}

#[test]
fn box_blur_with_v1_manifest_fails_as_earlier_contract() {
    let wasm = common::sdk_build("box-blur");
    let pkg_dir = common::workspace_root().join("sdk/test-packages/box-blur");
    let ui = fs::read(pkg_dir.join("ui.json")).expect("read box-blur ui.json");
    let en = fs::read(pkg_dir.join("i18n/en-us.json")).expect("read box-blur en-us.json");
    let manifest_v1 = r#"{
  "schema_version": 1,
  "id": "org.example.box-blur",
  "name": "Box Blur",
  "version": "1.0.0",
  "api_version": "1.0",
  "author": "OpenPaintR",
  "license": "MIT",
  "wasm": "plugin.wasm",
  "entries": [
    {
      "key": "box-blur",
      "kind": "effect",
      "label": "menu.box_blur",
      "category": "blurs",
      "order": 20,
      "capabilities": {
        "needs_reduction": false,
        "max_halo_px": 16,
        "needs_seed": false,
        "supports_repeat": true,
        "gpu_wgsl": false
      }
    }
  ]
}"#;
    let (_dir, path) = common::write_zip_package(
        "box-blur-v1.openpdnr-plugin",
        &[
            ("manifest.json", manifest_v1.as_bytes()),
            ("ui.json", &ui),
            ("plugin.wasm", &wasm),
            ("i18n/en-us.json", &en),
        ],
    );
    let err = load_package(&path).err().expect("v1 manifest must fail");
    assert_eq!(
        common::diagnostic_key(&err),
        Some("plugin-error-earlier-contract")
    );
}
