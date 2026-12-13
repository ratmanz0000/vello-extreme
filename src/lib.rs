#![doc = include_str!("../README.md")]
//! See [MapRenderer] for the integrated rendering path.
#![forbid(unsafe_code)]
mod anchors;
mod clip;
mod index;
mod levels;
mod lod;
mod tiles;
pub use index::Index;
pub use levels::{Cache as SceneCache, Preview};
pub use lod::Lod;
pub use vello_common::{kurbo, peniko};
pub use vello_hybrid::Scene;
use vello_hybrid::{RenderSize, RenderTargetConfig, Renderer, Resources, TextureBindings};
pub use wgpu;
use wgpu::{Device, Queue, Texture, TextureFormat, TextureUsages};

/// Immutable geometry for ordered spatial queries. Keep paint data in the same order.
pub struct Cmd {
    path: kurbo::BezPath,
    bbox: kurbo::Rect,
    stroke: f64,
}
impl Cmd {
    /// The index pads the control box by twice the stroke width.
    /// Reject non-finite controls and widths.
    pub fn new(path: kurbo::BezPath, stroke: f64) -> Option<Self> {
        let bbox = path.control_box();
        if !path.is_finite()
            || !stroke.is_finite()
            || stroke < 0.
            || !bbox.inflate(2. * stroke, 2. * stroke).is_finite()
        {
            return None;
        }
        Some(Self { path, bbox, stroke })
    }
    pub fn path(&self) -> &kurbo::BezPath {
        &self.path
    }
    pub fn bounds(&self) -> kurbo::Rect {
        self.bbox
    }
    pub fn stroke_width(&self) -> f64 {
        self.stroke
    }
}

/// Pixel coordinates of the world origin. Zoom is pixels per world unit.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub zoom: f64,
    pub x: f64,
    pub y: f64,
}
/// Work submitted by one exact draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Full,
    Restored,
    Tiles { hits: usize, misses: usize },
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidCamera,
    InvalidTarget,
    Render,
}
/// A renderer for one immutable scene and fixed viewport.
/// Recreate on resize or device changes. Call invalidate after any scene change.
/// Supports single-sampled, linear RGBA8 textures with COPY_SRC, COPY_DST and RENDER_ATTACHMENT.
pub struct MapRenderer {
    full: Renderer,
    resources: Resources,
    scene: Scene,
    tiles: tiles::Cache,
    anchors: anchors::Anchors,
    w: u16,
    h: u16,
}
impl MapRenderer {
    pub fn new(device: &Device, target: &Texture) -> Result<Self, Error> {
        let width = target.width();
        let height = target.height();
        if !valid(target) || width > u16::MAX.into() || height > u16::MAX.into() {
            return Err(Error::InvalidTarget);
        }
        let (full, resources) = Renderer::new(
            device,
            &RenderTargetConfig {
                width,
                height,
                format: target.format(),
            },
        );
        let (w, h) = (width as u16, height as u16);
        let limit =
            32.max((width.div_ceil(384) as usize + 1) * (height.div_ceil(384) as usize + 1));
        Ok(Self {
            full,
            resources,
            scene: Scene::new(w, h),
            tiles: tiles::Cache::new(device, target.format(), 384, limit),
            anchors: anchors::Anchors::new(3),
            w,
            h,
        })
    }
    /// Discard retained images and prepared geometry.
    pub fn invalidate(&mut self) {
        self.tiles.clear();
        self.anchors = anchors::Anchors::new(3);
        self.scene.reset();
    }
    /// Submit an exact frame. The callback receives an empty scene, pixel dimensions,
    /// and a camera local to that surface. It may be called from two workers.
    /// Use solid vector paints without external textures or filters crossing tile edges.
    /// Commands execute asynchronously. Poll your device to measure completion.
    pub fn render(
        &mut self,
        d: &Device,
        q: &Queue,
        target: &Texture,
        camera: Camera,
        draw: impl Fn(&mut Scene, u16, u16, Camera) + Sync,
    ) -> Result<Work, Error> {
        if !valid(target) || target.width() != self.w as u32 || target.height() != self.h as u32 {
            return Err(Error::InvalidTarget);
        }
        let Camera { zoom: z, x, y } = camera;
        if !z.is_finite()
            || z <= 0.
            || !x.is_finite()
            || !y.is_finite()
            || x.abs() > 1e12
            || y.abs() > 1e12
        {
            return Err(Error::InvalidCamera);
        }
        let Some(rect) = self.anchors.select(target, z, x, y, true) else {
            self.scene.reset();
            draw(&mut self.scene, self.w, self.h, camera);
            let mut encoder = d.create_command_encoder(&Default::default());
            self.full
                .render(
                    &self.scene,
                    &mut self.resources,
                    d,
                    q,
                    &mut encoder,
                    &RenderSize {
                        width: self.w.into(),
                        height: self.h.into(),
                    },
                    &target.create_view(&Default::default()),
                    &TextureBindings::new(),
                )
                .map_err(|_| Error::Render)?;
            q.submit([encoder.finish()]);
            self.anchors.store(d, q, target, z, x, y);
            return Ok(Work::Full);
        };
        let work = if rect == (0, 0, self.w.into(), self.h.into()) {
            Work::Restored
        } else {
            let (hits, misses) = self
                .tiles
                .render_masked(d, q, target, z, x, y, Some(rect), |scene, w, h, tx, ty| {
                    scene.reset();
                    draw(
                        scene,
                        w,
                        h,
                        Camera {
                            zoom: z,
                            x: tx,
                            y: ty,
                        },
                    )
                })
                .map_err(|_| Error::Render)?;
            Work::Tiles { hits, misses }
        };
        self.anchors.restore(d, q, target, x, y);
        Ok(work)
    }
}
fn valid(t: &Texture) -> bool {
    t.format() == TextureFormat::Rgba8Unorm
        && t.dimension() == wgpu::TextureDimension::D2
        && t.depth_or_array_layers() == 1
        && t.mip_level_count() == 1
        && t.sample_count() == 1
        && t.usage().contains(
            TextureUsages::COPY_SRC | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT,
        )
}
