//! Checks shared by the kernel effects' tests: Paint.NET 5.2 references with
//! measured tolerances, tiling against one whole-image tile, and a selection
//! with partial coverage.

#![allow(dead_code)]

use std::io;

use openpaintr_core::{CancelToken, Pixel};
use openpaintr_engine::{
    operations::{
        BorderMode, Operation, OperationContext, Origin, ParamBag, ParamValue, Registry,
        SourceBlock, SourceRect, TILE, TileView, apply,
    },
    selection::{Selection, Shape},
};
use openpaintr_plugins::{WasmProvider, load_package};

use crate::reference;

pub fn context(size: (u32, u32), selection: Option<&Selection>) -> OperationContext {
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

/// How a Paint.NET dialog value becomes a parameter.
pub enum Kind {
    Float,
    Int,
    Checkbox,
    Choice(&'static [&'static str]),
    /// One half of a `center_offset` pair: the dialog's X or Y value.
    PairX,
    PairY,
    /// A `#RRGGBBAA` color.
    Color,
}

/// Maps a reference's Paint.NET parameters through `(dialog name, key, kind)`.
pub fn map_params(case: &reference::Case, table: &[(&str, &str, Kind)]) -> ParamBag {
    let mut params = ParamBag::new();
    for (name, value) in &case.parameters {
        let (_, key, kind) = table
            .iter()
            .find(|(dialog, _, _)| dialog == name)
            .unwrap_or_else(|| panic!("test {}: unexpected parameter {name:?}", case.test));
        if let Kind::PairX | Kind::PairY = kind {
            let v: f32 = value
                .parse()
                .unwrap_or_else(|err| panic!("test {}: bad {name} {value:?}: {err}", case.test));
            let (x, y) = match params.get(key) {
                Some(ParamValue::Pair(x, y)) => (x, y),
                _ => (0.0, 0.0),
            };
            let pair = if matches!(kind, Kind::PairX) {
                ParamValue::Pair(v, y)
            } else {
                ParamValue::Pair(x, v)
            };
            params.set((*key).to_owned(), pair);
            continue;
        }
        let parsed =
            match kind {
                Kind::Float => ParamValue::Float(value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad {name} {value:?}: {err}", case.test)
                })),
                Kind::Int => ParamValue::Int(value.parse().unwrap_or_else(|err| {
                    panic!("test {}: bad {name} {value:?}: {err}", case.test)
                })),
                Kind::Checkbox => ParamValue::Bool(value == "checked"),
                Kind::Color => ParamValue::Rgba(
                    parse_color(value)
                        .unwrap_or_else(|| panic!("test {}: bad {name} {value:?}", case.test)),
                ),
                Kind::Choice(options) => ParamValue::Choice(
                    options
                        .iter()
                        .position(|option| option == value)
                        .unwrap_or_else(|| panic!("test {}: bad {name} {value:?}", case.test))
                        as u32,
                ),
                Kind::PairX | Kind::PairY => unreachable!("handled above"),
            };
        params.set((*key).to_owned(), parsed);
    }
    params
}

/// Parses `#RRGGBBAA` (or `#RRGGBB`, opaque) into RGBA bytes.
fn parse_color(value: &str) -> Option<[u8; 4]> {
    let hex = value.trim().strip_prefix('#')?;
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    match hex.len() {
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 255]),
        8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        _ => None,
    }
}

/// A measured result against one reference.
pub struct Tolerance {
    pub test: u32,
    pub max: [u8; 4],
    pub mean: [f64; 4],
}

pub struct Loaded {
    _dir: tempfile::TempDir,
    _provider: WasmProvider,
    pub op: std::sync::Arc<dyn Operation>,
}

