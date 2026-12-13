//! Exact, bounded views per zoom for an immutable scene. The optional
//! presentation preview never feeds the exact scene cache.
use vello_hybrid::Scene;
use wgpu::{Device, Queue, Texture};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Key(u64, u64, u64);

impl Key {
    fn new(z: f64, x: f64, y: f64) -> Self {
        Self(z.to_bits(), x.to_bits(), y.to_bits())
    }
}

/// The active Scene remains with the caller. Use only this cache to mutate it.
/// Recreate on any edit to the underlying map, resources or drawing style.
pub struct Cache {
    active: Option<Key>,
    size: (u16, u16),
    inactive: Vec<(Key, Scene)>,
    levels: usize,
    per_level: usize,
}

impl Cache {
    pub fn new(levels: usize, per_level: usize) -> Self {
        Self {
            active: None,
            size: (0, 0),
            inactive: Vec::new(),
            levels,
            per_level,
        }
    }

    pub fn has(&self, z: f64, x: f64, y: f64) -> bool {
        let key = Key::new(z, x, y);
        self.active == Some(key) || self.inactive.iter().any(|(k, _)| *k == key)
    }

    /// True if an exact zoom and origin matched, false if draw was invoked.
    pub fn render(
        &mut self,
        scene: &mut Scene,
        z: f64,
        x: f64,
        y: f64,
        draw: impl FnOnce(&mut Scene),
    ) -> bool {
        if self.levels == 0 || self.per_level == 0 {
            draw(scene);
            return false;
        }
        let size = (scene.width(), scene.height());
        if size != self.size {
            self.active = None;
            self.inactive.clear();
            self.size = size;
        }
        let key = Key::new(z, x, y);
        if self.active == Some(key) {
            return true;
        }
        if let Some(last) = self.active.replace(key) {
            if let Some(i) = self.inactive.iter().position(|(k, _)| *k == key) {
                let (_, mut next) = self.inactive.remove(i);
                std::mem::swap(&mut next, scene);
                self.inactive.push((last, next));
                return true;
            }
            // Entries ordered from least to most recently used. Protect other
            // zoom levels from sweeps of many views at the current scale.
            let mut keys: Vec<Key> = self.inactive.iter().map(|(k, _)| *k).collect();
            keys.push(last);
            let mut victim = None;
            let at_zoom = keys.iter().filter(|k| k.0 == key.0).count();
            if at_zoom >= self.per_level {
                victim = keys.iter().position(|k| k.0 == key.0);
            } else if at_zoom == 0 {
                let mut distinct = Vec::new();
                for k in keys.iter().rev() {
                    if !distinct.contains(&k.0) {
                        distinct.push(k.0);
                    }
                }
                if distinct.len() >= self.levels {
                    let oldest = distinct[self.levels - 1];
                    victim = keys.iter().position(|k| k.0 == oldest);
                    // Keep the victim to recycle allocations, drop its siblings.
                    if let Some(i) = victim {
                        for j in (i + 1..self.inactive.len()).rev() {
                            if self.inactive[j].0.0 == oldest {
                                self.inactive.remove(j);
                            }
                        }
                    }
                }
            }
            if victim != Some(self.inactive.len()) {
                let mut next = victim
                    .map(|i| self.inactive.remove(i).1)
                    .unwrap_or_else(|| Scene::new(size.0, size.1));
                std::mem::swap(&mut next, scene);
                self.inactive.push((last, next));
            }
        }
        draw(scene);
        false
    }
}

// Shift the last *exact* premultiplied frame once. Sampling clamp is
// acceptable only within the one-pixel border of a transient preview.
const FILTER: &str = r#"
@group(0) @binding(0) var src:texture_2d<f32>;
@group(0) @binding(1) var linear_sampler:sampler;
@group(0) @binding(2) var<uniform> delta:vec2<f32>;
@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32>{
    let x=f32((i<<1u)&2u);
    let y=f32(i&2u);
    return vec4<f32>(2.0*x-1.0,2.0*y-1.0,0.0,1.0);
}
@fragment fn fs(@builtin(position) pos:vec4<f32>)->@location(0) vec4<f32>{
    let uv=(pos.xy-delta)/vec2<f32>(textureDimensions(src));
    return textureSampleLevel(src,linear_sampler,uv,0.0);
}
"#;

pub struct Preview {
    source: Texture,
    pipe: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    delta: wgpu::Buffer,
    last: Option<(f64, f64, f64)>,
}

impl Preview {
    pub fn new(device: &Device, target: &Texture) -> Self {
        let source = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Exact preview source"),
            size: target.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: target.format(),
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let filter = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Single phase shift"),
            source: wgpu::ShaderSource::Wgsl(FILTER.into()),
        });
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Subpixel preview"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &filter,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &filter,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target.format(),
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let delta = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Screen-space shift"),
            size: 8,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let source_view = source.create_view(&Default::default());
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Phase shift bindings"),
            layout: &pipe.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&source_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: delta.as_entire_binding(),
                },
            ],
        });
        Self {
            source,
            pipe,
            bindings,
            delta,
            last: None,
        }
    }
    pub fn remember(
        &mut self,
        device: &Device,
        queue: &Queue,
        target: &Texture,
        z: f64,
        x: f64,
        y: f64,
    ) {
        assert_eq!(self.source.size(), target.size());
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_texture(
            target.as_image_copy(),
            self.source.as_image_copy(),
            target.size(),
        );
        queue.submit([enc.finish()]);
        self.last = Some((z, x, y));
    }
    pub fn show(
        &self,
        device: &Device,
        queue: &Queue,
        target: &Texture,
        z: f64,
        x: f64,
        y: f64,
    ) -> bool {
        let Some((pz, px, py)) = self.last else {
            return false;
        };
        let (dx, dy) = (x - px, y - py);
        if pz != z
            || dx.abs() > 1.
            || dy.abs() > 1.
            || (dx == dx.round() && dy == dy.round())
            || target.size() != self.source.size()
        {
            return false;
        }
        let mut b = [0u8; 8];
        b[..4].copy_from_slice(&(dx as f32).to_le_bytes());
        b[4..].copy_from_slice(&(dy as f32).to_le_bytes());
        queue.write_buffer(&self.delta, 0, &b);
        let mut enc = device.create_command_encoder(&Default::default());
        let view = target.create_view(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Phase presentation"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipe);
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([enc.finish()]);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scale_retention() {
        let mut c = Cache::new(2, 2);
        let mut s = Scene::new(100, 100);
        for (z, x, h) in [
            (1., 0., false),
            (2., 0., false),
            (2., 1., false),
            (2., 2., false),
            (1., 0., true),
            (2., 1., true),
            (3., 0., false),
            (2., 2., true),
        ] {
            assert_eq!(c.render(&mut s, z, x, 0., |s| s.reset()), h);
        }
        assert!(!c.has(1., 0., 0.));
        assert!(c.has(3., 0., 0.));
    }
    #[test]
    fn singleton() {
        let mut c = Cache::new(1, 1);
        let mut s = Scene::new(100, 100);
        for i in 0..4 {
            assert!(!c.render(&mut s, 1., i as f64, 0., |s| s.reset()));
            assert!(c.inactive.is_empty());
            assert!(c.render(&mut s, 1., i as f64, 0., |_| panic!()));
        }
    }
}
