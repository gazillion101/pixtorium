//! Spike: a separable Gaussian blur as a wgpu compute shader against the CPU
//! one: upload, compute and readback timed apart, 2 and 24 megapixels.
use eframe::egui_wgpu::wgpu;
use pixtorium::core::{Image, LcgRand, Rect};
use std::time::Instant;
use wgpu::util::DeviceExt;

const SHADER: &str = r#"
struct P { w: u32, h: u32, r: i32, horizontal: u32 };
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> kern: array<f32>;
@group(0) @binding(2) var<storage, read> src: array<u32>;
@group(0) @binding(3) var<storage, read_write> dst: array<u32>;

fn unpack(v: u32) -> vec3<f32> {
    return vec3<f32>(f32(v & 255u), f32((v >> 8u) & 255u), f32((v >> 16u) & 255u));
}
@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    var acc = vec3<f32>(0.0);
    for (var j = -p.r; j <= p.r; j = j + 1) {
        var sx = i32(id.x); var sy = i32(id.y);
        if (p.horizontal == 1u) { sx = clamp(sx + j, 0, i32(p.w) - 1); } else { sy = clamp(sy + j, 0, i32(p.h) - 1); }
        acc = acc + kern[u32(j + p.r)] * unpack(src[u32(sy) * p.w + u32(sx)]);
    }
    let c = vec3<u32>(clamp(round(acc), vec3<f32>(0.0), vec3<f32>(255.0)));
    dst[id.y * p.w + id.x] = c.x | (c.y << 8u) | (c.z << 16u) | (255u << 24u);
}
"#;

fn photo(w: usize, h: usize) -> Image {
    let mut rng = LcgRand::new(7);
    let mut img = Image::new(w, h, [0; 3]);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let n = (rng.rand().rem_euclid(17)) as f32 - 8.0;
            img.px[y * w + x] = [
                (60.0 + 120.0 * fx + n).clamp(0.0, 255.0) as u8,
                (90.0 + 90.0 * fy + n).clamp(0.0, 255.0) as u8,
                (140.0 - 80.0 * fx * fy + n).clamp(0.0, 255.0) as u8,
            ];
        }
    }
    img
}

fn main() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .expect("adapter");
    println!("adapter: {:?}", adapter.get_info().name);
    let mut limits = wgpu::Limits::default();
    limits.max_storage_buffer_binding_size = adapter.limits().max_storage_buffer_binding_size;
    limits.max_buffer_size = adapter.limits().max_buffer_size;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: limits,
        ..Default::default()
    }))
    .expect("device");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    for (mp, sigma) in [(2.0f64, 3.0f32), (2.0, 6.0), (24.0, 3.0)] {
        let w = ((mp * 1e6 * 1.5).sqrt()) as usize;
        let h = (w as f64 / 1.5) as usize;
        let img = photo(w, h);
        let rect = Rect { x: 0, y: 0, w, h };
        let t = Instant::now();
        let cpu = pixtorium::ops::filters::gaussian_blur(&img, rect, sigma);
        let cpu_ms = t.elapsed().as_secs_f64() * 1000.0;
        let r = (3.0 * sigma).ceil() as i32;
        let k: Vec<f32> = (-r..=r)
            .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
            .collect();
        let sum: f32 = k.iter().sum();
        let k: Vec<f32> = k.iter().map(|v| v / sum).collect();
        for run in 0..2 {
            let t0 = Instant::now();
            let bytes: Vec<u32> = img
                .px
                .iter()
                .map(|p| p[0] as u32 | (p[1] as u32) << 8 | (p[2] as u32) << 16 | 255 << 24)
                .collect();
            let size = (bytes.len() * 4) as u64;
            let a = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck_cast(&bytes),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            });
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let c = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let kb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck_cast(&k),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let params = |horizontal: u32| {
                let v = [w as u32, h as u32, r as u32, horizontal];
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: bytemuck_cast(&v),
                    usage: wgpu::BufferUsages::UNIFORM,
                })
            };
            let (ph, pv) = (params(1), params(0));
            let group = |p: &wgpu::Buffer, s: &wgpu::Buffer, d: &wgpu::Buffer| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: p.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: kb.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: s.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: d.as_entire_binding(),
                        },
                    ],
                })
            };
            let (g1, g2) = (group(&ph, &a, &b), group(&pv, &b, &c));
            let read = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.submit([]);
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            let t_up = t0.elapsed().as_secs_f64() * 1000.0;
            let t1 = Instant::now();
            let mut enc = device.create_command_encoder(&Default::default());
            for g in [&g1, &g2] {
                let mut pass = enc.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, g, &[]);
                pass.dispatch_workgroups((w as u32).div_ceil(16), (h as u32).div_ceil(16), 1);
            }
            enc.copy_buffer_to_buffer(&c, 0, &read, 0, size);
            queue.submit([enc.finish()]);
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            let t_gpu = t1.elapsed().as_secs_f64() * 1000.0;
            let t2 = Instant::now();
            let slice = read.slice(..);
            slice.map_async(wgpu::MapMode::Read, |_| {});
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            let data = slice.get_mapped_range();
            let words: Vec<u32> = data
                .chunks_exact(4)
                .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            let t_read = t2.elapsed().as_secs_f64() * 1000.0;
            let mut worst = 0i32;
            for (i, wd) in words.iter().enumerate().step_by(97) {
                let g = [
                    (wd & 255) as i32,
                    ((wd >> 8) & 255) as i32,
                    ((wd >> 16) & 255) as i32,
                ];
                for ch in 0..3 {
                    worst = worst.max((g[ch] - cpu.px[i][ch] as i32).abs());
                }
            }
            if run == 1 {
                println!(
                    "{mp} MP sigma {sigma}: cpu {cpu_ms:.1} ms | gpu upload {t_up:.1} compute {t_gpu:.1} readback {t_read:.1} total {:.1} ms | worst diff {worst}",
                    t_up + t_gpu + t_read
                );
            }
        }
    }
}

fn bytemuck_cast<T>(v: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}
