//! `Operation` implementation backed by a sandboxed WebAssembly component.

use std::{
    io,
    sync::{Arc, Mutex, OnceLock},
    thread,
};

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::operations::{
    self as ops, BorderMode, ControlKind, DefaultShortcuts, Operation, OperationContext,
    OperationDescriptor, OperationId, OperationKind, ParamBag, ParamValue, Reduction, RenderPlan,
    Schedule, SourceBlock, SourceRect, Text, TileView, UiSchema,
};

use crate::{
    interface::EntryInterface,
    manifest::{EntryKind, Manifest, ManifestEntry},
    messages::{cancelled_error, capability_error, run_error},
    runtime::{Instance, PackageRuntime, Stop, wit},
};

/// Maximum linear memory an idle pooled instance may retain before eviction.
const MAX_RETAINED_MEMORY_BYTES: usize = 32 * 1024 * 1024;

/// Maximum live WASI resources an idle pooled instance may retain.
const MAX_RETAINED_RESOURCES: usize = 16;

/// Maximum bytes kept from a guest-returned error message.
const MAX_ERROR_BYTES: usize = 1024;

/// Maximum parameter entries accepted back from `validate-params`.
const MAX_RETURNED_PARAMS: usize = 256;

fn max_pool_instances() -> usize {
    static LIMIT: OnceLock<usize> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        thread::available_parallelism()
            .map_or(4, |n| n.get())
            .clamp(2, 16)
    })
}

fn should_retain_instance(memory_bytes: usize, resource_count: usize, pool_len: usize) -> bool {
    memory_bytes <= MAX_RETAINED_MEMORY_BYTES
        && resource_count <= MAX_RETAINED_RESOURCES
        && pool_len < max_pool_instances()
}

fn guest_error(entry_id: &str, message: String) -> io::Error {
    let bounded = if message.len() > MAX_ERROR_BYTES {
        let mut end = MAX_ERROR_BYTES;
        while end > 0 && !message.is_char_boundary(end) {
            end -= 1;
        }
        // Allocate a fresh bounded string so an oversized guest buffer is freed immediately.
        let mut fresh = String::with_capacity(end + '…'.len_utf8());
        fresh.push_str(&message[..end]);
        fresh.push('…');
        fresh
    } else {
        message
    };
    run_error(entry_id, bounded)
}

/// One operation registry entry backed by a WebAssembly component.
pub struct WasmOperation {
    descriptor: OperationDescriptor,
    schema: UiSchema,
    max_halo_px: u32,
    needs_reduction: bool,
    source_regions: bool,
    runtime: Arc<PackageRuntime>,
    pool: Mutex<Vec<Instance>>,
}

impl WasmOperation {
    pub(crate) fn new(
        manifest: &Manifest,
        entry: &ManifestEntry,
        interface: EntryInterface,
        runtime: Arc<PackageRuntime>,
    ) -> Self {
        let id = OperationId::new(format!("{}/{}", manifest.id, entry.key));
        let kind = match entry.kind {
            EntryKind::Adjustment => OperationKind::Adjustment,
            EntryKind::Effect => OperationKind::Effect,
        };
        let (shortcut_action, shortcuts) = match &entry.shortcut {
            Some(shortcut) => (
                Some(Text::from(shortcut.action.clone())),
                DefaultShortcuts {
                    paint_net: shortcut.paint_net.iter().cloned().map(Text::from).collect(),
                    adobe: shortcut.adobe.iter().cloned().map(Text::from).collect(),
                },
            ),
            None => (None, DefaultShortcuts::default()),
        };

        let descriptor = OperationDescriptor {
            id,
            label_key: Text::from(entry.label.clone()),
            kind,
            category_key: entry.category.clone().map(Text::from),
            shortcut_action,
            shortcuts,
            dialog: interface.dialog,
            supports_repeat: entry.capabilities.supports_repeat,
            order: entry.order,
        };

        Self {
            descriptor,
            schema: interface.schema,
            max_halo_px: entry.capabilities.max_halo_px,
            needs_reduction: entry.capabilities.needs_reduction,
            source_regions: entry.capabilities.source_regions,
            runtime,
            pool: Mutex::new(Vec::new()),
        }
    }

