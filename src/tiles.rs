use crate::{Camera, Error, Scene, anchors::Region, kurbo::Rect};
use rayon::prelude::*;
use vello_hybrid::{RenderSize, RenderTargetConfig, Renderer, Resources, TextureBindings};
use wgpu::{
    CommandEncoder, Device, Extent3d, Origin3d, Queue, Texture, TextureDescriptor,
    TextureDimension, TextureUsages,
};
const PAD: i64 = 2;
pub enum Mode {
    Draw,
    Cached,
    Prepare(u16),
}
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
// Keep one blit per tile. Trim any complete edge already restored by the
// anchor. A diagonal corner can leave an L shape, so copy that tile whole.
fn copy_area(mut dest: Rect, skip: Option<Region>) -> Option<Rect> {
    let Some(r) = skip else { return Some(dest) };
    if r.damage.is_some_and(|a| a.intersect(dest).area() > 0.) {
        return Some(dest);
    }
    let a = r.area;
    if a.y0 <= dest.y0 && a.y1 >= dest.y1 {
        if a.x0 <= dest.x0 {
            dest.x0 = dest.x0.max(a.x1);
        } else if a.x1 >= dest.x1 {
            dest.x1 = dest.x1.min(a.x0);
        }
    } else if a.x0 <= dest.x0 && a.x1 >= dest.x1 {
        if a.y0 <= dest.y0 {
            dest.y0 = dest.y0.max(a.y1);
        } else if a.y1 >= dest.y1 {
            dest.y1 = dest.y1.min(a.y0);
        }
    }
    (dest.x0 < dest.x1 && dest.y0 < dest.y1).then_some(dest)
}
// Keep GPU submission on the caller thread. A rendezvous channel lets each
// worker start its next tile as soon as the previous scene is handed off.
// At most one scene per worker plus the scene being submitted is live.
fn pipeline<K: Copy + Send + Sync, S: Send>(
    pool: Option<&rayon::ThreadPool>,
    keys: &[K],
    build: impl Fn(&K) -> S + Sync,
    mut submit: impl FnMut(K, S) -> Result<(), Error>,
) -> Result<(), Error> {
    let Some(pool) = pool.filter(|_| keys.len() > 1) else {
        for key in keys {
            submit(*key, build(key))?;
        }
        return Ok(());
    };
    let build = &build;
    pool.in_place_scope(|scope| {
        let (tx, rx) = std::sync::mpsc::sync_channel(0);
        scope.spawn(move |_| {
            let _ = keys
                .par_iter()
                .try_for_each(|k| tx.send((*k, build(k))).map_err(|_| ()));
        });
        // Dropping rx on an error also releases workers waiting in send.
        for (key, scene) in rx {
            submit(key, scene)?;
        }
        Ok(())
    })
}
impl Cache {
    // Only the most recent completed ring is pinned at the current age.
    pub fn pack(
        &mut self,
        d: &Device,
        q: &Queue,
        center: &Texture,
        c: Camera,
        radius: u16,
        spare: u64,
    ) -> Option<(Camera, Texture)> {
        let s = self.side;
        let m = i64::from(radius).min(s);
        let bounds = |origin: f64, length: u32| {
            let o = origin.floor() as i64;
            let range = span(o + m, length + 2 * m as u32, s);
            let start = o + range.start() * s;
            (start, (o + (range.end() + 1) * s - start) as u32)
        };
        let (x, width) = bounds(c.x, center.width());
        let (y, height) = bounds(c.y, center.height());
        if width.max(height) > d.limits().max_texture_dimension_2d
            || 4 * u64::from(width) * u64::from(height) > spare
        {
            return None;
        }
        let tex = d.create_texture(&TextureDescriptor {
            label: Some("Pan neighborhood"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: center.format(),
            usage: TextureUsages::COPY_SRC | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut e = d.create_command_encoder(&Default::default());
        let mut dst = tex.as_image_copy();
        for tile in self.tiles.iter().filter(|v| v.age == self.age) {
            let mut src = tile.tex.as_image_copy();
            src.origin = Origin3d {
                x: PAD as u32,
                y: PAD as u32,
                z: 0,
            };
            dst.origin = Origin3d {
                x: (c.x.floor() as i64 + tile.key.x * s - x) as u32,
                y: (c.y.floor() as i64 + tile.key.y * s - y) as u32,
                z: 0,
            };
            e.copy_texture_to_texture(
                src,
                dst,
                Extent3d {
                    width: s as u32,
                    height: s as u32,
                    depth_or_array_layers: 1,
                },
            );
        }
        dst.origin = Origin3d {
            x: (-x) as u32,
            y: (-y) as u32,
            z: 0,
        };
        e.copy_texture_to_texture(center.as_image_copy(), dst, center.size());
        q.submit([e.finish()]);
        self.tiles.retain(|v| v.age != self.age);
        Some((
            Camera {
                x: c.x - x as f64,
                y: c.y - y as f64,
                ..c
            },
            tex,
        ))
    }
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
        mode: Mode,
        draw: &(impl Fn(&mut Scene, u16, u16, Camera) + Sync),
    ) -> Result<(usize, usize), Error> {
        let s = self.side;
        let prefetch = matches!(mode, Mode::Prepare(_));
        let margin = if let Mode::Prepare(r) = mode {
            i64::from(r).min(s)
        } else {
            0
        };
        let (ox, oy) = (c.x.floor() as i64, c.y.floor() as i64);
        let (w, h) = (t.width(), t.height());
        self.age = self.age.wrapping_add(1);
        let mut hits = 0;
        let mut pending = Vec::new();
        let mut copy = |key: Key, tex: &Texture, area: Rect| {
            if prefetch {
                return;
            }
            let (l, top) = (ox + key.x * s, oy + key.y * s);
            let mut src = tex.as_image_copy();
            src.origin = Origin3d {
                x: (PAD + area.x0 as i64 - l) as u32,
                y: (PAD + area.y0 as i64 - top) as u32,
                z: 0,
            };
            let mut dst = t.as_image_copy();
            dst.origin = Origin3d {
                x: area.x0 as u32,
                y: area.y0 as u32,
                z: 0,
            };
            enc.copy_texture_to_texture(
                src,
                dst,
                Extent3d {
                    width: area.width() as u32,
                    height: area.height() as u32,
                    depth_or_array_layers: 1,
                },
            );
        };
        let extra = 2 * margin as u32;
        for y in span(oy + margin, h + extra, s) {
            for x in span(ox + margin, w + extra, s) {
                let l = ox + x * s;
                let top = oy + y * s;
                let dest = Rect::new(
                    l.max(-margin) as f64,
                    top.max(-margin) as f64,
                    (l + s).min(w as i64 + margin) as f64,
                    (top + s).min(h as i64 + margin) as f64,
                );
                let Some(area) = copy_area(dest, skip) else {
                    continue;
                };
                let key = Key {
                    zoom: c.zoom.to_bits(),
                    fx: (c.x - c.x.floor()).to_bits(),
                    fy: (c.y - c.y.floor()).to_bits(),
                    x,
                    y,
                };
                if let Some(tile) = self.tiles.iter_mut().find(|v| v.key == key) {
                    tile.age = self.age;
                    hits += 1;
                    copy(key, &tile.tex, area);
                } else {
                    pending.push((key, area))
                }
            }
        }
        if hits + pending.len() > self.limit {
            return Err(Error::Budget);
        }
        if prefetch {
            if margin > 0 {
                pending.sort_by_key(|(_, a)| {
                    let dx = (-a.x1).max(a.x0 - f64::from(w)).max(0.);
                    let dy = (-a.y1).max(a.y0 - f64::from(h)).max(0.);
                    (dx + dy) as u64
                });
            }
            pending.truncate(2);
        }
        let misses = pending.len();
        if matches!(mode, Mode::Cached) {
            return Ok((hits, misses));
        }
        if misses == 0 {
            return Ok((hits, 0));
        }
        let side = (s + 4) as u16;
        let size = RenderSize {
            width: side.into(),
            height: side.into(),
        };
        let build = |(k, _): &(Key, Rect)| {
            let mut scene = Scene::new(side, side);
            draw(&mut scene, side, side, k.camera(s));
            scene
        };
        pipeline(self.pool.as_ref(), &pending, build, |(key, area), scene| {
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
            copy(key, &tex, area);
            self.tiles.push(Tile {
                key,
                tex,
                age: self.age,
            });
            Ok(())
        })?;
        Ok((hits, misses))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copied_edges_preserve_corners_and_damage() {
        let tile = Rect::new(0., 0., 384., 384.);
        let clip = |area| copy_area(tile, Some(Region { area, damage: None }));
        assert_eq!(clip(tile), None);
        assert_eq!(
            clip(Rect::new(53., 0., 768., 768.)),
            Some(Rect::new(0., 0., 53., 384.))
        );
        assert_eq!(
            clip(Rect::new(0., 0., 384., 347.)),
            Some(Rect::new(0., 347., 384., 384.))
        );
        assert_eq!(clip(Rect::new(53., 37., 768., 768.)), Some(tile));
        let dirty = Region {
            area: tile,
            damage: Some(Rect::new(5., 5., 6., 6.)),
        };
        assert_eq!(copy_area(tile, Some(dirty)), Some(tile));
    }
    #[test]
    fn pipeline_submits_each_key_once_and_recovers_from_errors() {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();
        let keys = [0, 1, 2, 3, 4, 5, 6];
        for pool in [None, Some(&pool)] {
            let fail = pipeline(pool, &keys, |k| *k, |_, _| Err(Error::Render));
            assert_eq!(fail, Err(Error::Render));
            let caller = std::thread::current().id();
            let mut done = Vec::new();
            pipeline(
                pool,
                &keys,
                |k| k * 2,
                |key, scene| {
                    assert_eq!(std::thread::current().id(), caller);
                    assert_eq!(scene, key * 2);
                    done.push(key);
                    Ok(())
                },
            )
            .unwrap();
            done.sort_unstable();
            assert_eq!(done, keys);
        }
    }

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
