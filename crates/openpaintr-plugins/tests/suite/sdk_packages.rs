//! The packages built with `openpdnr-plugin-sdk` (`sdk/test-packages/`), run
//! through the registry, and the sandbox behavior of the misbehaving ones.

use crate::common;

use std::{io, path::Path, sync::Arc, thread, time::Duration, time::Instant};

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::operations::{
    Operation, OperationContext, OperationKind, OperationProvider, Origin, ParamBag, ParamValue,
    Reduction, Registry, TileView,
};
use openpaintr_plugins::{RuntimeLimits, load_package, load_package_with};

/// A picture of `size` with varied colors and alphas.
struct Picture {
    size: (u32, u32),
    pixels: Vec<Pixel>,
}

fn picture(size: (u32, u32)) -> Picture {
    let pixels = (0..size.1)
        .flat_map(|y| {
            (0..size.0).map(move |x| {
                Pixel([
                    (x * 5) as u8,
                    (y * 7) as u8,
                    ((x * 13) ^ (y * 29)) as u8,
                    (40 + ((x + y) * 9) % 216) as u8,
                ])
            })
        })
        .collect();
    Picture { size, pixels }
}

/// The output area of a render: its origin and size in the picture, and the halo.
#[derive(Clone, Copy)]
struct Region {
    origin: (u32, u32),
    size: (u32, u32),
    halo: u32,
}

fn context(size: (u32, u32), seed: u64) -> OperationContext {
    OperationContext {
        size,
        dpi_x: 96.0,
        dpi_y: 96.0,
        primary: Pixel([0, 0, 0, 255]),
        secondary: Pixel([255, 255, 255, 255]),
        selection_bounds: None,
        seed,
    }
}

/// The input of `region`, read from `picture` and clamped at its borders, as the host expands it.
fn expanded(picture: &Picture, region: Region) -> Vec<Pixel> {
    let halo = i64::from(region.halo);
    let (width, height) = (i64::from(picture.size.0), i64::from(picture.size.1));
    let mut out = Vec::new();
    for y in -halo..(i64::from(region.size.1) + halo) {
        for x in -halo..(i64::from(region.size.0) + halo) {
            let sx = (i64::from(region.origin.0) + x).clamp(0, width - 1);
            let sy = (i64::from(region.origin.1) + y).clamp(0, height - 1);
            out.push(picture.pixels[(sy * width + sx) as usize]);
        }
    }
    out
}

fn render_region(
    entry: &dyn Operation,
    context: &OperationContext,
    params: &ParamBag,
    reduction: Option<&[u8]>,
    picture: &Picture,
    region: Region,
) -> io::Result<Vec<Pixel>> {
    render_region_with(
        entry,
        context,
        params,
        reduction,
        picture,
        region,
        &CancelToken::new(),
    )
}

fn render_region_with(
    entry: &dyn Operation,
    context: &OperationContext,
    params: &ParamBag,
    reduction: Option<&[u8]>,
    picture: &Picture,
    region: Region,
    cancel: &CancelToken,
) -> io::Result<Vec<Pixel>> {
    let pixels = expanded(picture, region);
    let tile = TileView {
        origin: region.origin,
        size: region.size,
        halo: region.halo,
        pixels: &pixels,
        sources: &[],
    };
    let mut out = vec![Pixel::default(); (region.size.0 * region.size.1) as usize];
    entry.render_tile(context, params, reduction, &tile, &mut out, cancel)?;
    Ok(out)
}

/// The registry entry `id` of the package at `path`.
fn entry(path: &Path, id: &str) -> io::Result<Arc<dyn Operation>> {
    let provider = load_package(path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    Ok(registry.get(id).expect("package entry").clone())
}

fn whole(picture: &Picture, halo: u32) -> Region {
    Region {
        origin: (0, 0),
        size: picture.size,
        halo,
    }
}

// --- invert colors -----------------------------------------------------------

#[test]
fn invert_colors_matches_the_native_entry() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("invert-colors");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");

    let native = registry.get("openpaintr.invert_colors").expect("native");
    let package_id = format!("{}/invert-colors", common::PACKAGE_ID);
    let wasm = registry.get(&package_id).expect("package entry");

    let source = picture((64, 48));
    let region = whole(&source, 0);
    let context = context(source.size, 0);
    let params = ParamBag::new();

    let native_out = render_region(native.as_ref(), &context, &params, None, &source, region)?;
    let wasm_out = render_region(wasm.as_ref(), &context, &params, None, &source, region)?;

    assert_eq!(wasm_out, native_out);
    assert_ne!(wasm_out, source.pixels);
    Ok(())
}