    fn id_str(&self) -> &str {
        self.descriptor.id.as_str()
    }

    /// Runs one call on a pooled instance with direct epoch-based cancellation
    /// and time-limit enforcement (no per-call watcher thread).
    fn with_instance<T>(
        &self,
        cancel: &CancelToken,
        run: impl FnOnce(&mut Instance) -> io::Result<T>,
    ) -> io::Result<T> {
        cancel.check()?;
        let pooled = self
            .pool
            .lock()
            .map_err(|err| run_error(self.id_str(), err.to_string()))?
            .pop();
        let mut instance = match pooled {
            Some(instance) => instance,
            None => self.runtime.instantiate(self.id_str(), cancel)?,
        };
        let result = {
            let _guard = instance.begin_call(cancel.clone());
            run(&mut instance)
        };
        match instance.stop_reason() {
            Some(Stop::Cancelled) => return Err(cancelled_error(self.id_str())),
            Some(Stop::TimeLimit) => {
                return Err(run_error(self.id_str(), "the call exceeded its time limit"));
            }
            None => {}
        }
        // Only clean, bounded instances return to the pool; trapped, high-memory,
        // or resource-leaking instances are dropped immediately.
        if result.is_ok() {
            instance.clear_cancel();
            let mut pool = self
                .pool
                .lock()
                .map_err(|err| run_error(self.id_str(), err.to_string()))?;
            if should_retain_instance(
                instance.memory_bytes(),
                instance.resource_count(),
                pool.len(),
            ) {
                pool.push(instance);
            }
        }
        result
    }
}

fn context(ctx: &ops::OperationContext) -> wit::OperationContext {
    wit::OperationContext {
        doc_width: ctx.size.0,
        doc_height: ctx.size.1,
        primary_rgba: ctx.primary.0.to_vec(),
        secondary_rgba: ctx.secondary.0.to_vec(),
        sel_bounds: ctx
            .selection_bounds
            .map(|(min, max)| (min.0, min.1, max.0, max.1)),
        seed: ctx.seed,
        dpi_x: ctx.dpi_x,
        dpi_y: ctx.dpi_y,
    }
}

fn ensure_wit_schema(schema: &UiSchema) -> io::Result<()> {
    if schema
        .controls()
        .any(|control| matches!(&control.kind, ControlKind::Curve { .. }))
    {
        return Err(capability_error("curve controls are native-only"));
    }
    Ok(())
}

fn params_to_wit(params: &ParamBag) -> io::Result<Vec<wit::ParamEntry>> {
    params
        .iter()
        .map(|(key, value)| {
            let val = match value {
                ParamValue::Float(v) => wit::ParamValue::Float32(v),
                ParamValue::Int(v) => wit::ParamValue::Int32(v),
                ParamValue::Bool(v) => wit::ParamValue::Boolean(v),
                ParamValue::Rgba(v) => wit::ParamValue::Rgba8(v.to_vec()),
                ParamValue::Choice(v) => wit::ParamValue::Choice(v),
                ParamValue::Seed(v) => wit::ParamValue::Seed(v),
                ParamValue::Pair(x, y) => wit::ParamValue::Pair((x, y)),
                ParamValue::Curve(_) => {
                    return Err(capability_error("curve parameters are native-only"));
                }
            };
            Ok(wit::ParamEntry {
                key: key.to_owned(),
                val,
            })
        })
        .collect()
}

fn params_from_wit(entry_id: &str, entries: Vec<wit::ParamEntry>) -> io::Result<ParamBag> {
    let mut bag = ParamBag::new();
    for entry in entries {
        let value = match entry.val {
            wit::ParamValue::Float32(v) => ParamValue::Float(v),
            wit::ParamValue::Int32(v) => ParamValue::Int(v),
            wit::ParamValue::Boolean(v) => ParamValue::Bool(v),
            wit::ParamValue::Rgba8(bytes) => {
                let rgba: [u8; 4] = bytes.try_into().map_err(|_| {
                    guest_error(
                        entry_id,
                        format!("invalid rgba8 length for parameter {}", entry.key),
                    )
                })?;
                ParamValue::Rgba(rgba)
            }
            wit::ParamValue::Choice(v) => ParamValue::Choice(v),
            wit::ParamValue::Seed(v) => ParamValue::Seed(v),
            wit::ParamValue::Pair((x, y)) => ParamValue::Pair(x, y),
        };
        bag.set(entry.key, value);
    }
    Ok(bag)
}

