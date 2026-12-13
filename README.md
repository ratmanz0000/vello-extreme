# Vello Extreme · 0.1.0E

Experimental Rust extensions for interactive vector maps using [Vello Hybrid](https://github.com/linebender/vello/tree/7073a85d61ee099d1d3595651ddf92302b074348/sparse_strips/vello_hybrid) 0.2.0 and wgpu 29. This independent project ships a library. The application, maps and upstream renderer sources are excluded. E stands for Extreme and identifies this extension's display version. Cargo uses 0.1.0.

## What changes

| Operation | Full redraw using Vello Hybrid | MapRenderer |
|---|---|---|
| First view | Prepare and rasterize the full scene | Same work plus one GPU texture copy |
| Pan at fixed scale | Rebuild the view | Copy the overlapping part of a retained image and draw exposed tiles |
| Return to a retained view | Application decides what to retain | Restore the exact texture if the view matches |
| New zoom or fractional origin | Rebuild the view | Draw a new full view unless a matching anchor exists |
| Edits | Rebuild the affected scene | Call `invalidate()` before drawing again |

The comparison is with a full-redraw caller. Vello itself lets applications choose a reuse strategy. This package uses the historical Hybrid API. The newer upstream GPU package has different interfaces.

## Use

```toml
[dependencies]
vello-extreme = { git = "https://github.com/ratmanz0000/vello-extreme.git", branch = "main" }
wgpu = { version = "29", features = ["vulkan"] }
```

The host supplies a device, queue and single-sampled 2D RGBA8Unorm target with one mip level and COPY_SRC, COPY_DST and RENDER_ATTACHMENT usage. Keep the renderer alive between calls.

```rust
use vello_extreme::{Camera, Error, MapRenderer, Work, kurbo::{Affine, Rect, Shape}, peniko::Color, wgpu};

fn frame(renderer: &mut MapRenderer, device: &wgpu::Device, queue: &wgpu::Queue,
         target: &wgpu::Texture, view: Camera) -> Result<Work, Error> {
    renderer.render(device, queue, target, view, |scene, _, _, local| {
        scene.set_transform(Affine::translate((local.x, local.y)) * Affine::scale(local.zoom));
        scene.set_paint(Color::from_rgba8(40, 120, 180, 180));
        scene.fill_path(&Rect::new(0., 0., 500., 250.).to_path(0.1));
    })
}
```

Create the renderer once with `MapRenderer::new(device, target)?`. See [the Vulkan test](tests/vulkan.rs) for full setup and pixel checks. The draw callback must be deterministic, use the supplied local camera and handle different surface sizes. It can run on two worker threads. GPU completion is asynchronous.

## Geometry and caching

- `MapRenderer` keeps three full GPU views. With matching zoom and fractional pixel phase, it translates the overlap by an integer offset. A 384 px grid with 2 px overscan covers the rest. At least 32 native scenes can be retained. Capacity increases for larger viewports. A full texture costs four bytes per pixel before alignment.
- `Index` uses 64 × 64 and 8 × 8 grids. Bit masks preserve paint order and remove duplicate candidates. Supply a normalized world-space query rectangle with an antialias margin, and check the returned bounds. Stroke padding assumes a miter limit of four.
- `Lod` tests original Bézier control points against a chord and rejects folds. The convex hull property bounds centerline error to 1/64 px at level limits 0.5, 1 and 2 pixels per world unit. Above 2 it uses the source. Use this only for simple open strokes. The bound does not cover paint, dash phase or joins.
- `Preview` applies a transient bilinear translation to the previous exact frame. Thin lines can blur. Always replace it with a fresh exact frame. `SceneCache` is a separate CPU scene history. The caller opts into these helpers, the index and LOD independently.

Use solid vector paints. External textures, mutable resources, filters extending across tile edges, changing rotation and automatic edit tracking are outside the tested scope. Recreate the renderer on resize, format or device changes. Call `invalidate()` when content, styles or other camera parameters change.

## Tests and measurements

```sh
cargo test --workspace --locked --release
cargo test --locked --release --test vulkan -- --ignored
```

[Benchmark notes](BENCHMARKS.md) describe the prototype that preceded this extraction. No application frame-rate guarantee is implied.

## Credits

Thanks to the [Vello authors and contributors](https://github.com/linebender/vello/graphs/contributors), [Linebender](https://linebender.org/), [Kurbo contributors](https://github.com/linebender/kurbo/graphs/contributors) and [wgpu contributors](https://github.com/gfx-rs/wgpu/graphs/contributors). This project is independently maintained and has no upstream endorsement. Dependencies retain their own licenses. Development and testing used AI assistance.

[MIT license](LICENSE) for the extension code.
