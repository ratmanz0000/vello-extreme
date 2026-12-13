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