fn sources_to_wit(sources: &[SourceBlock]) -> io::Result<Vec<wit::SourceBlock>> {
    sources
        .iter()
        .map(|block| {
            Ok(wit::SourceBlock {
                rect: wit::SourceRect {
                    x: block.rect.x,
                    y: block.rect.y,
                    w: block.rect.w,
                    h: block.rect.h,
                },
                pixels: Pixel::to_rgba_bytes(&block.pixels)?,
            })
        })
        .collect()
}

impl Operation for WasmOperation {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn reduction(&self) -> Option<&dyn Reduction> {
        self.needs_reduction.then_some(self as &dyn Reduction)
    }

    fn validate(
        &self,
        ctx: &OperationContext,
        params: &ParamBag,
        cancel: &CancelToken,
    ) -> io::Result<ParamBag> {
        cancel.check()?;
        ensure_wit_schema(&self.schema)?;
        let normalized = self.schema.validate(params)?;
        let wit_ctx = context(ctx);
        let wit_params = params_to_wit(&normalized)?;
        let returned = self.with_instance(cancel, |instance| {
            instance
                .plugin
                .call_validate_params(&mut instance.store, &wit_ctx, &wit_params)
                .map_err(|err| run_error(self.id_str(), err.to_string()))?
                .map_err(|msg| guest_error(self.id_str(), msg))
        })?;
        if returned.len() > MAX_RETURNED_PARAMS {
            return Err(run_error(
                self.id_str(),
                format!(
                    "returned {} parameters (limit {MAX_RETURNED_PARAMS})",
                    returned.len()
                ),
            ));
        }
        let bag = params_from_wit(self.id_str(), returned)?;
        self.schema
            .validate(&bag)
            .map_err(|err| run_error(self.id_str(), err.to_string()))
    }

    fn plan(
        &self,
        ctx: &OperationContext,
        params: &ParamBag,
        cancel: &CancelToken,
    ) -> io::Result<RenderPlan> {
        cancel.check()?;
        let wit_ctx = context(ctx);
        let wit_params = params_to_wit(params)?;
        let plan = self.with_instance(cancel, |instance| {
            instance
                .plugin
                .call_plan_render(&mut instance.store, &wit_ctx, &wit_params)
                .map_err(|err| run_error(self.id_str(), err.to_string()))?
                .map_err(|msg| guest_error(self.id_str(), msg))
        })?;
        if plan.halo > self.max_halo_px {
            return Err(capability_error(format!(
                "halo {} exceeds max_halo_px {}",
                plan.halo, self.max_halo_px
            )));
        }
        let schedule = match plan.schedule {
            wit::Schedule::ParallelTiles => Schedule::ParallelTiles,
            wit::Schedule::OrderedStrips => Schedule::OrderedStrips,
        };
        if !plan.passes.is_empty() {
            let reason = if schedule == Schedule::OrderedStrips {
                "GPU passes are not supported with ordered strips"
            } else {
                "GPU passes are not supported in this slice"
            };
            return Err(capability_error(reason));
        }
        let border = match plan.border {
            wit::BorderMode::Clamp => BorderMode::Clamp,
            wit::BorderMode::Mirror => BorderMode::Mirror,
            wit::BorderMode::Wrap => BorderMode::Wrap,
            wit::BorderMode::Transparent => BorderMode::Transparent,
        };
        Ok(RenderPlan {
            halo: plan.halo,
            border,
            schedule,
        })
    }

