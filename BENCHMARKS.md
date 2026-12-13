# Vello Extreme 0.2.0E measurements

Windows, Intel UHD Graphics, Vulkan driver 101.7092. Timings include a wait for GPU completion, excluding presentation and readback. These are single-machine observations. Timing distributions can change with driver, memory pressure and scene density.

## Public benchmark

Run `cargo run --release --locked --example pan`. A deterministic sequence of 8,192 rectangles is drawn at 1379 × 658. After one warmup pass, six passes each contain twelve diagonal steps, a distant view and a return. The reported pan median and nearest-rank p95 cover 72 warm moves. To compare with 0.1.0 use the same example against that release.

| Warm pan | 0.1.0 | 0.2.0 |
|---|---:|---:|
| Median | 2.262 ms | 0.613 ms |
| p95 | 3.676 ms | 0.718 ms |

The first shift in the warmup cost 12.75 ms and 25.38 ms respectively. Caching finished pixels favors repeated views and adds work on misses. See the raw per-frame output before choosing this strategy.

## Separate map replay

Both library versions replayed the same 186,980 prepared vector commands, with outlined labels and the same curve LOD. Two runs in opposite order each contained three passes of 19 views, including 12 pans, fractional movement and changes of zoom. The application, source file, bitmap, UI and live filters were excluded. This private workload is not part of the public example.

| Metric | 0.1.0 | 0.2.0 |
|---|---:|---:|
| Median pan, 72 frames | 6.088 ms | 0.841 ms |
| p95 pan | 89.785 ms | 79.817 ms |
| p95 warm pan, 48 frames | 9.153 ms | 0.963 ms |
| Median zoom return, 6 frames | 0.620 ms | 0.699 ms |
| Peak working set | 1020 MiB | 999 MiB |
| Peak GPU allocator usage | 49.02 MiB | 64.42 MiB |

The last pass of each run was compared with the first 0.1.0 capture. Of 34,480,516 pixel comparisons, 2,824 differed by one code value. Maximum alpha difference was one. The maximum across 368,428 tile-edge comparisons was also one. The optional prefetch and preview helpers were disabled. This compares the combined changes and does not isolate the contribution of each change.
# Prototype measurements

These are local measurements of the research harness before packaging. The public crate includes a small Vulkan correctness test. It does not include the original scene or reproduce the timings on its own.

Windows x86-64, Intel UHD Graphics, Vulkan 101.7092, 1379 × 658, Vello Hybrid 0.2.0, wgpu 29. The immutable vector workload had 186,980 prepared fill and stroke commands, including outlined text and 100 long curves. Scene loading, UI, presentation, background images, live effects and readback were excluded. Timings include GPU completion. Two runs in opposite orders, three passes of 19 views per process. Both paths used the same simplified geometry.

| Metric | Native tile scenes only | Combined prototype |
|---|---:|---:|
| Cold draw, mean of two starts, ms | 1076.04 | 370.25 |
| Median pan, 72 frames, ms | 10.99 | 6.55 |
| p95 pan, ms | 121.64 | 104.05 |
| Mean pan, ms | 30.89 | 14.82 |
| Peak working set, MiB | 987.05 | 998.54 |
| Peak GPU allocator usage, MiB | 19.34 | 52.64 |

The baseline was an earlier application-side tile cache. The combined prototype used ordered spatial queries, a full cold draw, three retained GPU views, two tile workers and a separate transient subpixel preview. The public API leaves spatial queries, simplification and preview to the caller. Cold draw excludes device and index initialization. With geometry preparation but excluding device initialization it took 1256 ms and 436 ms respectively. Two starts cannot characterize tail latency.

The pan sequence began with a 53 px horizontal and a 37 px vertical move, then ten diagonal moves of (53, 37). The combined prototype reused all required tiles on 64 of 72 pan frames. Median time for the eight frames requiring new tiles was 91.95 ms. Across 19 captured views, 238,164 boundary pixels were checked against direct rendering at the same LOD. The maximum per-channel difference was one 8-bit unit. Preview frames are excluded.

In a separate set of 20 zoom-return cycles, exact returns took a median 0.861 ms (p95 0.921 ms) with retained textures and 13.06 ms with the earlier tile cache. The result depends on a history hit. Drawing an unseen scale took a median 201 ms with retention versus 177 ms with a direct draw in that test. Integrated graphics shares memory, so process and GPU figures should not be summed.

## OpenGL and Vulkan tile queries

Intel UHD Graphics 101.7092 on Windows, OpenGL 4.6 via wgpu GLES and native Vulkan. The same 186,980-command replay used the pipelined tile workers in both variants. Three runs of three passes per variant yielded 108 pans including 72 warm moves and nine exact zoom returns. The indexed callback uses Index::query_tile with y_up enabled before the same final bounds check. Both variants used the default cache budget and one copy of path geometry. Input preparation, index construction, presentation and readback are outside frame timing.

| Backend and callback | Pan median ms | Pan p95 ms | Warm pan p95 ms | Zoom return median ms |
|---|---:|---:|---:|---:|
| OpenGL scan | 0.891 | 78.321 | 1.202 | 0.775 |
| OpenGL indexed | 0.893 | 60.520 | 1.450 | 0.738 |
| Vulkan scan | 0.787 | 73.112 | 1.565 | 0.629 |
| Vulkan indexed | 0.767 | 60.475 | 0.934 | 0.628 |

One captured pass per indexed backend matched the archived 0.2.0 Vulkan replay byte for byte across 19 views each. This comparison isolates the callback choice. It does not measure the worker pipeline independently. A separate 20 MiB cache trial caused repeated evictions. The default remains unchanged.
