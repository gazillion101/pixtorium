//! The picture kept on the graphics card (UX-319): a picture uploaded once,
//! operations run on it as compute shaders without it coming back to the
//! processor, and read back only when a result is wanted as pixels. Where
//! there is no card that can compute, nothing here is made and the
//! processor does the work as before.

use crate::core::Image;
use eframe::egui_wgpu::wgpu;
use wgpu::util::DeviceExt;

/// The compute side of a graphics device.
pub struct Compute {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipes: Pipes,
    /// The largest picture (in bytes of pixels) a buffer can hold here.
    max_bytes: u64,
}

struct Pipes {
    to_float: wgpu::ComputePipeline,
    to_packed: wgpu::ComputePipeline,
    to_texture: wgpu::ComputePipeline,
    kernel: wgpu::ComputePipeline,
    boxes: wgpu::ComputePipeline,
}

/// A texture the window can draw, which a picture on the card is written
/// into without leaving the card.
pub struct Target {
    pub w: usize,
    pub h: usize,
    pub view: wgpu::TextureView,
}

/// A picture on the card: RGB bytes packed one pixel to a 32-bit word.
pub struct GpuImage {
    pub w: usize,
    pub h: usize,
    buf: wgpu::Buffer,
}

const SHADER: &str = r#"
struct P { w: u32, h: u32, r: i32, horizontal: u32 };
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> kern: array<f32>;
@group(0) @binding(2) var<storage, read> src: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> dst: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> packed: array<u32>;
@group(0) @binding(5) var out_tex: texture_storage_2d<rgba8unorm, write>;

fn unpack(v: u32) -> vec4<f32> {
    return vec4<f32>(f32(v & 255u), f32((v >> 8u) & 255u), f32((v >> 16u) & 255u), 0.0);
}

// Packed pixels to floats.
@compute @workgroup_size(16, 16)
fn to_float(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    let i = id.y * p.w + id.x;
    dst[i] = unpack(packed[i]);
}

// Packed pixels into a texture the window draws.
@compute @workgroup_size(16, 16)
fn to_texture(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    let v = unpack(packed[id.y * p.w + id.x]);
    textureStore(out_tex, vec2<i32>(id.xy), vec4<f32>(v.xyz / 255.0, 1.0));
}

// Floats to packed pixels, rounded.
@compute @workgroup_size(16, 16)
fn to_packed(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    let i = id.y * p.w + id.x;
    let c = vec3<u32>(clamp(round(src[i].xyz), vec3<f32>(0.0), vec3<f32>(255.0)));
    packed[i] = c.x | (c.y << 8u) | (c.z << 16u) | (255u << 24u);
}

// A weighted sum along a line, the picture's edge repeated.
@compute @workgroup_size(16, 16)
fn kernel_pass(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    var acc = vec4<f32>(0.0);
    for (var j = -p.r; j <= p.r; j = j + 1) {
        var sx = i32(id.x);
        var sy = i32(id.y);
        if (p.horizontal == 1u) {
            sx = clamp(sx + j, 0, i32(p.w) - 1);
        } else {
            sy = clamp(sy + j, 0, i32(p.h) - 1);
        }
        acc = acc + kern[u32(j + p.r)] * src[u32(sy) * p.w + u32(sx)];
    }
    dst[id.y * p.w + id.x] = acc;
}

// The mean along a line, over what is there (clipped at the edges).
@compute @workgroup_size(16, 16)
fn box_pass(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    var acc = vec4<f32>(0.0);
    var n = 0.0;
    for (var j = -p.r; j <= p.r; j = j + 1) {
        var sx = i32(id.x);
        var sy = i32(id.y);
        if (p.horizontal == 1u) { sx = sx + j; } else { sy = sy + j; }
        if (sx < 0 || sy < 0 || sx >= i32(p.w) || sy >= i32(p.h)) { continue; }
        acc = acc + src[u32(sy) * p.w + u32(sx)];
        n = n + 1.0;
    }
    dst[id.y * p.w + id.x] = acc / n;
}
"#;

fn words(img: &Image) -> Vec<u8> {
    let mut out = Vec::with_capacity(img.px.len() * 4);
    for p in &img.px {
        out.extend_from_slice(&[p[0], p[1], p[2], 255]);
    }
    out
}

