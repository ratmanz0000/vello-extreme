use vello_extreme::{
    Camera, MapRenderer, Scene, Work,
    kurbo::{Affine, Rect, Shape},
    peniko::Color,
    wgpu::*,
};
fn snapshot(d: &Device, q: &Queue, t: &Texture) -> Vec<u8> {
    let stride = 4 * t.width();
    assert_eq!(stride % 256, 0);
    let buf = d.create_buffer(&BufferDescriptor {
        label: None,
        size: u64::from(stride) * u64::from(t.height()),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut e = d.create_command_encoder(&Default::default());
    e.copy_texture_to_buffer(
        t.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buf,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        t.size(),
    );
    q.submit([e.finish()]);
    buf.slice(..).map_async(MapMode::Read, |r| r.unwrap());
    d.poll(PollType::wait_indefinitely()).unwrap();
    let view = buf.slice(..).get_mapped_range();
    #[cfg(feature = "wgpu30")]
    let view = view.expect("readback buffer mapped for the pixel comparison");
    view.to_vec()
}
fn draw(s: &mut Scene, _: u16, _: u16, c: Camera) {
    s.set_transform(Affine::translate((c.x, c.y)) * Affine::scale(c.zoom));
    s.set_paint(Color::from_rgba8(200, 60, 30, 128));
    s.fill_path(&Rect::new(-200., 10., 1200., 360.).to_path(0.1));
    s.set_paint(Color::from_rgba8(30, 70, 230, 128));
    s.fill_path(&Rect::new(-90., 22., 430., 180.).to_path(0.1));
}
fn device(backend: Backend) -> (Device, Queue) {
    let mut desc = InstanceDescriptor::new_without_display_handle();
    desc.backends = backend.into();
    let instance = Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let info = adapter.get_info();
    eprintln!("{info:?}");
    assert_eq!(info.backend, backend);
    pollster::block_on(adapter.request_device(&Default::default())).unwrap()
}

pub fn tile_edges_returns_and_edits(backend: Backend) {
    let (d, q) = device(backend);
    let t = d.create_texture(&TextureDescriptor {
        label: None,
        size: Extent3d {
            width: 768,
            height: 384,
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
    let start = Camera {
        zoom: 1.,
        x: 0.,
        y: 0.,
    };
    assert_eq!(r.render(&d, &q, &t, start, draw), Ok(Work::Full));
    let a = snapshot(&d, &q, &t);
    assert_eq!(a[4 * (768 * 60 + 20) + 3], 192);
    let pan = Camera {
        x: 53.,
        y: 37.,
        ..start
    };
    assert_eq!(r.try_cached(&d, &q, &t, pan), Ok(None));
    assert!(snapshot(&d, &q, &t) == a);
    assert!(matches!(r.render(&d,&q,&t,pan,draw),Ok(Work::Tiles{misses,..}) if misses>0));
    let tiled = snapshot(&d, &q, &t);
    assert!(matches!(
        r.try_cached(&d, &q, &t, pan),
        Ok(Some(Work::Tiles { misses: 0, .. }))
    ));
    assert!(snapshot(&d, &q, &t) == tiled);
    assert!(matches!(r.render(&d,&q,&t,pan,draw),Ok(Work::Tiles{hits,misses:0}) if hits>0));
    assert_eq!(
        r.render(&d, &q, &t, Camera { zoom: 1.5, ..start }, draw),
        Ok(Work::Full)
    );
    assert_eq!(r.render(&d, &q, &t, start, draw), Ok(Work::Restored));
    assert!(snapshot(&d, &q, &t) == a);
    r.invalidate();
    assert_eq!(r.render(&d, &q, &t, pan, draw), Ok(Work::Full));
    assert!(snapshot(&d, &q, &t) == tiled);
    // Prepare a full neighborhood in short batches, without altering the target.
    r.invalidate();
    assert_eq!(r.prepare_pan(&d, &q, &t, start, 128, draw), Ok(0));
    r.render(&d, &q, &t, start, draw).unwrap();
    let mut count = 0;
    for _ in 0..8 {
        let n = r.prepare_pan(&d, &q, &t, start, 128, draw).unwrap();
        assert!(n <= 2);
        count += n;
        if n == 0 {
            break;
        }
    }
    assert_eq!(count, 10);
    assert!(snapshot(&d, &q, &t) == a);
    assert_eq!(
        r.try_cached(&d, &q, &t, Camera { x: 0.5, ..start }),
        Ok(None)
    );
    assert_eq!(r.try_cached(&d, &q, &t, pan), Ok(Some(Work::Restored)));
    assert!(snapshot(&d, &q, &t) == tiled);
    for (x, y) in [(53., 37.), (-128., -128.), (128., -128.), (-128., 128.)] {
        let c = Camera { x, y, ..start };
        assert_eq!(r.render(&d, &q, &t, c, draw), Ok(Work::Restored));
        let cached = snapshot(&d, &q, &t);
        let mut reference = MapRenderer::new(&d, &t).unwrap();
        reference.render(&d, &q, &t, c, draw).unwrap();
        assert!(snapshot(&d, &q, &t) == cached);
    }
    r.invalidate_region(Rect::new(0., 0., 200., 200.));
    assert_eq!(r.prepare_pan(&d, &q, &t, start, 128, draw), Ok(0));
    assert!(matches!(r.render(&d,&q,&t,pan,draw),Ok(Work::Tiles{misses,..}) if misses>0));
    assert!(snapshot(&d, &q, &t) == tiled);
    r.invalidate();
    r.render(&d, &q, &t, pan, |_, _, _, _| {}).unwrap();
    assert!(snapshot(&d, &q, &t).iter().all(|&v| v == 0));
}
pub fn damage_and_prediction_match_a_full_redraw(backend: Backend) {
    let (d, q) = device(backend);
    let t = d.create_texture(&TextureDescriptor {
        label: None,
        size: Extent3d {
            width: 1152,
            height: 768,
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
    let c = Camera {
        zoom: 1.,
        x: 0.,
        y: 0.,
    };
    for x in [0., 2000., 4000.] {
        assert_eq!(
            r.render(&d, &q, &t, Camera { x, ..c }, draw),
            Ok(Work::Full)
        );
    }
    assert_eq!(r.render(&d, &q, &t, c, draw), Ok(Work::Restored));
    let frame = snapshot(&d, &q, &t);
    let mut pyramid = vello_extreme::ZoomPyramid::new(2);
    pyramid.remember(&d, &q, &t, c);
    assert!(pyramid.show(&d, &q, &t, Camera { zoom: 1.5, ..c }));
    let preview = snapshot(&d, &q, &t);
    assert_ne!(frame, preview);
    assert_eq!(preview[4 * (1152 * 70 + 60) + 3], 192);
    assert!(!pyramid.show(&d, &q, &t, Camera { zoom: 0.75, ..c }));
    pyramid.clear();
    assert!(!pyramid.show(&d, &q, &t, Camera { zoom: 1.5, ..c }));
    r.render(&d, &q, &t, c, draw).unwrap();
    let pan = Camera { x: 53., ..c };
    assert_eq!(r.prefetch(&d, &q, &t, pan, draw), Ok(2));
    assert!(frame == snapshot(&d, &q, &t));
    assert_eq!(
        r.render(&d, &q, &t, pan, draw),
        Ok(Work::Tiles { hits: 2, misses: 0 })
    );
    let edited = |s: &mut Scene, w, h, v: Camera| {
        draw(s, w, h, v);
        s.set_paint(Color::from_rgba8(12, 55, 88, 100));
        s.fill_path(&Rect::new(357., 18., 405., 61.).to_path(0.1));
    };
    let damage = Rect::new(357., 18., 405., 61.);
    r.invalidate_region(damage);
    assert!(matches!(
        r.render(&d, &q, &t, c, edited),
        Ok(Work::Tiles { misses: 2, .. })
    ));
    let patched = snapshot(&d, &q, &t);
    assert!(patched != frame);
    assert_eq!(r.render(&d, &q, &t, c, edited), Ok(Work::Restored));
    r.invalidate();
    r.render(&d, &q, &t, c, edited).unwrap();
    assert!(patched == snapshot(&d, &q, &t));
    r.invalidate_region(damage);
    r.render(&d, &q, &t, c, draw).unwrap();
    assert!(frame == snapshot(&d, &q, &t));
}

#[cfg(feature = "wgpu30")]
pub fn viewport_returns(backend: Backend) {
    use vello_extreme::viewport::Viewport;
    let (d, q) = device(backend);
    let size = (768, 384);
    let mut v = Viewport::new(&d, size.0, size.1).unwrap();
    let a = Camera {
        zoom: 1.,
        x: 0.,
        y: 0.,
    };
    let b = Camera { zoom: 2., ..a };
    for (camera, expected) in [(a, false), (b, false), (a, true), (b, true)] {
        let frame = v
            .render_atlas(&d, &q, size, camera, |s, _, w, h, c| {
                crossing(s, w, h, c);
                Ok(())
            })
            .unwrap();
        assert_eq!(frame.reused, expected);
    }
    let render = |v: &mut Viewport, camera| {
        v.render_atlas(&d, &q, size, camera, |s, _, w, h, c| {
            crossing(s, w, h, c);
            Ok(())
        })
        .unwrap()
    };
    let frozen = render(&mut v, b);
    let pixels = snapshot(&d, &q, &frozen.texture);
    assert!(v.detach_output(&d, &frozen.texture));
    assert!(!v.detach_output(&d, &frozen.texture));
    assert!(render(&mut v, a).reused);
    let replacement = render(&mut v, b);
    assert!(!replacement.reused);
    assert_ne!(replacement.texture, frozen.texture);
    assert_eq!(snapshot(&d, &q, &replacement.texture), pixels);
    render(&mut v, Camera { x: 18., ..a });
    render(&mut v, Camera { x: 20., ..a });
    assert_eq!(snapshot(&d, &q, &frozen.texture), pixels);
    #[cfg(target_os = "linux")]
    {
        use vello_extreme::peniko::{Blob, FontData};
        let data = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").unwrap();
        let font = FontData::new(Blob::new(std::sync::Arc::new(data)), 0);
        let mut view = Viewport::new(&d, size.0, size.1).unwrap();
        // One glyph crosses the horizontal band cut. A second enters
        // through the exposed pan strip. Compare with standalone frames.
        let letters =
            |scene: &mut Scene, res: &mut vello_extreme::Resources, _: u16, _: u16, cam: Camera| {
                scene.set_transform(Affine::translate((cam.x, cam.y)));
                scene.set_paint(Color::from_rgba8(190, 30, 60, 160));
                scene
                    .glyph_run(res, &font)
                    .font_size(32.)
                    .hint(false)
                    .atlas_cache(true)
                    .fill_glyphs(
                        [
                            glifo::Glyph {
                                id: 36,
                                x: 32.,
                                y: 204.,
                            },
                            glifo::Glyph {
                                id: 36,
                                x: -24.,
                                y: 204.,
                            },
                        ]
                        .into_iter(),
                    )
                    .unwrap();
                Ok::<_, vello_extreme::Error>(())
            };
        let mut tiled = Viewport::new(&d, size.0, size.1).unwrap();
        tiled.set_cold_bands(true);
        let calls = std::sync::atomic::AtomicUsize::new(0);
        for (x, expected) in [(0., 2), (32., 0), (48., 0), (0., 0)] {
            let camera = Camera { x, ..a };
            let mut fresh = Viewport::new(&d, size.0, size.1).unwrap();
            let full = fresh.render_atlas(&d, &q, size, camera, &letters).unwrap();
            let frame = tiled
                .render_atlas_with_bands(&d, &q, size, camera, true, |s, r, w, h, c| {
                    calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    letters(s, r, w, h, c)
                })
                .unwrap();
            let n = calls.swap(0, std::sync::atomic::Ordering::Relaxed);
            if x == 0. {
                assert_eq!(n, expected);
            }
            if x == 32. {
                assert!(matches!(frame.work,Work::Tiles{misses,..} if misses>0));
            }
            if x == 48. {
                assert!(matches!(frame.work,Work::Tiles{hits,..} if hits>0));
                assert_eq!(n, 0);
            }
            assert!(snapshot(&d, &q, &frame.texture) == snapshot(&d, &q, &full.texture));
        }
        tiled.idle_step_atlas(&d, &q, None, &letters);
        drop(tiled);
        let mut reference = None;
        for offset in [0., 16., 32., 0.] {
            let camera = Camera { x: offset, ..a };
            let frame = view
                .render_atlas(&d, &q, size, camera, |scene, res, _, _, cam| {
                    scene.set_transform(Affine::translate((cam.x, 0.)));
                    scene.set_paint(Color::from_rgba8(190, 30, 60, 160));
                    scene
                        .glyph_run(res, &font)
                        .font_size(32.)
                        .hint(false)
                        .atlas_cache(true)
                        .fill_glyphs(
                            [glifo::Glyph {
                                id: 36,
                                x: 32.,
                                y: 64.,
                            }]
                            .into_iter(),
                        )
                        .unwrap();
                    Ok(())
                })
                .unwrap();
            assert!(!frame.reused);
            assert_eq!(
                frame.work,
                if offset == 0. && reference.is_some() {
                    Work::Restored
                } else {
                    Work::Full
                }
            );
            let pixels = snapshot(&d, &q, &frame.texture);
            let mut ink = Vec::new();
            for (i, p) in pixels.chunks_exact(4).enumerate() {
                if p[3] == 0 {
                    continue;
                }
                assert!(p[3] <= 161);
                let x = i % size.0 as usize;
                let y = i / size.0 as usize;
                assert!((40..=65).contains(&y));
                ink.push((x.checked_sub(offset as usize).unwrap(), y, p.to_vec()));
            }
            assert!(ink.len() > 50);
            assert!(
                ink.iter()
                    .any(|(_, _, p)| p[3] >= 158 && p[0] > p[2] && p[2] > p[1])
            );
            assert_eq!(&ink, reference.get_or_insert_with(|| ink.clone()));
        }
    }
    let first = v.render(&d, &q, size, a, crossing).unwrap();
    assert!(!first.reused);
    let rgba = snapshot(&d, &q, &first.texture);
    assert!(rgba.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
    // The zoom changes the sampling phase of translucent overlapping fills.
    // Compare every byte, including both sides of the split, against a
    // standalone full pass. Reusing the same viewport here would hit its cache.
    fn crossing(s: &mut Scene, w: u16, h: u16, c: Camera) {
        draw(s, w, h, c);
        let mut path = vello_extreme::kurbo::BezPath::new();
        path.move_to((8.25, 38.5));
        path.line_to((196.75, 141.5));
        path.line_to((196.75, 144.5));
        path.close_path();
        s.set_paint(Color::from_rgba8(21, 170, 40, 160));
        s.fill_path(&path);
    }
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let second = v
        .render_with_bands(&d, &q, size, b, true, |s, w, h, c| {
            calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            crossing(s, w, h, c);
        })
        .unwrap();
    assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 2);
    assert_eq!(second.work, Work::Full);
    let mut baseline = Viewport::new(&d, size.0, size.1).unwrap();
    let reference = baseline.render(&d, &q, size, b, crossing).unwrap();
    assert!(snapshot(&d, &q, &reference.texture) == snapshot(&d, &q, &second.texture));
    {
        let mut cold = Viewport::new(&d, size.0, size.1).unwrap();
        cold.set_cold_bands(true);
        calls.store(0, std::sync::atomic::Ordering::Relaxed);
        let split = cold
            .render_with_bands(&d, &q, size, a, true, |s, w, h, c| {
                calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                crossing(s, w, h, c);
            })
            .unwrap();
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 2);
        assert!(rgba == snapshot(&d, &q, &split.texture));
        // Reuse scratch at a different zoom, then release it under memory
        // pressure. Neither path may leave rows from the preceding frame.
        let next = cold
            .render_with_bands(&d, &q, size, b, true, crossing)
            .unwrap();
        assert_eq!(next.work, Work::Full);
        assert!(snapshot(&d, &q, &next.texture) == snapshot(&d, &q, &reference.texture));
        cold.idle_step(&d, &q, Some(1), crossing);
        cold.invalidate();
        let restored = cold.render(&d, &q, size, a, crossing).unwrap();
        assert!(rgba == snapshot(&d, &q, &restored.texture));
    }
    assert_ne!(first.slot, second.slot);
    assert_ne!(rgba, snapshot(&d, &q, &second.texture));
    let repeated = v
        .render(&d, &q, size, b, |_, _, _, _| panic!("duplicate camera"))
        .unwrap();
    assert!(repeated.reused);
    assert_eq!(repeated.slot, second.slot);
    assert_eq!(repeated.texture, second.texture);
    v.idle_step(&d, &q, Some(1), crossing);
    let back = v
        .render(&d, &q, size, a, |_, _, _, _| panic!("unexpected redraw"))
        .unwrap();
    assert!(back.reused);
    assert_eq!(first.texture, back.texture);
    assert!(rgba == snapshot(&d, &q, &back.texture));
    let near = Camera {
        zoom: b.zoom + 1e-9,
        ..b
    };
    assert!(!v.render(&d, &q, size, near, crossing).unwrap().reused);
    v.invalidate_region(Rect::new(20., 20., 30., 30.));
    assert!(!v.render(&d, &q, size, a, crossing).unwrap().reused);
    let key = (0, false);
    assert!(
        v.images()
            .upload(&d, &q, key, (2, 2), &[0; 3], None)
            .is_none()
    );
    let mip = v
        .images()
        .upload(&d, &q, key, (2, 2), &[0; 16], None)
        .unwrap();
    assert!(v.images().get((0, true)).is_none());
    // A rejected replacement must not evict the displayed mip.
    assert!(
        v.images()
            .upload(&d, &q, key, (2, 2), &[0; 16], Some(&[]))
            .is_none()
    );
    let resized = v.render(&d, &q, (512, 384), a, crossing).unwrap();
    assert!(!resized.reused);
    assert_eq!(resized.texture.width(), 512);
    assert_eq!(v.images().get(key), Some(mip));
    assert_eq!(v.images().resident_levels(), 1);
    v.invalidate();
    assert!(v.images().get(key).is_none());
    assert_eq!(v.images().resident_levels(), 0);
    let pixels = [255, 0, 0, 255].repeat(64);
    for (level, matrix, expected) in [
        (0, vello_extreme::ColorMatrix::INVERT, [0, 255, 255, 255]),
        (1, vello_extreme::ColorMatrix::IDENTITY, [255, 0, 0, 255]),
    ] {
        let image = v
            .images()
            .upload(&d, &q, (level, false), (64, 1), &pixels, Some(&[matrix]))
            .unwrap();
        assert_eq!(snapshot(&d, &q, &image), expected.repeat(64));
    }
    v.invalidate();
    assert_eq!(v.images().resident_levels(), 0);
    assert!(!v.render(&d, &q, (512, 384), a, draw).unwrap().reused);
}