pub fn load(package: &str) -> io::Result<Loaded> {
    let (dir, path) = reference::effect_package(package);
    let provider = load_package(&path)?;
    let (registry, rejected) = Registry::from_providers(&[(&provider, Origin::External)]);
    assert!(rejected.is_empty(), "unexpected rejections: {rejected:?}");
    let id = format!("org.openpaintr.effects.{package}/{package}");
    let op = std::sync::Arc::clone(
        registry
            .get(&id)
            .unwrap_or_else(|| panic!("{id} registered")),
    );
    Ok(Loaded {
        _dir: dir,
        _provider: provider,
        op,
    })
}

/// Runs every reference whose effect ends with `effect` and checks it
/// against its entry in `tolerances`.
pub fn check_references(
    package: &str,
    effect: &str,
    table: &[(&str, &str, Kind)],
    tolerances: &[Tolerance],
) -> io::Result<()> {
    check_references_with(package, effect, table, tolerances, |_, _| {})
}

/// Like [`check_references`], with `adjust` applied to each case's mapped
/// parameters, for dialog behavior a parameter table cannot express.
pub fn check_references_with(
    package: &str,
    effect: &str,
    table: &[(&str, &str, Kind)],
    tolerances: &[Tolerance],
    adjust: impl Fn(&reference::Case, &mut ParamBag),
) -> io::Result<()> {
    let loaded = load(package)?;
    let cancel = CancelToken::new();
    let mut tested = 0_usize;
    for case in reference::cases()
        .into_iter()
        .filter(|case| case.effect.ends_with(effect))
    {
        let mut params = map_params(&case, table);
        adjust(&case, &mut params);
        let (size, input) = reference::input(&case);
        let (expected_size, expected) = reference::expected(&case);
        assert_eq!(size, expected_size, "test {} size mismatch", case.test);
        let actual = apply(
            loaded.op.as_ref(),
            context(size, None),
            &params,
            &input,
            None,
            &cancel,
        )?;
        let diff = reference::fidelity(&actual, &expected);
        println!("case {:3} | {:52} | {diff}", case.test, case.output);
        let tol = tolerances
            .iter()
            .find(|t| t.test == case.test)
            .unwrap_or_else(|| panic!("missing tolerance entry for test {}", case.test));
        for c in 0..4 {
            assert!(
                diff.max[c] <= tol.max[c] && diff.mean[c] <= tol.mean[c],
                "test {} ({}) channel {c}: {diff} exceeds max {} mean {:.2}",
                case.test,
                case.output,
                tol.max[c],
                tol.mean[c]
            );
        }
        tested += 1;
    }
    assert_eq!(tested, tolerances.len(), "every tolerance has a reference");
    Ok(())
}

/// `source.png` repeated out to 600 × 300, so `apply` splits it into tiles.
pub fn tiled_source() -> ((u32, u32), Vec<Pixel>) {
    let case = reference::cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let ((src_w, src_h), src) = reference::input(&case);
    let (w, h) = (600_u32, 300_u32);
    assert!(w > TILE && h > TILE);
    let mut pixels = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            pixels.push(src[((y % src_h) * src_w + x % src_w) as usize]);
        }
    }
    ((w, h), pixels)
}

/// The canvas coordinate the host reads for `at` under `border`.
fn edge(at: i64, len: u32, border: BorderMode) -> Option<i64> {
    let len = i64::from(len);
    if (0..len).contains(&at) {
        return Some(at);
    }
    match border {
        BorderMode::Clamp => Some(at.clamp(0, len - 1)),
        BorderMode::Wrap => Some(at.rem_euclid(len)),
        BorderMode::Mirror => {
            let folded = at.rem_euclid(2 * len);
            Some(if folded < len {
                folded
            } else {
                2 * len - 1 - folded
            })
        }
        BorderMode::Transparent => None,
    }
}

