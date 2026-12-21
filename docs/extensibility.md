# OpenPaintR Extensibility Guide

This guide describes how to build, test, and package a portable OpenPaintR **`.openpdnr-plugin`** for the **1.0 contract** (`openpdnr:plugin@1.0.0`). A package runs on **Linux, Windows, and macOS** (`x86_64` and `aarch64`).

See the [plugin architecture](plugin-architecture.md) for the full format. A package declares `"kind": "effect"` for an entry under **Effects**, or `"kind": "adjustment"` for an entry under **Adjustments**. Both reach the editor through the [operation registry](plugin-architecture.md#7-operation-registry).

The runtime, SDK, and packaging commands arrive with the plugin engine item. Until then, the commands below describe the planned workflow.

---

## 1. Requirements and project layout

Install the Rust toolchain's WASI target once. Plugins are built as components for `wasm32-wasip2`.

```sh
rustup target add wasm32-wasip2
```

A minimal plugin project has this layout.

```text
my-effect/
├── Cargo.toml
├── manifest.json          # Identity, entries, capabilities, shortcut defaults
├── ui.json                # Dialogs, parameters, and controls
├── i18n/
│   └── en-us.json         # English is required
├── shaders/               # Optional, for GPU passes (step 7 of the plugin engine plan)
│   └── pass_h.wgsl
└── src/
    └── lib.rs
```

### Minimal `Cargo.toml`

The SDK lives outside the OpenPaintR workspace, in `sdk/openpdnr-plugin-sdk/`. Until it is published, depend on it by path.

```toml
[package]
name = "openpaintr-noise-effect"
version = "1.0.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
openpdnr-plugin-sdk = { path = "../../sdk/openpdnr-plugin-sdk" } # "1.0" once published
```

Enable 128-bit WebAssembly SIMD in `.cargo/config.toml`.

```toml
[target.wasm32-wasip2]
rustflags = ["-C", "target-feature=+simd128"]
```

---

## 2. Example 1 — CPU WebAssembly effect

This example implements deterministic **Add Noise** with three controls: an **Intensity** slider, a **Monochrome** checkbox, and a **Seed** control. Pixels are `rgba8` in 1.0.

### `manifest.json`

```json
{
  "schema_version": 2,
  "id": "com.example.openpaintr.noise",
  "name": "Add Noise",
  "version": "1.0.0",
  "api_version": "1.0",
  "author": "Your Name",
  "license": "MIT",
  "wasm": "plugin.wasm",
  "entries": [
    {
      "key": "add-noise",
      "kind": "effect",
      "label": "menu.add_noise",
      "category": "noise",
      "order": 10,
      "capabilities": {
        "needs_reduction": false,
        "max_halo_px": 0,
        "source_regions": false,
        "needs_seed": true,
        "supports_repeat": true,
        "gpu_wgsl": false
      }
    }
  ]
}
```

The label is a translation key. `i18n/en-us.json` gives its text, and the interface adds the `…` of the dialog. A package holds exactly one entry; publish several effects as several packages.

### `ui.json`

```json
{
  "schema_version": 1,
  "entries": [
    {
      "key": "add-noise",
      "dialog": true,
      "parameters": [
        { "key": "intensity", "label": "param.intensity", "control": "float", "min": 0, "max": 100, "default": 25 },
        { "key": "mono", "label": "param.mono", "control": "checkbox", "default": false },
        { "key": "seed", "label": "param.seed", "control": "seed", "default": 42 }
      ]
    }
  ]
}
```

### `src/lib.rs`

```rust
//! Add Noise: the example of docs/extensibility.md, section 2. Deterministic in
//! the seed, the pixel position, and the input.

use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, OperationContext, Params, PixelFormat, RenderPlan, TileMut, TileView,
    export_effect,
};

#[derive(Default)]
pub struct AddNoisePlugin;

impl EffectPlugin for AddNoisePlugin {
    fn plan_render(&self, _ctx: &OperationContext, _params: &Params) -> Result<RenderPlan, String> {
        // Each pixel depends only on itself and its (x, y) position, so the halo is zero.
        Ok(RenderPlan::cpu_tiles(
            0,
            BorderMode::Clamp,
            PixelFormat::Rgba8Unorm,
        ))
    }

    fn render_tile(
        &self,
        ctx: &OperationContext,
        params: &Params,
        _reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        let strength = (params.f32_or("intensity", 25.0) / 100.0 * 127.0) as i32;
        let mono = params.bool_or("mono", false);
        let seed = params.seed_or("seed", ctx.seed);

        for y in 0..dst.height() {
            for x in 0..dst.width() {
                let gx = dst.origin_x() + x;
                let gy = dst.origin_y() + y;
                let [r, g, b, a] = src.rgba8(x as i32, y as i32);

                if a == 0 || strength == 0 {
                    dst.set_rgba8(x, y, [r, g, b, a]);
                    continue;
                }

                let h = hash_2d(gx, gy, seed);
                let delta = |shift: u32| -> i32 {
                    let v = ((h >> shift) & 0xff) as i32;
                    ((v - 128) * strength) / 128
                };

                let (dr, dg, db) = if mono {
                    let d = delta(0);
                    (d, d, d)
                } else {
                    (delta(0), delta(8), delta(16))
                };

                dst.set_rgba8(
                    x,
                    y,
                    [
                        (r as i32 + dr).clamp(0, 255) as u8,
                        (g as i32 + dg).clamp(0, 255) as u8,
                        (b as i32 + db).clamp(0, 255) as u8,
                        a,
                    ],
                );
            }
        }
        Ok(())
    }
}

fn hash_2d(x: u32, y: u32, seed: u64) -> u64 {
    let mut z = seed ^ (u64::from(x) << 32) ^ u64::from(y);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

export_effect!(AddNoisePlugin);
```

- Using global coordinates `(dst.origin_x() + x, dst.origin_y() + y)` avoids seams at `256 × 256 px` tile boundaries.
- The host applies the selection's `TMask` coverage when committing a tile to the layer.
- `validate_params` and the reduction methods are optional: the SDK provides defaults.
- The example is the test package `sdk/test-packages/seeded-noise`, which builds with `cargo build --release --target wasm32-wasip2`. Its `#[derive(Default)]` lets `export_effect!` construct the plugin for each call.

---

## 3. Example 2 — Hybrid Wasm and WGSL plugin

For costly neighborhood effects such as separable **Gaussian Blur**, `plan_render` describes **two WGSL passes** and `render_tile` provides the deterministic CPU path. **This example compiles in step 7 of the plugin engine plan**, when the GPU executor arrives. Its bindings are the 1.0 bindings of the [architecture](plugin-architecture.md#52-gpu-pipeline-with-wgsl-shaders-gpupasses): no sampler, `rgba8unorm`, and `textureLoad` only.

### Horizontal pass in `shaders/pass_h.wgsl` (the vertical pass uses the same structure)

```wgsl
struct HostUniforms {
    tile_origin: vec2<u32>,
    tile_size: vec2<u32>,
    doc_size: vec2<u32>,
    halo: u32,
    seed_pad: u32,
    seed: vec2<u32>,
    dpi: vec2<f32>,
    primary: vec4<f32>,
    secondary: vec4<f32>,
};

struct BlurUniforms {
    radius: u32,
    sigma: f32,
    _pad0: u32,
    _pad1: u32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(2) var<uniform> params: BlurUniforms;
@group(0) @binding(3) var<uniform> host: HostUniforms;
@group(0) @binding(4) var<storage, read> reduction: array<u32>;

@compute @workgroup_size(16, 16, 1)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= host.tile_size.x || gid.y >= host.tile_size.y) {
        return;
    }

    // The source tile carries `halo` pixels on every side, so no read leaves it.
    let center = vec2<i32>(gid.xy) + vec2<i32>(i32(host.halo));
    let r = i32(params.radius);
    let two_sigma_sq = max(2.0 * params.sigma * params.sigma, 0.0001);
    var acc = vec4<f32>(0.0);
    var w_sum = 0.0;

    for (var dx = -r; dx <= r; dx = dx + 1) {
        let px = textureLoad(src, center + vec2<i32>(dx, 0), 0);
        let w = exp(-f32(dx * dx) / two_sigma_sq);
        // Accumulate premultiplied RGBA to avoid darkening transparent edges.
        acc += vec4<f32>(px.rgb * px.a, px.a) * w;
        w_sum += w;
    }

    let out_pre = acc / max(w_sum, 1e-6);
    let out_rgb = select(vec3<f32>(0.0), out_pre.rgb / out_pre.a, out_pre.a > 1e-6);
    textureStore(dst, vec2<i32>(gid.xy), vec4<f32>(out_rgb, out_pre.a));
}
```

### Render planning in `src/lib.rs`

```rust
use bytemuck::{Pod, Zeroable};
use openpdnr_plugin_sdk::{
    BorderMode, EffectPlugin, GpuPlanBuilder, OperationContext, Params, PixelFormat, RenderPlan,
    TileMut, TileView, export_effect,
};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlurUniforms {
    radius: u32,
    sigma: f32,
    _pad: [u32; 2],
}

pub struct GaussianBlurPlugin;

impl EffectPlugin for GaussianBlurPlugin {
    fn plan_render(&self, _ctx: &OperationContext, params: &Params) -> Result<RenderPlan, String> {
        let radius = params.i32_or("radius", 6).clamp(0, 200) as u32;
        if radius == 0 {
            return Ok(RenderPlan::cpu_tiles(0, BorderMode::Clamp, PixelFormat::Rgba8Unorm));
        }
        let uniforms = BlurUniforms {
            radius,
            sigma: (radius as f32 * 0.5).max(0.5),
            _pad: [0; 2],
        };
        Ok(GpuPlanBuilder::new(radius, BorderMode::Clamp, PixelFormat::Rgba8Unorm)
            .add_pass("blur_h", "cs_main", (16, 16, 1), bytemuck::bytes_of(&uniforms), false)
            .add_pass("blur_v", "cs_main", (16, 16, 1), bytemuck::bytes_of(&uniforms), true)
            .build())
    }

    fn render_tile(
        &self,
        _ctx: &OperationContext,
        params: &Params,
        _reduction: Option<&[u8]>,
        src: &TileView,
        dst: &mut TileMut,
    ) -> Result<(), String> {
        let radius = params.i32_or("radius", 6).clamp(0, 200) as i32;
        // Implement the equivalent CPU pass with src.rgba8(x + dx, y + dy), premultiplied in f32.
        let _ = (radius, src, dst);
        Ok(())
    }
}

export_effect!(GaussianBlurPlugin);
```

Its `ui.json` declares one `int` parameter, `radius`, with `min` 0, `max` 200, and `default` 6.

---

## 4. Declarative UI quick reference

The interface file `ui.json` holds only the 1.0 controls. `UiBuilder` in the SDK writes the same file from the same description the plugin reads, so the two cannot disagree.

| `ui.json` control | Type stored in `Params` | Fields | OpenPaintR `egui` widget |
| --- | --- | --- | --- |
| `float` | `f32` | `min`, `max`, `default` | Continuous slider with a numeric field. |
| `int` | `i32` | `min`, `max`, `default` | Integer slider with fine adjustment. |
| `angle` | `f32` (degrees) | `default` in `-180..=180` | Circular dial and a degree field. |
| `center_offset` | `(f32, f32)` | `default` as two numbers in `-1..=1` | Normalized 2D pad for a distortion or light center. |
| `color` | `[u8; 4]` | `default`, `allow_alpha` | Themed color button with optional alpha. |
| `checkbox` | `bool` | `default` | Standard checkbox. |
| `choice` | `u32` (option index) | `default`, `options` (translation keys) | Drop-down combo box. |
| `seed` | `u64` | `default` | Numeric field and **Reseed** button. |

**Later in 1.x:** `step`, `unit`, `logarithmic`, `help`, `visible_if`, `Radio`, collapsible sections, `InfoText`, linked controls, and the dialog's `title`, `width_hint`, and `live_preview_default`. A `ui.json` that uses one of them is refused, because its `schema_version` does not define it.

Labels are translation keys. A package's own `i18n/<language>.json` files give the text, and a missing translation falls back to the package's English, then to the key.

---

## 5. Processing guidelines

1. Return the exact `halo` from `plan_render` and read only within the expanded tile. For a radius of 12, return `halo = 12`. A halo above the manifest's `max_halo_px` is refused.
   - **Reading far away.** When a pixel reads beyond what a halo can give (a center outside the image, an inverse mapping, a polar inversion), declare `source_regions: true` and return from `source_regions` the rectangles each tile reads, in document coordinates. Read them with `TileView::source(x, y)`. Prefer several small rectangles to one large one; `source::merge_rects` keeps their number down. A tile that asks for more than 4,194,304 pixels is split by the host, so the result must not depend on the tile's size. Distortion effects, path blurs, and linear-light blending can reuse the shared public modules `openpdnr_plugin_sdk::warp`, `openpdnr_plugin_sdk::sweep`, and `openpdnr_plugin_sdk::blend` (`warp` and `sweep` include `source_regions` helpers); tight row loops can walk a row at once with `TileView::row_bytes` and `TileMut::row_bytes_mut`.
   - **Depending on earlier output.** When a pixel depends on output already computed above it, as in error diffusion, return `RenderPlan::cpu_strips` and implement `render_strip`: strips run from top to bottom, and each returns a `carry` of at most 64 MiB for the next one. Strips have no GPU path.
2. For convolution, multiply RGB by alpha before accumulating and divide by the resulting alpha at the end. Do the arithmetic in `f32`; the pixels stay `rgba8`, so the result is written back as bytes.
3. Keep results deterministic across tiles. Hash `seed` with `(origin_x + x, origin_y + y)` so random output is independent of tile order.
4. Maintain parity between WGSL and Wasm. The CPU `render_tile` is the reference for `plugin test` and for systems without a GPU.
5. Let the host apply the active light pastel or dark theme to help text. Leave text and background colors unstyled.
6. Use only the 1.0 API. A package written against a later `1.x` feature is refused by the versions it does not support.

---

## 6. Packaging, installation, and validation

Build the WebAssembly component in release mode.

```sh
cargo build --target wasm32-wasip2 --release
cp target/wasm32-wasip2/release/openpaintr_noise_effect.wasm plugin.wasm
```

Check, pack, and test with the OpenPaintR command line that arrives with the plugin engine.

```sh
# Validate manifest.json, ui.json, i18n/, the WIT exports and imports, and the WGSL shaders through naga
openpaintr plugin check .

# Build and check the portable package, written atomically; use --force to replace an existing file
openpaintr plugin pack . -o my-effect.openpdnr-plugin

# Run CPU checks: every entry at its default parameters, with and without an antialiased selection,
# determinism, and time per tile. The GPU path is not used by this command.
openpaintr plugin test my-effect.openpdnr-plugin
```

### Where to install `.openpdnr-plugin` packages

To test a package in the editor, copy the `.openpdnr-plugin` file to the user directory for your operating system.

- **Linux** — `~/.local/share/openpaintr/plugins/`
- **Windows** — `%APPDATA%\OpenPaintR\plugins\`
- **macOS** — `~/Library/Application Support/OpenPaintR/plugins/`

The manifest and interface files are checked against [`plugin-manifest.schema.json`](plugin-manifest.schema.json) and [`plugin-ui.schema.json`](plugin-ui.schema.json).
