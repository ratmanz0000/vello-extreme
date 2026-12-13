//! Camera-relative reuse of native Sparse Strips for one immutable map.
//! No retained raster: every tile is drawn into a shared scratch target.
//! Clear on edits and on changes to the drawing mode or resource bindings.
use vello_hybrid::{RenderSize, RenderTargetConfig, Renderer, Resources, Scene, TextureBindings};
use wgpu::{Device, Extent3d, Origin3d, Queue, Texture, TextureFormat, TextureUsages, TextureView};

const PAD: i64 = 2;
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    zoom: u64,
    frac_x: u64,
    frac_y: u64,
    tx: i64,
    ty: i64,
}
struct Tile {
    key: Key,
    age: u64,
    scene: Scene,
}
pub struct Cache {
    side: i64,
    limit: usize,
    age: u64,
    tiles: Vec<Tile>,
    scratch: Texture,
    view: TextureView,
    size: RenderSize,
    renderer: Renderer,
    resources: Resources,
}
fn span(origin: i64, length: u32, side: i64) -> std::ops::RangeInclusive<i64> {
    (-origin).div_euclid(side)..=(i64::from(length) - 1 - origin).div_euclid(side)
}
impl Cache {
    pub fn new(device: &Device, format: TextureFormat, side: u16, limit: usize) -> Self {
        assert!(side > 0 && side <= u16::MAX - 2 * PAD as u16 && limit > 0);
        let extent = u32::from(side) + 2 * PAD as u32;
        let scratch = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Sparse strips scratch"),
            size: Extent3d {
                width: extent,
                height: extent,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = scratch.create_view(&Default::default());
        let size = RenderSize {
            width: extent,
            height: extent,
        };
        let (renderer, resources) = Renderer::new(
            device,
            &RenderTargetConfig {
                format,
                width: extent,
                height: extent,
            },
        );
        Self {
            side: i64::from(side),
            limit,
            age: 0,
            tiles: Vec::new(),
            scratch,
            view,
            size,
            renderer,
            resources,
        }
    }
    pub fn clear(&mut self) {
        self.tiles.clear();
    }
    pub fn render_masked(
        &mut self,
        device: &Device,
        queue: &Queue,
        target: &Texture,
        z: f64,
        x: f64,
        y: f64,
        skip: Option<(i64, i64, i64, i64)>,
        draw: impl Fn(&mut Scene, u16, u16, f64, f64) + Sync,
    ) -> Result<(usize, usize), ()> {
        assert!(x.is_finite() && y.is_finite() && z.is_finite() && z > 0.);
        let (ox, oy) = (x.floor() as i64, y.floor() as i64);
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let (w, h) = (target.width(), target.height());
        let s = self.side;
        let extent = (s + 2 * PAD) as u16;
        self.age += 1;
        let mut ready = Vec::new();
        let mut keys = Vec::new();
        // Reserve hits first so that admission cannot evict visible tiles.
        for ty in span(oy, h, s) {
            for tx in span(ox, w, s) {
                let l = ox + tx * s;
                let t = oy + ty * s;
                let (x0, y0, x1, y1) = (
                    l.max(0),
                    t.max(0),
                    (l + s).min(w as i64),
                    (t + s).min(h as i64),
                );
                if skip.is_some_and(|(a, b, c, d)| x0 >= a && y0 >= b && x1 <= c && y1 <= d) {
                    continue;
                }
                let key = Key {
                    zoom: z.to_bits(),
                    frac_x: fx.to_bits(),
                    frac_y: fy.to_bits(),
                    tx,
                    ty,
                };
                if let Some(i) = self.tiles.iter().position(|t| t.key == key) {
                    let mut tile = self.tiles.swap_remove(i);
                    tile.age = self.age;
                    ready.push(tile);
                } else {
                    keys.push(key)
                }
            }
        }
        let (hits, misses) = (ready.len(), keys.len());
        assert!(
            hits + misses <= self.limit,
            "working set exceeds tile budget"
        );
        let mut pending = Vec::with_capacity(misses);
        for key in keys {
            let scene = if self.tiles.len() + hits + pending.len() < self.limit {
                Scene::new(extent, extent)
            } else {
                let i = self
                    .tiles
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, t)| t.age)
                    .unwrap()
                    .0;
                self.tiles.swap_remove(i).scene
            };
            pending.push(Tile {
                key,
                age: self.age,
                scene,
            });
        }
        let build = |mut tile: Tile| {
            let k = tile.key;
            draw(
                &mut tile.scene,
                extent,
                extent,
                (PAD - k.tx * s) as f64 + fx,
                (PAD - k.ty * s) as f64 + fy,
            );
            tile
        };
        let mut submit = |tile: Tile| {
            let (left, top) = (ox + tile.key.tx * s, oy + tile.key.ty * s);
            let (x0, y0) = (left.max(0), top.max(0));
            let (x1, y1) = ((left + s).min(w as i64), (top + s).min(h as i64));
            let mut encoder = device.create_command_encoder(&Default::default());
            self.renderer
                .render(
                    &tile.scene,
                    &mut self.resources,
                    device,
                    queue,
                    &mut encoder,
                    &self.size,
                    &self.view,
                    &TextureBindings::new(),
                )
                .map_err(|_| ())?;
            let mut src = self.scratch.as_image_copy();
            src.origin = Origin3d {
                x: (PAD + x0 - left) as u32,
                y: (PAD + y0 - top) as u32,
                z: 0,
            };
            let mut dst = target.as_image_copy();
            dst.origin = Origin3d {
                x: x0 as u32,
                y: y0 as u32,
                z: 0,
            };
            encoder.copy_texture_to_texture(
                src,
                dst,
                Extent3d {
                    width: (x1 - x0) as u32,
                    height: (y1 - y0) as u32,
                    depth_or_array_layers: 1,
                },
            );
            // Vello queues writes to the same buffers on the next render.
            // Submit before those writes, but wait only once per frame.
            queue.submit([encoder.finish()]);
            self.tiles.push(tile);
            Ok::<(), ()>(())
        };
        if misses == 0 || (misses == 1 && hits == 0) {
            for t in ready {
                submit(t)?;
            }
            for t in pending {
                submit(build(t))?;
            }
        } else {
            // Worker threads prepare full native scenes, never GPU resources.
            // The render thread drains hits immediately, then submits each ready
            // miss. All destination rectangles are disjoint. No waiting between
            // tiles and no extra scene allocation beyond the slot budget.
            let work = std::sync::Mutex::new(pending);
            let (send, recv) = std::sync::mpsc::channel();
            std::thread::scope(|scope| {
                for _ in 0..misses.min(2) {
                    let (send, work, build) = (send.clone(), &work, &build);
                    scope.spawn(move || {
                        loop {
                            let job = work.lock().unwrap().pop();
                            let Some(t) = job else { break };
                            if send.send(build(t)).is_err() {
                                break;
                            }
                        }
                    });
                }
                drop(send);
                for t in ready {
                    submit(t)?;
                }
                for t in recv {
                    submit(t)?;
                }
                Ok::<(), ()>(())
            })?;
        }
        Ok((hits, misses))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_partition() {
        for origin in [-1227, -384, -383, -1, 0, 1, 383, 384, 1227] {
            for length in [1, 383, 384, 385, 658, 1379] {
                let mut next = 0;
                for i in span(origin, length, 384) {
                    let p = origin + 384 * i;
                    assert_eq!(p.max(0), next);
                    next = (p + 384).min(i64::from(length));
                }
                assert_eq!(next, i64::from(length));
            }
        }
    }
}
