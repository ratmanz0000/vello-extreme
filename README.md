# Vello Extreme · 0.2.0E

Experimental Rust extensions for interactive vector maps using [Vello Hybrid](https://github.com/linebender/vello/tree/7073a85d61ee099d1d3595651ddf92302b074348/sparse_strips/vello_hybrid) 0.2.0 and wgpu 29. This independent project ships a library. The application, maps and upstream renderer sources are excluded. E stands for Extreme and identifies this extension's display version. Cargo uses 0.2.0.

## What changes

| Operation | Full redraw using Vello Hybrid | MapRenderer |
|---|---|---|
| First view | Prepare and rasterize the full scene | Same work plus one GPU texture copy |
| Pan at fixed scale | Rebuild the view | Copy the overlapping part of a retained image and draw exposed tiles |
| Return to a retained view | Application decides what to retain | Restore the exact texture if the view matches |
| New zoom or fractional origin | Rebuild the view | Draw a new full view unless a matching anchor exists |
| Edits | Rebuild the affected scene | Pass painted damage to `invalidate_region`, or clear the full cache |

The comparison is with a full-redraw caller. Vello itself lets applications choose a reuse strategy. This package uses the historical Hybrid API. The newer [vello_gpu 0.5.0](https://docs.rs/vello_gpu/0.5.0/vello_gpu/) uses wgpu 30, a queue parameter at renderer construction, and RenderTarget and RenderOptions at draw time. It is not a drop-in replacement. This release still targets Hybrid 0.2.0.

## Use

```toml
[dependencies]
vello-extreme = { git = "https://github.com/ratmanz0000/vello-extreme.git", branch = "main" }
wgpu = { version = "29", features = ["vulkan", "gles"] }
```

For OpenGL enable the wgpu `gles` feature and select `Backends::GL` when creating the instance. The host supplies a device, queue and single-sampled 2D RGBA8Unorm target with one mip level and COPY_SRC, COPY_DST and RENDER_ATTACHMENT usage. Keep the renderer alive between calls.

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

For interactive navigation, call `renderer.prepare_pan(device, queue, target, view, radius, draw)` after an exact full view has been displayed. Each idle call prepares up to two tiles around the view. Stop when it returns zero or user input resumes. A radius of 64 px covers small drags. Larger radii are capped at one tile. The last call can pack the tiles and center into a single texture if the budget permits. A smaller request for another pixel phase keeps the larger packed view. Any edit drops that packed texture.

Preparation is opt-in and synchronous. Avoid draining it on the input thread. A full neighborhood can cost hundreds of milliseconds. If it exceeds the tile capacity, reduce the radius. During interaction, `renderer.try_cached(device, queue, target, view)?` returns `Some(work)` only for a complete frame. On `None` the target is unchanged. Schedule `prefetch` or `render` before presenting the new camera. The ordinary `render` path still draws misses synchronously.

- `MapRenderer` selects the compatible retained view with the largest reusable area. An exact view wins over a more recent, distant view. Integer moves copy the overlap and draw the exposed tiles. The renderer keeps finished RGBA tiles. One submission combines all hit copies. New tiles each need a separate submission because the underlying renderer reuses staged buffers.
- `MapRenderer::with_options` lets you set a texture payload ceiling (128 MiB by default), the number of full views (up to three by default), and zero to two persistent workers. A value below two selects serial execution. Set `Options::visible_commands` to an estimated count at creation for a density-based grid of 256, 384 or 512 px. Zero selects 384 px. This is a per-viewport choice. Budget accounting includes 2 px guard bands, excludes allocator overhead, temporary buffers, the target and separately constructed helpers. Insufficient space for one view and its worst-case tile set returns `Error::Budget`.
- For local edits, call `renderer.invalidate_region(old.union(new))` with painted bounds in world coordinates before zoom and translation. Include stroke extent and effects. The library adds 2 px for antialiasing. For a Y-up drawing, negate and reorder Y bounds first. Invalidate each separate preview or scene cache too. Unknown damage requires full invalidation.
- During idle time, pass the output of `Camera::predict` to `MapRenderer::prefetch`. This extrapolates one step at fixed zoom and prepares at most two missing tiles. It performs CPU work synchronously and submits GPU work without changing the display target. Skip it when the frame budget is exhausted.
- `ZoomPyramid` retains an optional bounded history of exact source images by zoom octave. It can display continuously scaled, bilinear previews if the requested view fits inside a saved source at up to 2× magnification. It returns false when no source covers the viewport. Only feed it exact frames and replace previews promptly.
- `Index` uses 64 × 64 and 8 × 8 grids. Bit masks preserve paint order and remove duplicate candidates. Inside the render callback use `index.query_tile(local, width, height, y_up)` with its local camera and dimensions. This includes a two-pixel guard. For manual queries supply a normalized world-space query rectangle with an antialias margin, and check the returned bounds. Stroke padding assumes a miter limit of four.
- `Lod` tests original Bézier control points against a chord and rejects folds. The convex hull property bounds centerline error to 1/64 px at level limits 0.5, 1 and 2 pixels per world unit. Above 2 it uses the source. Use this only for simple open strokes. The bound does not cover paint, dash phase or joins.
- `Preview` applies a transient bilinear translation to the previous exact frame. Thin lines can blur. Always replace it with a fresh exact frame. `SceneCache` is a separate CPU scene history. The caller opts into these helpers, the index and LOD independently.

Use solid vector paints. External textures, mutable resources, filters extending across tile edges, changing rotation and automatic edit tracking are outside the tested scope. Recreate the renderer on resize, format or device changes. Call `invalidate()` when content, styles or other camera parameters change.

## Tests and measurements

```sh
cargo run --locked --release --example pan
cargo test --workspace --locked --release
cargo test --locked --release --test vulkan --test opengl -- --ignored --test-threads=1
```

[Benchmark notes](BENCHMARKS.md) cover the public benchmark and the separate map tests. No application frame-rate guarantee is implied.

## Credits

Thanks to the [Vello authors and contributors](https://github.com/linebender/vello/graphs/contributors), [Linebender](https://linebender.org/), [Kurbo contributors](https://github.com/linebender/kurbo/graphs/contributors) and [wgpu contributors](https://github.com/gfx-rs/wgpu/graphs/contributors). This project is independently maintained and has no upstream endorsement. Dependencies retain their own licenses. Development and testing used AI assistance.

[MIT license](LICENSE) for the extension code.