#[test]
fn the_entry_is_an_ordinary_adjustment() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("invert-colors");
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");

    let adjustments: Vec<_> = registry.of_kind(OperationKind::Adjustment).collect();
    let expected_id = format!("{}/invert-colors", common::PACKAGE_ID);
    let last = adjustments.last().expect("at least one adjustment");
    assert_eq!(last.descriptor().id.as_str(), expected_id);
    assert_eq!(last.descriptor().kind, OperationKind::Adjustment);
    assert!(last.reduction().is_none());
    assert!(
        adjustments[..adjustments.len() - 1]
            .iter()
            .all(|entry| entry.descriptor().id.as_str().starts_with("openpaintr."))
    );
    Ok(())
}

// --- box blur ----------------------------------------------------------------

/// The integer box mean over a `(2r+1)²` window, with the picture's borders clamped.
fn blur_reference(picture: &Picture, radius: i64) -> Vec<Pixel> {
    let count = ((2 * radius + 1) * (2 * radius + 1)) as u32;
    let (width, height) = (i64::from(picture.size.0), i64::from(picture.size.1));
    let mut out = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let mut sums = [0u32; 4];
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    let sx = (x + dx).clamp(0, width - 1);
                    let sy = (y + dy).clamp(0, height - 1);
                    let pixel = picture.pixels[(sy * width + sx) as usize];
                    for (sum, channel) in sums.iter_mut().zip(pixel.0) {
                        *sum += u32::from(channel);
                    }
                }
            }
            out.push(Pixel(sums.map(|sum| (sum / count) as u8)));
        }
    }
    out
}

fn radius_params(radius: i32) -> ParamBag {
    let mut params = ParamBag::new();
    params.set(String::from("radius"), ParamValue::Int(radius));
    params
}

#[test]
fn box_blur_matches_the_reference() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("box-blur");
    let wasm = entry(&path, "org.example.box-blur/box-blur")?;
    let source = picture((40, 30));
    let out = render_region(
        wasm.as_ref(),
        &context(source.size, 0),
        &radius_params(2),
        None,
        &source,
        whole(&source, 2),
    )?;
    assert_eq!(out, blur_reference(&source, 2));
    Ok(())
}

#[test]
fn box_blur_with_two_tiles_matches_the_whole() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("box-blur");
    let wasm = entry(&path, "org.example.box-blur/box-blur")?;
    let source = picture((40, 30));
    let context = context(source.size, 0);
    let params = radius_params(2);

    let whole_out = render_region(
        wasm.as_ref(),
        &context,
        &params,
        None,
        &source,
        whole(&source, 2),
    )?;
    let left = render_region(
        wasm.as_ref(),
        &context,
        &params,
        None,
        &source,
        Region {
            origin: (0, 0),
            size: (20, 30),
            halo: 2,
        },
    )?;
    let right = render_region(
        wasm.as_ref(),
        &context,
        &params,
        None,
        &source,
        Region {
            origin: (20, 0),
            size: (20, 30),
            halo: 2,
        },
    )?;

    let mut combined = Vec::new();
    for y in 0..30 {
        combined.extend_from_slice(&left[y * 20..(y + 1) * 20]);
        combined.extend_from_slice(&right[y * 20..(y + 1) * 20]);
    }
    assert_eq!(combined, whole_out);
    Ok(())
}

// --- histogram mean ----------------------------------------------------------