impl Compute {
    /// The compute side of `device`, or `None` where it cannot compute.
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        adapter: &wgpu::Adapter,
    ) -> Option<Compute> {
        let flags = adapter.get_downlevel_capabilities().flags;
        if !flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS) {
            return None;
        }
        let limits = device.limits();
        let max_bytes = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("picture ops"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipe = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let pipes = Pipes {
            to_float: pipe("to_float"),
            to_packed: pipe("to_packed"),
            to_texture: pipe("to_texture"),
            kernel: pipe("kernel_pass"),
            boxes: pipe("box_pass"),
        };
        Some(Compute {
            device,
            queue,
            pipes,
            max_bytes,
        })
    }

    /// A device of its own, for tests and tools: `None` without a card that
    /// computes.
    pub fn headless() -> Option<Compute> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits {
                max_storage_buffer_binding_size: adapter.limits().max_storage_buffer_binding_size,
                max_buffer_size: adapter.limits().max_buffer_size,
                ..wgpu::Limits::default()
            },
            ..Default::default()
        }))
        .ok()?;
        Compute::new(device, queue, &adapter)
    }

    /// A texture of this size to show pictures in.
    pub fn target(&self, w: usize, h: usize) -> Target {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shown picture"),
            size: wgpu::Extent3d {
                width: w as u32,
                height: h as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        Target { w, h, view }
    }

    /// Writes a picture into a texture of the same size.
    pub fn show(&self, img: &GpuImage, target: &Target) {
        debug_assert_eq!((img.w, img.h), (target.w, target.h));
        let (w, h) = (img.w as u32, img.h as u32);
        let p = self.params(w, h, 0, true);
        let mut enc = self.device.create_command_encoder(&Default::default());
        let entries = [
            wgpu::BindGroupEntry {
                binding: 0,
                resource: p.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: img.buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&target.view),
            },
        ];
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipes.to_texture.get_bind_group_layout(0),
            entries: &entries,
        });
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipes.to_texture);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(w.div_ceil(16), h.div_ceil(16), 1);
        }
        self.queue.submit([enc.finish()]);
    }

    /// Waits until everything sent to the card is done.
    pub fn finish(&self) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }

    /// Whether a picture of this size can be worked on here: its planes in
    /// floating point (16 bytes a pixel) must fit in one buffer.
    pub fn fits(&self, w: usize, h: usize) -> bool {
        (w * h * 16) as u64 <= self.max_bytes
    }

    /// Puts a picture on the card.
    pub fn upload(&self, img: &Image) -> GpuImage {
        let buf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("picture"),
                contents: &words(img),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            });
        GpuImage {
            w: img.w,
            h: img.h,
            buf,
        }
    }

    fn empty(&self, w: usize, h: usize) -> GpuImage {
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("picture"),
            size: (w * h * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        GpuImage { w, h, buf }
    }

    /// Brings a picture back as pixels.
    pub fn download(&self, img: &GpuImage) -> Image {
        let size = (img.w * img.h * 4) as u64;
        let read = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&img.buf, 0, &read, 0, size);
        self.queue.submit([enc.finish()]);
        let slice = read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let data = slice.get_mapped_range();
        let mut out = Image::new(img.w, img.h, [0; 3]);
        for (p, c) in out.px.iter_mut().zip(data.chunks_exact(4)) {
            *p = [c[0], c[1], c[2]];
        }
        drop(data);
        read.unmap();
        out
    }

    /// A buffer of `n` floats of four (a picture's planes while it is worked
    /// on).
    fn floats(&self, w: usize, h: usize) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("planes"),
            size: (w * h * 16) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        })
    }

    fn small(&self, usage: wgpu::BufferUsages, bytes: &[u8]) -> wgpu::Buffer {
        self.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: if bytes.is_empty() { &[0; 4] } else { bytes },
                usage,
            })
    }

    /// Runs `pipe` over a `w` x `h` picture with these buffers at these
    /// bindings (bindings the shader does not use are left out).
    fn pass(
        &self,
        enc: &mut wgpu::CommandEncoder,
        pipe: &wgpu::ComputePipeline,
        (w, h): (u32, u32),
        buffers: &[(u32, &wgpu::Buffer)],
    ) {
        let entries: Vec<wgpu::BindGroupEntry> = buffers
            .iter()
            .map(|(binding, b)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: b.as_entire_binding(),
            })
            .collect();
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipe.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(w.div_ceil(16), h.div_ceil(16), 1);
    }

    fn params(&self, w: u32, h: u32, r: i32, horizontal: bool) -> wgpu::Buffer {
        let v: Vec<u8> = [w, h, r as u32, horizontal as u32]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        self.small(wgpu::BufferUsages::UNIFORM, &v)
    }

    /// Gaussian blur with standard deviation `sigma` pixels, as the
    /// processor does it: an exact separable kernel up to sigma 6 (the
    /// picture's edge repeated), beyond that three box blurs of matched
    /// widths (clipped at the edge). The planes stay in floating point
    /// between the passes, as they do there.
    pub fn gaussian_blur(&self, src: &GpuImage, sigma: f32) -> GpuImage {
        let sigma = sigma.clamp(0.1, 500.0);
        let (w, h) = (src.w as u32, src.h as u32);
        let mut a = self.floats(src.w, src.h);
        let mut b = self.floats(src.w, src.h);
        let mut enc = self.device.create_command_encoder(&Default::default());
        let p0 = self.params(w, h, 0, true);
        self.pass(
            &mut enc,
            &self.pipes.to_float,
            (w, h),
            &[(0, &p0), (3, &a), (4, &src.buf)],
        );
        if sigma <= 6.0 {
            let r = (3.0 * sigma).ceil() as i32;
            let k: Vec<f32> = (-r..=r)
                .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
                .collect();
            let sum: f32 = k.iter().sum();
            let bytes: Vec<u8> = k.iter().flat_map(|v| (v / sum).to_le_bytes()).collect();
            let kernel = self.small(wgpu::BufferUsages::STORAGE, &bytes);
            for horizontal in [true, false] {
                let p = self.params(w, h, r, horizontal);
                self.pass(
                    &mut enc,
                    &self.pipes.kernel,
                    (w, h),
                    &[(0, &p), (1, &kernel), (2, &a), (3, &b)],
                );
                std::mem::swap(&mut a, &mut b);
            }
        } else {
            // Three boxes whose variances add up to sigma squared.
            let n = 3.0f32;
            let wl = ((12.0 * sigma * sigma / n + 1.0).sqrt()).floor() as i64;
            let wl = if wl % 2 == 0 { wl - 1 } else { wl };
            let wu = wl + 2;
            let m = ((12.0 * sigma * sigma - n * (wl * wl) as f32 - 4.0 * n * wl as f32 - 3.0 * n)
                / (-4.0 * wl as f32 - 4.0))
                .round() as i64;
            for i in 0..3 {
                let width = if i < m { wl } else { wu };
                let r = ((width - 1) / 2).max(0) as i32;
                for horizontal in [true, false] {
                    let p = self.params(w, h, r, horizontal);
                    self.pass(
                        &mut enc,
                        &self.pipes.boxes,
                        (w, h),
                        &[(0, &p), (2, &a), (3, &b)],
                    );
                    std::mem::swap(&mut a, &mut b);
                }
            }
        }
        let out = self.empty(src.w, src.h);
        self.pass(
            &mut enc,
            &self.pipes.to_packed,
            (w, h),
            &[(0, &p0), (2, &a), (4, &out.buf)],
        );
        self.queue.submit([enc.finish()]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Rect;

    fn photo(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for y in 0..h {
            for x in 0..w {
                let n = ((x * 7 + y * 13) % 17) as f32 - 8.0;
                img.px[y * w + x] = [
                    (60.0 + 120.0 * x as f32 / w as f32 + n).clamp(0.0, 255.0) as u8,
                    (90.0 + 90.0 * y as f32 / h as f32 + n).clamp(0.0, 255.0) as u8,
                    if (x / 9 + y / 9) % 2 == 0 { 200 } else { 40 },
                ];
            }
        }
        img
    }

    /// A picture goes up and comes back as it was.
    #[test]
    fn a_picture_survives_the_round_trip() {
        let Some(gpu) = Compute::headless() else {
            eprintln!("no graphics card that computes: skipped");
            return;
        };
        let img = photo(70, 45);
        assert_eq!(gpu.download(&gpu.upload(&img)), img);
    }

    /// The card's blur agrees with the processor's within a level or two,
    /// at small and large radii and on a picture that is not a multiple of
    /// the workgroup size.
    #[test]
    fn the_cards_blur_agrees_with_the_processors() {
        let Some(gpu) = Compute::headless() else {
            eprintln!("no graphics card that computes: skipped");
            return;
        };
        let img = photo(131, 77);
        let rect = Rect {
            x: 0,
            y: 0,
            w: img.w,
            h: img.h,
        };
        for sigma in [1.5f32, 4.0, 9.0, 20.0] {
            let cpu = crate::ops::filters::gaussian_blur(&img, rect, sigma);
            let on_card = gpu.download(&gpu.gaussian_blur(&gpu.upload(&img), sigma));
            let worst = cpu
                .px
                .iter()
                .zip(&on_card.px)
                .flat_map(|(a, b)| (0..3).map(move |k| (a[k] as i32 - b[k] as i32).abs()))
                .max()
                .unwrap();
            assert!(worst <= 3, "sigma {sigma}: worst difference {worst}");
        }
    }
}
