use wgpu::{
    Device, Extent3d, Origin3d, Queue, Texture, TextureDescriptor, TextureDimension, TextureUsages,
};
struct Entry {
    z: f64,
    x: f64,
    y: f64,
    tex: Texture,
}
pub struct Anchors {
    list: Vec<Entry>,
    cap: usize,
}
fn blit(device: &Device, q: &Queue, a: &Texture, b: &Texture, dx: i64, dy: i64) {
    let mut e = device.create_command_encoder(&Default::default());
    let mut src = a.as_image_copy();
    let mut dst = b.as_image_copy();
    let origin = |x: i64, y: i64| Origin3d {
        x: x.max(0) as u32,
        y: y.max(0) as u32,
        z: 0,
    };
    src.origin = origin(-dx, -dy);
    dst.origin = origin(dx, dy);
    e.copy_texture_to_texture(
        src,
        dst,
        Extent3d {
            width: a.width() - dx.unsigned_abs() as u32,
            height: a.height() - dy.unsigned_abs() as u32,
            depth_or_array_layers: 1,
        },
    );
    q.submit([e.finish()]);
}
impl Anchors {
    pub fn new(cap: usize) -> Self {
        Self {
            list: Vec::new(),
            cap,
        }
    }
    pub fn select(
        &mut self,
        b: &Texture,
        z: f64,
        x: f64,
        y: f64,
        overlap: bool,
    ) -> Option<(i64, i64, i64, i64)> {
        let (w, h) = (b.width() as i64, b.height() as i64);
        let i = self.list.iter().rposition(|a| {
            a.z == z
                && (x - a.x).fract() == 0.
                && (y - a.y).fract() == 0.
                && (overlap || (a.x == x && a.y == y))
        })?;
        let a = &self.list[i];
        let (dx, dy) = ((x - a.x) as i64, (y - a.y) as i64);
        if dx.abs() >= w || dy.abs() >= h {
            return None;
        }
        let v = self.list.remove(i);
        self.list.push(v);
        Some((dx.max(0), dy.max(0), (dx + w).min(w), (dy + h).min(h)))
    }
    pub fn restore(&self, d: &Device, q: &Queue, t: &Texture, x: f64, y: f64) {
        let a = self.list.last().unwrap();
        blit(d, q, &a.tex, t, (x - a.x) as i64, (y - a.y) as i64)
    }
    pub fn store(&mut self, d: &Device, q: &Queue, t: &Texture, z: f64, x: f64, y: f64) {
        if self.cap == 0 {
            return;
        }
        let tex = if self.list.len() == self.cap {
            self.list.remove(0).tex
        } else {
            d.create_texture(&TextureDescriptor {
                label: Some("phase anchor"),
                size: t.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: t.format(),
                usage: TextureUsages::COPY_SRC | TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        blit(d, q, t, &tex, 0, 0);
        self.list.push(Entry { z, x, y, tex })
    }
}