/// The mean of `(R + G + B) × weight`, where the weight is the coverage or 255,
/// applied to every pixel.
fn histogram_reference(picture: &Picture, coverage: Option<&[u8]>) -> Vec<Pixel> {
    let (mut sum, mut weight_sum) = (0u64, 0u64);
    for (index, pixel) in picture.pixels.iter().enumerate() {
        let weight = coverage.map_or(255, |coverage| coverage[index]) as u64;
        sum += (u64::from(pixel.0[0]) + u64::from(pixel.0[1]) + u64::from(pixel.0[2])) * weight;
        weight_sum += weight;
    }
    let mean = if weight_sum == 0 {
        128
    } else {
        (sum / (3 * weight_sum)) as i32
    };
    let shift = 128 - mean;
    let lift = |channel: u8| (i32::from(channel) + shift).clamp(0, 255) as u8;
    picture
        .pixels
        .iter()
        .map(|pixel| {
            Pixel([
                lift(pixel.0[0]),
                lift(pixel.0[1]),
                lift(pixel.0[2]),
                pixel.0[3],
            ])
        })
        .collect()
}

#[test]
fn histogram_mean_uses_the_selection_coverage() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("histogram-mean");
    let wasm = entry(&path, "org.example.histogram-mean/histogram-mean")?;
    let reduction: &dyn Reduction = wasm.reduction().expect("histogram-mean reduces");
    let source = picture((16, 8));
    let context = context(source.size, 0);
    let params = ParamBag::new();
    let cancel = CancelToken::new();
    let tile = TileView {
        origin: (0, 0),
        size: source.size,
        halo: 0,
        pixels: &source.pixels,
        sources: &[],
    };
    let count = source.pixels.len();

    let reduce = |coverage: Option<&[u8]>| -> io::Result<Vec<u8>> {
        let partial = reduction.reduce_tile(&context, &params, &tile, coverage, &cancel)?;
        reduction.finish(&context, &params, vec![partial], &cancel)
    };

    let whole_reduction = reduce(None)?;
    let out_whole = render_region(
        wasm.as_ref(),
        &context,
        &params,
        Some(&whole_reduction),
        &source,
        whole(&source, 0),
    )?;
    assert_eq!(out_whole, histogram_reference(&source, None));

    // The first half of the pixels is selected in full, the second half not at all.
    let coverage: Vec<u8> = (0..count)
        .map(|index| if index < count / 2 { 255 } else { 0 })
        .collect();
    let half_reduction = reduce(Some(&coverage))?;
    let out_half = render_region(
        wasm.as_ref(),
        &context,
        &params,
        Some(&half_reduction),
        &source,
        whole(&source, 0),
    )?;
    assert_eq!(
        out_half,
        histogram_reference(&source, Some(&coverage)),
        "reduction with coverage"
    );
    assert_ne!(out_whole, out_half, "coverage changes the mean");
    Ok(())
}

// --- seeded noise ------------------------------------------------------------

/// FNV-1a, 64-bit: the portability check of the noise output.
fn fnv1a(bytes: impl Iterator<Item = u8>) -> u64 {
    bytes.fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn noise_params(seed: u64) -> ParamBag {
    let mut params = ParamBag::new();
    params.set(String::from("intensity"), ParamValue::Float(25.0));
    params.set(String::from("mono"), ParamValue::Bool(false));
    params.set(String::from("seed"), ParamValue::Seed(seed));
    params
}

/// The FNV-1a hash of the noise output for the 64 × 48 picture, seed 42,
/// intensity 25, and monochrome off. Computed by the first run of this test on
/// Linux x86_64. It must be checked again on Windows and macOS, on both
/// architectures, before the portability claim of step 4 is accepted.
const NOISE_HASH: u64 = 0x401f_370b_11c7_2c36;

#[test]
fn seeded_noise_is_deterministic() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("seeded-noise");
    let wasm = entry(&path, "com.example.openpaintr.noise/add-noise")?;
    let source = picture((64, 48));
    let context = context(source.size, 0);
    let run = |seed| {
        render_region(
            wasm.as_ref(),
            &context,
            &noise_params(seed),
            None,
            &source,
            whole(&source, 0),
        )
    };

    let first = run(42)?;
    assert_eq!(first, run(42)?, "the same seed gives the same bytes");
    assert_ne!(first, run(43)?, "another seed changes the noise");
    assert_ne!(first, source.pixels, "the noise changes the picture");

    let hash = fnv1a(first.iter().flat_map(|pixel| pixel.0));
    assert_eq!(hash, NOISE_HASH, "noise hash is {hash:#018x}");
    Ok(())
}

// --- misbehaving packages ----------------------------------------------------