    fn source_regions(
        &self,
        ctx: &OperationContext,
        params: &ParamBag,
        origin: (u32, u32),
        size: (u32, u32),
        halo: u32,
        cancel: &CancelToken,
    ) -> io::Result<Vec<SourceRect>> {
        if !self.source_regions {
            return Ok(Vec::new());
        }
        cancel.check()?;
        let wit_ctx = context(ctx);
        let wit_params = params_to_wit(params)?;
        let region = wit::TileRegion {
            out_x: origin.0,
            out_y: origin.1,
            out_w: size.0,
            out_h: size.1,
            halo,
        };
        let mut rects = self.with_instance(cancel, |instance| {
            instance
                .plugin
                .call_source_regions(&mut instance.store, &wit_ctx, &wit_params, region)
                .map_err(|err| run_error(self.id_str(), err.to_string()))?
                .map_err(|msg| guest_error(self.id_str(), msg))
        })?;
        // Keep at most `MAX_SOURCE_RECTS + 1` entries so `host.rs` still observes
        // budget overflow, tries tile quarter-subdivision, and emits localized
        // `SOURCE_TOO_LARGE` when subdivision cannot fit.
        rects.truncate(ops::MAX_SOURCE_RECTS + 1);
        Ok(rects
            .into_iter()
            .map(|rect| SourceRect {
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: rect.h,
            })
            .collect())
    }

    fn render_tile(
        &self,
        ctx: &OperationContext,
        params: &ParamBag,
        reduction: Option<&[u8]>,
        src: &TileView<'_>,
        out: &mut [Pixel],
        cancel: &CancelToken,
    ) -> io::Result<()> {
        cancel.check()?;
        let region = wit::TileRegion {
            out_x: src.origin.0,
            out_y: src.origin.1,
            out_w: src.size.0,
            out_h: src.size.1,
            halo: src.halo,
        };
        let wit_ctx = context(ctx);
        let wit_params = params_to_wit(params)?;
        let bytes = Pixel::as_rgba_bytes(src.pixels);
        let wit_sources = sources_to_wit(src.sources)?;
        let result = self.with_instance(cancel, |instance| {
            instance
                .plugin
                .call_render_tile(
                    &mut instance.store,
                    &wit_ctx,
                    &wit_params,
                    region,
                    bytes,
                    &wit_sources,
                    reduction,
                )
                .map_err(|err| run_error(self.id_str(), err.to_string()))?
                .map_err(|msg| guest_error(self.id_str(), msg))
        })?;
        if result.len() != out.len() * 4 {
            return Err(run_error(
                self.id_str(),
                format!(
                    "returned {} bytes for {} output pixels",
                    result.len(),
                    out.len()
                ),
            ));
        }
        Pixel::as_rgba_bytes_mut(out).copy_from_slice(&result);
        Ok(())
    }

    fn render_strip(
        &self,
        ctx: &OperationContext,
        params: &ParamBag,
        reduction: Option<&[u8]>,
        src: &TileView<'_>,
        carry: Option<&[u8]>,
        out: &mut [Pixel],
        cancel: &CancelToken,
    ) -> io::Result<Vec<u8>> {
        cancel.check()?;
        let region = wit::TileRegion {
            out_x: src.origin.0,
            out_y: src.origin.1,
            out_w: src.size.0,
            out_h: src.size.1,
            halo: src.halo,
        };
        let wit_ctx = context(ctx);
        let wit_params = params_to_wit(params)?;
        let bytes = Pixel::as_rgba_bytes(src.pixels);
        let wit_sources = sources_to_wit(src.sources)?;
        let strip = self.with_instance(cancel, |instance| {
            instance
                .plugin
                .call_render_strip(
                    &mut instance.store,
                    &wit_ctx,
                    &wit_params,
                    region,
                    bytes,
                    &wit_sources,
                    reduction,
                    carry,
                )
                .map_err(|err| run_error(self.id_str(), err.to_string()))?
                .map_err(|msg| guest_error(self.id_str(), msg))
        })?;
        if strip.pixels.len() != out.len() * 4 {
            return Err(run_error(
                self.id_str(),
                format!(
                    "returned {} bytes for {} output pixels",
                    strip.pixels.len(),
                    out.len()
                ),
            ));
        }
        Pixel::as_rgba_bytes_mut(out).copy_from_slice(&strip.pixels);
        Ok(strip.carry)
    }
}