/// Checks that `apply`, which splits the image into tiles, gives the same
/// pixels as one tile over the whole image with its halo filled by `border`.
pub fn check_tiled(package: &str, sets: &[(ParamBag, u32, BorderMode)]) -> io::Result<()> {
    let loaded = load(package)?;
    let cancel = CancelToken::new();
    let ((w, h), input) = tiled_source();
    for (params, halo, border) in sets {
        let ctx = context((w, h), None);
        let tiled = apply(
            loaded.op.as_ref(),
            ctx.clone(),
            params,
            &input,
            None,
            &cancel,
        )?;
        let halo_i = i64::from(*halo);
        let mut padded = Vec::new();
        for y in -halo_i..i64::from(h) + halo_i {
            for x in -halo_i..i64::from(w) + halo_i {
                padded.push(match (edge(x, w, *border), edge(y, h, *border)) {
                    (Some(sx), Some(sy)) => input[(sy * i64::from(w) + sx) as usize],
                    _ => Pixel::default(),
                });
            }
        }
        let validated = loaded.op.validate(&ctx, params, &cancel)?;
        let view = TileView {
            origin: (0, 0),
            size: (w, h),
            halo: *halo,
            pixels: &padded,
            sources: &[],
        };
        let mut single = vec![Pixel::default(); (w * h) as usize];
        loaded
            .op
            .render_tile(&ctx, &validated, None, &view, &mut single, &cancel)?;
        assert!(
            tiled == single,
            "{package}: tiled output differed from one whole-image tile for {params:?}"
        );
    }
    Ok(())
}

/// Checks that `apply`, which splits the image into tiles and asks the entry
/// for its source regions, gives the same pixels as one tile over the whole
/// image that sees the whole source as one block.
pub fn check_tiled_sources(package: &str, sets: &[ParamBag]) -> io::Result<()> {
    let loaded = load(package)?;
    let cancel = CancelToken::new();
    let ((w, h), input) = tiled_source();
    let sources = [SourceBlock {
        rect: SourceRect { x: 0, y: 0, w, h },
        pixels: input.clone(),
    }];
    for params in sets {
        let ctx = context((w, h), None);
        let tiled = apply(
            loaded.op.as_ref(),
            ctx.clone(),
            params,
            &input,
            None,
            &cancel,
        )?;
        let validated = loaded.op.validate(&ctx, params, &cancel)?;
        let view = TileView {
            origin: (0, 0),
            size: (w, h),
            halo: 0,
            pixels: &input,
            sources: &sources,
        };
        let mut single = vec![Pixel::default(); (w * h) as usize];
        loaded
            .op
            .render_tile(&ctx, &validated, None, &view, &mut single, &cancel)?;
        assert!(
            tiled == single,
            "{package}: tiled output differed from one whole-image tile for {params:?}"
        );
    }
    Ok(())
}

/// Checks that pixels outside an antialiased selection keep their value,
/// pixels inside match the unselected result, and edge pixels blend.
pub fn check_selection(package: &str, params: &ParamBag) -> io::Result<()> {
    let loaded = load(package)?;
    let case = reference::cases()
        .into_iter()
        .find(|case| case.input == "source.png")
        .expect("source.png case");
    let (size, input) = reference::input(&case);
    let selection = Selection::new(Shape::Ellipse, (40, 30), (216, 226));
    let cancel = CancelToken::new();
    let full = apply(
        loaded.op.as_ref(),
        context(size, None),
        params,
        &input,
        None,
        &cancel,
    )?;
    let selected = apply(
        loaded.op.as_ref(),
        context(size, Some(&selection)),
        params,
        &input,
        Some(&selection),
        &cancel,
    )?;
    assert_ne!(full, input);
    let (mut inside_changed, mut blended) = (0_usize, 0_usize);
    for y in 0..size.1 {
        for x in 0..size.0 {
            let i = (y * size.0 + x) as usize;
            match selection.coverage_u8((x, y)) {
                0 => assert_eq!(selected[i], input[i], "({x}, {y}) outside changed"),
                255 => {
                    assert_eq!(selected[i], full[i], "({x}, {y}) inside differs");
                    inside_changed += usize::from(selected[i] != input[i]);
                }
                _ => blended += usize::from(selected[i] != input[i] && selected[i] != full[i]),
            }
        }
    }
    assert!(inside_changed > 0 && blended > 0);
    Ok(())
}
