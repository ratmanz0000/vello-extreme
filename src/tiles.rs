use crate::{Camera, Error, Scene, anchors::Region, kurbo::Rect};
use rayon::prelude::*;
use vello_hybrid::{RenderSize, RenderTargetConfig, Renderer, Resources, TextureBindings};
use wgpu::{
    CommandEncoder, Device, Extent3d, Origin3d, Queue, Texture, TextureDescriptor,
    TextureDimension, TextureUsages,
};
const PAD: i64 = 2;
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    zoom: u64,
    fx: u64,
    fy: u64,
    x: i64,
    y: i64,
}
impl Key {
    fn camera(self, s: i64) -> Camera {
        Camera {
            zoom: f64::from_bits(self.zoom),
            x: (PAD - self.x * s) as f64 + f64::from_bits(self.fx),
            y: (PAD - self.y * s) as f64 + f64::from_bits(self.fy),
        }
    }
}
struct Tile {
    key: Key,
    tex: Texture,
    age: u64,
}
pub struct Cache {
    side: i64,
    limit: usize,
    age: u64,
    tiles: Vec<Tile>,
    renderer: Renderer,
    resources: Resources,
    pool: Option<rayon::ThreadPool>,
}
fn span(origin: i64, length: u32, side: i64) -> std::ops::RangeInclusive<i64> {
    (-origin).div_euclid(side)..=(i64::from(length) - 1 - origin).div_euclid(side)
}
impl Cache {
    pub fn new(d: &Device, t: &Texture, side: u16, limit: usize, workers: usize) -> Self {
        let width = side as u32 + 4;
        let (renderer, resources) = Renderer::new(
            d,
            &RenderTargetConfig {
                format: t.format(),
                width,
                height: width,
            },
        );
        let pool = if workers > 1 {
            rayon::ThreadPoolBuilder::new()
                .num_threads(workers)
                .build()
                .ok()
        } else {
            None
        };
        Self {
            side: side.into(),
            limit,
            age: 0,
            tiles: Vec::new(),
            renderer,
            resources,
            pool,
        }
    }
    pub fn clear(&mut self) {
        self.tiles.clear()
    }
    pub fn damage(&mut self, r: Rect) {
        let side = self.side;
        self.tiles.retain(|t| {
            t.key
                .camera(side)
                .project(r)
                .intersect(Rect::new(0., 0., (side + 4) as f64, (side + 4) as f64))
                .area()
                == 0.
        });
    }
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        d: &Device,
        q: &Queue,
        t: &Texture,
        enc: &mut CommandEncoder,
        c: Camera,
        skip: Option<Region>,
        prefetch: bool,
        draw: &(impl Fn(&mut Scene, u16, u16, Camera) + Sync),
    ) -> Result<(usize, usize), Error> {
        let s = self.side;
        let (ox, oy) = (c.x.floor() as i64, c.y.floor() as i64);
        let (w, h) = (t.width(), t.height());
        self.age = self.age.wrapping_add(1);
        let mut active = Vec::new();
        let mut pending = Vec::new();
        for y in span(oy, h, s) {
            for x in span(ox, w, s) {
                let l = ox + x * s;
                let top = oy + y * s;
                let dest = Rect::new(
                    l.max(0) as f64,
                    top.max(0) as f64,
                    (l + s).min(w as i64) as f64,
                    (top + s).min(h as i64) as f64,
                );
                if skip.is_some_and(|r| {
                    r.area.contains_rect(dest)
                        && r.damage.is_none_or(|a| a.intersect(dest).area() == 0.)
                }) {
                    continue;
                }
                let key = Key {
                    zoom: c.zoom.to_bits(),
                    fx: (c.x - c.x.floor()).to_bits(),
                    fy: (c.y - c.y.floor()).to_bits(),
                    x,
                    y,
                };
                if let Some(tile) = self.tiles.iter_mut().find(|v| v.key == key) {
                    tile.age = self.age;
                } else {
                    pending.push(key)
                }
                active.push(key);
            }
        }
        let hits = active.len() - pending.len();
        if active.len() > self.limit {
            return Err(Error::Budget);
        }
        if prefetch {
            pending.truncate(2);
        }
        let misses = pending.len();
        let side = (s + 4) as u16;
        let size = RenderSize {
            width: side.into(),
            height: side.into(),
        };
        let build = |k: &Key| {
            let mut scene = Scene::new(side, side);
            draw(&mut scene, side, side, k.camera(s));
            scene
        };
        // Limit temporary scene memory even when the whole viewport is dirty.
        for batch in pending.chunks(2) {
            let scenes: Vec<_> = match &self.pool {
                Some(pool) if batch.len() > 1 => {
                    pool.install(|| batch.par_iter().map(build).collect())
                }
                _ => batch.iter().map(build).collect(),
            };
            for (&key, scene) in batch.iter().zip(scenes) {
                let tex = if self.tiles.len() < self.limit {
                    d.create_texture(&TextureDescriptor {
                        label: Some("Retained map tile"),
                        size: Extent3d {
                            width: side.into(),
                            height: side.into(),
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: TextureDimension::D2,
                        format: t.format(),
                        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
                        view_formats: &[],
                    })
                } else {
                    let i = self
                        .tiles
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| v.age != self.age)
                        .min_by_key(|(_, v)| v.age)
                        .ok_or(Error::Budget)?
                        .0;
                    self.tiles.swap_remove(i).tex
                };
                // Vello stages writes to shared buffers. Submit each miss before reusing them.
                let mut cmd = d.create_command_encoder(&Default::default());
                self.renderer
                    .render(
                        &scene,
                        &mut self.resources,
                        d,
                        q,
                        &mut cmd,
                        &size,
                        &tex.create_view(&Default::default()),
                        &TextureBindings::new(),
                    )
                    .map_err(|_| Error::Render)?;
                q.submit([cmd.finish()]);
                self.tiles.push(Tile {
                    key,
                    tex,
                    age: self.age,
                });
            }
        }
        if !prefetch {
            for key in active {
                let tile = self
                    .tiles
                    .iter()
                    .find(|v| v.key == key)
                    .ok_or(Error::Render)?;
                let (l, top) = (ox + key.x * s, oy + key.y * s);
                let (x, y) = (l.max(0), top.max(0));
                let mut src = tile.tex.as_image_copy();
                src.origin = Origin3d {
                    x: (PAD + x - l) as u32,
                    y: (PAD + y - top) as u32,
                    z: 0,
                };
                let mut dst = t.as_image_copy();
                dst.origin = Origin3d {
                    x: x as u32,
                    y: y as u32,
                    z: 0,
                };
                enc.copy_texture_to_texture(
                    src,
                    dst,
                    Extent3d {
                        width: ((l + s).min(w as i64) - x) as u32,
                        height: ((top + s).min(h as i64) - y) as u32,
                        depth_or_array_layers: 1,
                    },
                );
            }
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