/// Runs one 4 × 4 tile through `entry` with `cancel`.
fn render_once(entry: &dyn Operation, cancel: &CancelToken) -> io::Result<()> {
    let picture = picture((4, 4));
    let context = context(picture.size, 0);
    render_region_with(
        entry,
        &context,
        &ParamBag::new(),
        None,
        &picture,
        whole(&picture, 0),
        cancel,
    )
    .map(|_| ())
}

fn first_entry(path: &Path, limits: RuntimeLimits) -> io::Result<Arc<dyn Operation>> {
    let provider = load_package_with(path, limits)?;
    Ok(provider.entries().into_iter().next().expect("one entry"))
}

fn short_limits(time: Duration) -> RuntimeLimits {
    RuntimeLimits {
        time,
        memory_bytes: RuntimeLimits::DEFAULT.memory_bytes,
        compile_timeout: RuntimeLimits::DEFAULT.compile_timeout,
    }
}

/// Compiles and instantiates `entry` into its instance pool by running `plan`,
/// so timing tests measure only the guest call itself.
fn warm_entry(entry: &dyn Operation) -> io::Result<()> {
    let ctx = context((4, 4), 0);
    entry.plan(&ctx, &ParamBag::new(), &CancelToken::new())?;
    Ok(())
}

#[test]
fn a_cancelled_call_stops_within_a_second() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("misbehaving-loop");
    let entry = first_entry(&path, RuntimeLimits::DEFAULT)?;
    warm_entry(entry.as_ref())?;

    let cancel = CancelToken::new();
    let (result, finished_at, cancelled_at) = thread::scope(|scope| {
        let canceller = scope.spawn(|| {
            thread::sleep(Duration::from_millis(100));
            let at = Instant::now();
            cancel.cancel();
            at
        });
        let result = render_once(entry.as_ref(), &cancel);
        let finished_at = Instant::now();
        let cancelled_at = canceller.join().expect("canceller thread");
        (result, finished_at, cancelled_at)
    });
    let elapsed = finished_at.saturating_duration_since(cancelled_at);

    let err = result.expect_err("a looping call must not succeed");
    assert_eq!(common::diagnostic_key(&err), Some("plugin-error-cancelled"));
    assert!(
        elapsed < Duration::from_secs(1),
        "stopped after {elapsed:?}"
    );
    Ok(())
}

#[test]
fn a_call_stops_at_the_time_limit() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("misbehaving-loop");
    let limit = Duration::from_millis(200);
    let entry = first_entry(&path, short_limits(limit))?;
    warm_entry(entry.as_ref())?;

    let started = Instant::now();
    let err = render_once(entry.as_ref(), &CancelToken::new()).expect_err("must time out");
    let elapsed = started.elapsed();

    assert_eq!(common::diagnostic_key(&err), Some("plugin-error-run"));
    assert!(
        elapsed < limit + Duration::from_secs(1),
        "stopped after {elapsed:?}"
    );
    Ok(())
}

#[test]
fn growing_memory_past_the_limit_fails_the_call() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("misbehaving-alloc");
    let entry = first_entry(&path, RuntimeLimits::DEFAULT)?;

    let err = render_once(entry.as_ref(), &CancelToken::new()).expect_err("must fail");
    assert_eq!(common::diagnostic_key(&err), Some("plugin-error-run"));
    Ok(())
}

#[test]
fn a_trapping_call_is_reported_and_the_next_call_runs() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("misbehaving-trap");
    let entry = first_entry(&path, RuntimeLimits::DEFAULT)?;

    for _ in 0..2 {
        let err = render_once(entry.as_ref(), &CancelToken::new()).expect_err("must trap");
        assert_eq!(common::diagnostic_key(&err), Some("plugin-error-run"));
    }
    Ok(())
}

#[test]
fn a_component_with_a_forbidden_import_is_refused_at_its_first_call() -> io::Result<()> {
    let (_dir, path) = common::sdk_package("misbehaving-imports-fs");
    let entry = first_entry(&path, RuntimeLimits::DEFAULT)?;

    let err = render_once(entry.as_ref(), &CancelToken::new()).expect_err("must be refused");
    assert_eq!(common::diagnostic_key(&err), Some("plugin-error-import"));
    Ok(())
}
