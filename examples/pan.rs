//! Deterministic map-like workload. Run with cargo run --release --example pan.
use std::time::Instant;
use vello_extreme::{
    Camera, MapRenderer, Scene,
    kurbo::{Affine, Rect, Shape},
    peniko::Color,
    wgpu::*,
};
fn draw(scene: &mut Scene, _: u16, _: u16, c: Camera) {
    scene.set_transform(Affine::translate((c.x, c.y)) * Affine::scale(c.zoom));
    for i in 0..8192 {
        let x = (i * 131 % 2309) as f64 - 700.;
        let y = (i * 83 % 1223) as f64 - 400.;
        scene.set_paint(Color::from_rgba8((i % 255) as u8, 150, 202, 160));
        scene.fill_path(&Rect::new(x, y, x + 7., y + 3.).to_path(0.1));
    }
}
fn main() {
    let instance = Instance::default();
    let a = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    eprintln!("{:?}", a.get_info());
    let (d, q) = pollster::block_on(a.request_device(&Default::default())).unwrap();
    let t = d.create_texture(&TextureDescriptor {
        label: None,
        size: Extent3d {
            width: 1379,
            height: 658,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::COPY_SRC | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let mut r = MapRenderer::new(&d, &t).unwrap();
    let mut pan = Vec::new();
    let mut returns = Vec::new();
    for rep in 0..7 {
        for i in (0..=12).chain([50, 0]) {
            let now = Instant::now();
            let work = r
                .render(
                    &d,
                    &q,
                    &t,
                    Camera {
                        zoom: 1.,
                        x: (53 * i) as f64,
                        y: (37 * i) as f64,
                    },
                    draw,
                )
                .unwrap();
            d.poll(PollType::wait_indefinitely()).unwrap();
            let us = now.elapsed().as_micros();
            if rep > 0 && (1..=12).contains(&i) {
                pan.push(us);
            }
            if rep > 0 && i == 0 {
                returns.push(us);
            }
            println!("{rep},{i},{us},{work:?}");
        }
    }
    for (label, mut values) in [("pan", pan), ("origin", returns)] {
        values.sort_unstable();
        let n = values.len();
        println!(
            "{label} n={n} median_us={} p95_us={}",
            (values[n / 2] + values[(n - 1) / 2]) / 2,
            values[(n * 95).div_ceil(100) - 1]
        );
    }
}