/// The reduction bridge: a guest that declares `needs_reduction` is called
/// through the same pooled instances, with the same cancellation and limits.
impl Reduction for WasmOperation {
    fn reduce_tile(
        &self,
        ctx: &OperationContext,
        params: &ParamBag,
        src: &TileView<'_>,
        coverage: Option<&[u8]>,
        cancel: &CancelToken,
    ) -> io::Result<Vec<u8>> {
        cancel.check()?;
        let region = wit::TileRegion {
            out_x: src.origin.0,
            out_y: src.origin.1,
            out_w: src.size.0,
            out_h: src.size.1,
            halo: src.halo,
        };
        let wit_ctx = context(ctx);
        let wit_params = params_to_wit(params)?;
        let bytes = Pixel::as_rgba_bytes(src.pixels);
        self.with_instance(cancel, |instance| {
            instance
                .plugin
                .call_reduce_tile(
                    &mut instance.store,
                    &wit_ctx,
                    &wit_params,
                    region,
                    bytes,
                    coverage,
                )
                .map_err(|err| run_error(self.id_str(), err.to_string()))?
                .map_err(|msg| guest_error(self.id_str(), msg))
        })
    }

    fn finish(
        &self,
        ctx: &OperationContext,
        params: &ParamBag,
        partials: Vec<Vec<u8>>,
        cancel: &CancelToken,
    ) -> io::Result<Vec<u8>> {
        cancel.check()?;
        let wit_ctx = context(ctx);
        let wit_params = params_to_wit(params)?;
        self.with_instance(cancel, |instance| {
            instance
                .plugin
                .call_finish_reduction(&mut instance.store, &wit_ctx, &wit_params, &partials)
                .map_err(|err| run_error(self.id_str(), err.to_string()))?
                .map_err(|msg| guest_error(self.id_str(), msg))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_error_truncates_safely_and_releases_oversized_capacity() {
        let long = "é".repeat(MAX_ERROR_BYTES);
        let err = guest_error("org.example.pkg/op", long);
        let text = err.to_string();
        assert!(text.contains('…'));
        assert!(
            text.len() < MAX_ERROR_BYTES + 128,
            "guest error message must remain bounded, got {} bytes",
            text.len()
        );
        // `params_from_wit` also routes oversized parameter keys through `guest_error`.
        let bad_entry = wit::ParamEntry {
            key: "k".repeat(MAX_ERROR_BYTES * 4),
            val: wit::ParamValue::Rgba8(vec![1, 2]),
        };
        let param_err = params_from_wit("org.example.pkg/op", vec![bad_entry])
            .expect_err("short rgba8 must fail");
        assert!(param_err.to_string().len() < MAX_ERROR_BYTES + 128);
    }

    #[test]
    fn pool_retention_policy_evicts_high_memory_leaky_or_excess_instances() {
        assert!(should_retain_instance(1024 * 1024, 0, 0));
        assert!(!should_retain_instance(MAX_RETAINED_MEMORY_BYTES + 1, 0, 0));
        assert!(!should_retain_instance(1024, MAX_RETAINED_RESOURCES + 1, 0));
        assert!(!should_retain_instance(1024, 0, max_pool_instances()));
    }
}

#[cfg(test)]
mod curve_boundary_tests {
    use super::*;

    #[test]
    fn native_curve_values_and_controls_are_rejected_cleanly() {
        let points = ops::CurvePoints::new(&[(0, 0), (255, 255)]).expect("identity");
        let params = ParamBag::new().with("curve", ParamValue::Curve(points));
        assert!(params_to_wit(&params).is_err());
        let schema = UiSchema {
            nodes: vec![ops::UiNode::Control(ops::ControlSpec {
                key: "curve".into(),
                label_key: "curve".into(),
                enabled_if: None,
                kind: ControlKind::Curve {
                    default: ops::CurvePoints::default(),
                },
            })],
        };
        assert!(ensure_wit_schema(&schema).is_err());
    }
}
