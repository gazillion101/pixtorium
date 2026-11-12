//! The picture kept on the graphics card (UX-319): a picture uploaded once,
//! operations run on it as compute shaders without it coming back to the
//! processor, and read back only when a result is wanted as pixels. Where
//! there is no card that can compute, nothing here is made and the
//! processor does the work as before.

use crate::core::Image;
use eframe::egui_wgpu::wgpu;
use std::sync::{Arc, Mutex};

/// Points of the table of colors along each channel: the values 0, 5, 10 ..
/// 255.
pub const LATTICE: usize = 52;
const LATTICE_STEP: u8 = 5;

/// The colors of the table, as a picture to run an operation on: every
/// color whose channels are multiples of 5, red changing fastest, then
/// green, then blue, as [`Compute::set_colors`] reads the result back.
pub fn lattice() -> Image {
    let mut img = Image::new(LATTICE * LATTICE, LATTICE, [0; 3]);
    for z in 0..LATTICE {
        for y in 0..LATTICE {
            for x in 0..LATTICE {
                img.px[(z * LATTICE + y) * LATTICE + x] = [
                    x as u8 * LATTICE_STEP,
                    y as u8 * LATTICE_STEP,
                    z as u8 * LATTICE_STEP,
                ];
            }
        }
    }
    img
}

/// The compute side of a graphics device.
pub struct Compute {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipes: Pipes,
    /// The table of colors [`Compute::apply_lut`] looks up.
    lut: wgpu::Texture,
    lut_view: wgpu::TextureView,
    lut_sampler: wgpu::Sampler,
    /// The largest picture (in bytes of pixels) a buffer can hold here.
    max_bytes: u64,
    /// What the device last complained of, when it did: the card is not to
    /// be trusted after that.
    trouble: Arc<Mutex<Option<String>>>,
}

struct Pipes {
    to_float: wgpu::ComputePipeline,
    to_packed: wgpu::ComputePipeline,
    to_texture: wgpu::ComputePipeline,
    apply_lut: wgpu::ComputePipeline,
    blend: wgpu::ComputePipeline,
    unsharp: wgpu::ComputePipeline,
    along: wgpu::ComputePipeline,
    glow_source: wgpu::ComputePipeline,
    glow_screen: wgpu::ComputePipeline,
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

/// A selection's coverage on the card: a byte for each pixel.
pub struct GpuMask {
    buf: wgpu::Buffer,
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
@group(0) @binding(6) var<storage, read_write> packed_dst: array<u32>;
@group(0) @binding(7) var lut: texture_3d<f32>;
@group(0) @binding(8) var lut_sampler: sampler;
@group(0) @binding(9) var<storage, read_write> mask: array<u32>;
struct Q { a: f32, b: f32, c: f32, d: f32 };
@group(0) @binding(10) var<uniform> q: Q;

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

// Every pixel's color looked up in a 3D table of colors (interpolated
// between its entries): any operation that changes each color alone.
@compute @workgroup_size(16, 16)
fn apply_lut(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    let i = id.y * p.w + id.x;
    let v = unpack(packed[i]).xyz;
    let size = f32(textureDimensions(lut).x);
    let uvw = (v / 5.0 + vec3<f32>(0.5)) / size;
    let c = textureSampleLevel(lut, lut_sampler, uvw, 0.0).xyz;
    let o = vec3<u32>(clamp(round(c * 255.0), vec3<f32>(0.0), vec3<f32>(255.0)));
    packed_dst[i] = o.x | (o.y << 8u) | (o.z << 16u) | (255u << 24u);
}

// A result put over the original as the processor does it, in whole
// numbers: first at an opacity (r, in percent), then through a mask (a
// byte a pixel) when `horizontal` is 1.
@compute @workgroup_size(16, 16)
fn blend(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    let i = id.y * p.w + id.x;
    let a = vec3<u32>(unpack(packed[i]).xyz);
    let s = vec3<u32>(unpack(packed_dst[i]).xyz);
    let op = u32(p.r);
    let mixed = (a * (100u - op) + s * op + vec3<u32>(50u)) / 100u;
    var m = 255u;
    if (p.horizontal == 1u) {
        m = (mask[i >> 2u] >> ((i & 3u) * 8u)) & 255u;
    }
    var o = mixed;
    if (m == 0u) {
        o = a;
    } else if (m < 255u) {
        o = (a * (255u - m) + mixed * m + vec3<u32>(127u)) / 255u;
    }
    packed_dst[i] = o.x | (o.y << 8u) | (o.z << 16u) | (255u << 24u);
}

// Sharpening against a blurred copy, as the processor does it: the picture
// (binding 4) and its blur (binding 6, replaced by the result). The gain is
// the uniform's `r` as the bits of a float, the threshold its `horizontal`.
@compute @workgroup_size(16, 16)
fn unsharp(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    let i = id.y * p.w + id.x;
    let gain = bitcast<f32>(u32(p.r));
    let v = unpack(packed[i]).xyz;
    let d = v - unpack(packed_dst[i]).xyz;
    let light = 0.299 * d.x + 0.587 * d.y + 0.114 * d.z;
    if (abs(light) < f32(p.horizontal)) {
        packed_dst[i] = packed[i];
        return;
    }
    let o = vec3<u32>(clamp(round(v + gain * d), vec3<f32>(0.0), vec3<f32>(255.0)));
    packed_dst[i] = o.x | (o.y << 8u) | (o.z << 16u) | (255u << 24u);
}

// The picture's planes (binding 2) read between pixels, bilinear, the
// edge repeated.
fn between(x: f32, y: f32) -> vec4<f32> {
    let cx = clamp(x, 0.0, f32(p.w - 1u));
    let cy = clamp(y, 0.0, f32(p.h - 1u));
    let x0 = u32(floor(cx));
    let y0 = u32(floor(cy));
    let x1 = min(x0 + 1u, p.w - 1u);
    let y1 = min(y0 + 1u, p.h - 1u);
    let fx = cx - f32(x0);
    let fy = cy - f32(y0);
    let p00 = src[y0 * p.w + x0];
    let p10 = src[y0 * p.w + x1];
    let p01 = src[y1 * p.w + x0];
    let p11 = src[y1 * p.w + x1];
    let top = p00 + (p10 - p00) * fx;
    let bottom = p01 + (p11 - p01) * fx;
    return top + (bottom - top) * fy;
}

// A line of `r` samples spaced `q.a` apart along the direction (`q.b`,
// `q.c`), averaged: one pass of a motion blur.
@compute @workgroup_size(16, 16)
fn along(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    let half = f32(p.r - 1) / 2.0;
    var acc = vec4<f32>(0.0);
    for (var i = 0; i < p.r; i = i + 1) {
        let o = (f32(i) - half) * q.a;
        acc = acc + between(f32(id.x) + o * q.b, f32(id.y) + o * q.c);
    }
    dst[id.y * p.w + id.x] = acc / f32(p.r);
}

fn to_linear(v: f32) -> f32 {
    if (v <= 0.04045) {
        return v / 12.92;
    }
    return pow((v + 0.055) / 1.055, 2.4);
}

fn to_encoded(v: f32) -> f32 {
    if (v <= 0.0031308) {
        return v * 12.92;
    }
    return 1.055 * pow(v, 1.0 / 2.4) - 0.055;
}

// The light a glow is made of: each pixel's linear light, as much of it as
// is bright (`q.a`: the threshold, as the encoded lightness where it
// starts); with `p.r` 1, the lightness alone.
@compute @workgroup_size(16, 16)
fn glow_source(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    let i = id.y * p.w + id.x;
    let v = unpack(packed[i]).xyz / 255.0;
    let lin = vec3<f32>(to_linear(v.x), to_linear(v.y), to_linear(v.z));
    let y = 0.2126 * lin.x + 0.7152 * lin.y + 0.0722 * lin.z;
    let l = to_encoded(clamp(y, 0.0, 1.0));
    let x = clamp((l - q.a) / (1.0 - q.a), 0.0, 1.0);
    let m = x * x * (3.0 - 2.0 * x);
    if (p.r == 1) {
        dst[i] = vec4<f32>(vec3<f32>(y * m), 0.0);
    } else {
        dst[i] = vec4<f32>(lin * m, 0.0);
    }
}

// The picture with its blurred glow screened over it, in linear light:
// light only adds and never passes white. `q.a` is the amount; with `p.r` 1
// the glow is one color, the tint (in `kern`, as linear light).
@compute @workgroup_size(16, 16)
fn glow_screen(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.w || id.y >= p.h) { return; }
    let i = id.y * p.w + id.x;
    let v = unpack(packed[i]).xyz / 255.0;
    let lin = vec3<f32>(to_linear(v.x), to_linear(v.y), to_linear(v.z));
    var glow = src[i].xyz;
    if (p.r == 1) {
        glow = vec3<f32>(src[i].x * kern[0], src[i].x * kern[1], src[i].x * kern[2]);
    }
    let g = min(glow * q.a, vec3<f32>(1.0));
    let o = clamp(lin + g - lin * g, vec3<f32>(0.0), vec3<f32>(1.0));
    let e = vec3<f32>(to_encoded(o.x), to_encoded(o.y), to_encoded(o.z)) * 255.0 + vec3<f32>(0.5);
    let c = vec3<u32>(e);
    packed_dst[i] = c.x | (c.y << 8u) | (c.z << 16u) | (255u << 24u);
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
            apply_lut: pipe("apply_lut"),
            blend: pipe("blend"),
            unsharp: pipe("unsharp"),
            along: pipe("along"),
            glow_source: pipe("glow_source"),
            glow_screen: pipe("glow_screen"),
            kernel: pipe("kernel_pass"),
            boxes: pipe("box_pass"),
        };
        let lut = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("color table"),
            size: wgpu::Extent3d {
                width: LATTICE as u32,
                height: LATTICE as u32,
                depth_or_array_layers: LATTICE as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let lut_view = lut.create_view(&Default::default());
        let lut_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // An error from the card must not end the program: it is noted, and
        // the card is not used again.
        let trouble = Arc::new(Mutex::new(None));
        let noted = trouble.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            if let Ok(mut t) = noted.lock() {
                t.get_or_insert(e.to_string());
            }
        }));
        Some(Compute {
            device,
            queue,
            pipes,
            lut,
            lut_view,
            lut_sampler,
            max_bytes,
            trouble,
        })
    }

    /// A device of its own, for tests and tools: `None` without a card that
    /// computes.
    #[cfg(not(target_arch = "wasm32"))]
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

    /// Sets the table of colors to what an operation made of [`lattice`].
    pub fn set_colors(&self, made: &Image) {
        debug_assert_eq!(made.px.len(), LATTICE * LATTICE * LATTICE);
        let data = words(made);
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.lut,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some((LATTICE * 4) as u32),
                rows_per_image: Some(LATTICE as u32),
            },
            wgpu::Extent3d {
                width: LATTICE as u32,
                height: LATTICE as u32,
                depth_or_array_layers: LATTICE as u32,
            },
        );
    }

    /// Unsharp mask: the picture plus `gain` times its difference from a
    /// blur of `sigma` pixels, where the lightness differs by at least
    /// `threshold` levels.
    pub fn unsharp_mask(&self, src: &GpuImage, gain: f32, sigma: f32, threshold: u8) -> GpuImage {
        let blurred = self.gaussian_blur(src, sigma);
        let (w, h) = (src.w as u32, src.h as u32);
        let p = self.raw_params(w, h, gain.to_bits(), threshold as u32);
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.pass(
            &mut enc,
            &self.pipes.unsharp,
            (w, h),
            &[(0, &p), (4, &src.buf), (6, &blurred.buf)],
        );
        self.queue.submit([enc.finish()]);
        blurred
    }

    /// Motion blur: each pixel becomes the average along `distance` pixels
    /// at `angle` degrees counter-clockwise from horizontal, in the two
    /// passes the processor makes (a box of samples, then a comb of boxes).
    pub fn motion_blur(&self, src: &GpuImage, angle: f32, distance: u32) -> GpuImage {
        if distance <= 1 {
            return self.copy(src);
        }
        let d = distance as f32;
        let a = (d.sqrt().round() as usize).max(1);
        let m = (d / a as f32).ceil() as usize;
        let t = d / (a * m) as f32;
        let (s, c) = angle.to_radians().sin_cos();
        let (w, h) = (src.w as u32, src.h as u32);
        let mut from = self.floats(src.w, src.h);
        let mut to = self.floats(src.w, src.h);
        let mut enc = self.device.create_command_encoder(&Default::default());
        let p0 = self.params(w, h, 0, true);
        self.pass(
            &mut enc,
            &self.pipes.to_float,
            (w, h),
            &[(0, &p0), (3, &from), (4, &src.buf)],
        );
        for (n, step) in [(a, t), (m, a as f32 * t)] {
            if n <= 1 {
                continue;
            }
            let p = self.params(w, h, n as i32, true);
            let bytes: Vec<u8> = [step, c, -s, 0.0f32]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            let q = self.filled(wgpu::BufferUsages::UNIFORM, &bytes);
            self.pass(
                &mut enc,
                &self.pipes.along,
                (w, h),
                &[(0, &p), (2, &from), (3, &to), (10, &q)],
            );
            std::mem::swap(&mut from, &mut to);
        }
        let out = self.empty(src.w, src.h);
        self.pass(
            &mut enc,
            &self.pipes.to_packed,
            (w, h),
            &[(0, &p0), (2, &from), (4, &out.buf)],
        );
        self.queue.submit([enc.finish()]);
        out
    }

    /// Glow (and halation, with a `tint`): the bright parts of the picture
    /// bled into the dark, in linear light, as the processor does it:
    /// `amount` and `threshold` in percent, `spread` in percent of the
    /// picture's short side.
    pub fn glow(
        &self,
        src: &GpuImage,
        (amount, spread, threshold): (f32, f32, f32),
        tint: Option<[f32; 3]>,
    ) -> GpuImage {
        if amount <= 0.0 {
            return self.copy(src);
        }
        let (w, h) = (src.w as u32, src.h as u32);
        let short = src.w.min(src.h) as f32;
        let r = (spread / 100.0 * short * 0.08 / 3.0).round().max(1.0) as i32;
        let t = (threshold / 100.0).clamp(0.0, 0.99);
        let tinted = tint.is_some() as i32;
        let floats = |v: [f32; 4]| {
            let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
            self.filled(wgpu::BufferUsages::UNIFORM, &bytes)
        };
        let mut from = self.floats(src.w, src.h);
        let mut to = self.floats(src.w, src.h);
        let mut enc = self.device.create_command_encoder(&Default::default());
        let p = self.params(w, h, tinted, true);
        let q = floats([t, 0.0, 0.0, 0.0]);
        self.pass(
            &mut enc,
            &self.pipes.glow_source,
            (w, h),
            &[(0, &p), (3, &from), (4, &src.buf), (10, &q)],
        );
        for _ in 0..3 {
            for horizontal in [true, false] {
                let pb = self.params(w, h, r, horizontal);
                self.pass(
                    &mut enc,
                    &self.pipes.boxes,
                    (w, h),
                    &[(0, &pb), (2, &from), (3, &to)],
                );
                std::mem::swap(&mut from, &mut to);
            }
        }
        let out = self.empty(src.w, src.h);
        let t3 = tint.unwrap_or([0.0; 3]);
        let tint_buf = self.filled(
            wgpu::BufferUsages::STORAGE,
            &t3.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>(),
        );
        let q2 = floats([amount / 100.0, 0.0, 0.0, 0.0]);
        self.pass(
            &mut enc,
            &self.pipes.glow_screen,
            (w, h),
            &[
                (0, &p),
                (1, &tint_buf),
                (2, &from),
                (4, &src.buf),
                (6, &out.buf),
                (10, &q2),
            ],
        );
        self.queue.submit([enc.finish()]);
        out
    }

    /// A copy of a picture.
    fn copy(&self, src: &GpuImage) -> GpuImage {
        let out = self.empty(src.w, src.h);
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&src.buf, 0, &out.buf, 0, (src.w * src.h * 4) as u64);
        self.queue.submit([enc.finish()]);
        out
    }

    /// Puts a selection's coverage on the card.
    pub fn upload_mask(&self, mask: &crate::core::Mask) -> GpuMask {
        let mut bytes = mask.data.clone();
        bytes.resize(bytes.len().div_ceil(4) * 4, 0);
        let buf = self.filled(wgpu::BufferUsages::STORAGE, &bytes);
        GpuMask { buf }
    }

    /// Puts `processed` over `original` as the processor does: at `opacity`
    /// percent (Normal blend), then through `mask` where there is one. The
    /// result is made in place in `processed`.
    pub fn blend(
        &self,
        original: &GpuImage,
        processed: &GpuImage,
        opacity: u32,
        mask: Option<&GpuMask>,
    ) {
        let (w, h) = (original.w as u32, original.h as u32);
        let p = self.params(w, h, opacity.min(100) as i32, mask.is_some());
        let none;
        let mask_buf = match mask {
            Some(m) => &m.buf,
            None => {
                none = self.small(wgpu::BufferUsages::STORAGE, &[]);
                &none
            }
        };
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.pass(
            &mut enc,
            &self.pipes.blend,
            (w, h),
            &[
                (0, &p),
                (4, &original.buf),
                (6, &processed.buf),
                (9, mask_buf),
            ],
        );
        self.queue.submit([enc.finish()]);
    }

    /// The picture with every color replaced by the table's.
    pub fn apply_colors(&self, src: &GpuImage) -> GpuImage {
        let out = self.empty(src.w, src.h);
        let (w, h) = (src.w as u32, src.h as u32);
        let p = self.params(w, h, 0, true);
        let mut enc = self.device.create_command_encoder(&Default::default());
        let entries = [
            wgpu::BindGroupEntry {
                binding: 0,
                resource: p.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: src.buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: out.buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(&self.lut_view),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: wgpu::BindingResource::Sampler(&self.lut_sampler),
            },
        ];
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipes.apply_lut.get_bind_group_layout(0),
            entries: &entries,
        });
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipes.apply_lut);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(w.div_ceil(16), h.div_ceil(16), 1);
        }
        self.queue.submit([enc.finish()]);
        out
    }

    /// Waits until everything sent to the card is done (not on the web).
    #[cfg(not(target_arch = "wasm32"))]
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
        let buf = self.filled(
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            &words(img),
        );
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
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        GpuImage { w, h, buf }
    }

    /// Brings a picture back as pixels (waits for the card, so not on the
    /// web, where nothing may wait).
    #[cfg(not(target_arch = "wasm32"))]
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

    /// What the card complained of, if it did (once).
    pub fn trouble(&self) -> Option<String> {
        self.trouble.lock().ok().and_then(|t| t.clone())
    }

    /// A buffer holding `bytes`. Written after it is made, not as it is made
    /// (the browser refuses large buffers made full).
    fn filled(&self, usage: wgpu::BufferUsages, bytes: &[u8]) -> wgpu::Buffer {
        let size = (bytes.len().max(4)).div_ceil(4) * 4;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: size as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if bytes.len().is_multiple_of(4) && !bytes.is_empty() {
            self.queue.write_buffer(&buf, 0, bytes);
        } else {
            let mut padded = bytes.to_vec();
            padded.resize(size, 0);
            self.queue.write_buffer(&buf, 0, &padded);
        }
        buf
    }

    fn small(&self, usage: wgpu::BufferUsages, bytes: &[u8]) -> wgpu::Buffer {
        self.filled(usage, bytes)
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
        self.raw_params(w, h, r as u32, horizontal as u32)
    }

    fn raw_params(&self, w: u32, h: u32, r: u32, horizontal: u32) -> wgpu::Buffer {
        let v: Vec<u8> = [w, h, r, horizontal]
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::core::Rect;

    /// One test at a time creates and uses the graphics device: made at once
    /// by many test threads the driver sometimes jumped to a null function
    /// (a SIGSEGV in one run of three, 2026-11-11); one at a time it does not.
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        static ONE: Mutex<()> = Mutex::new(());
        ONE.lock().unwrap_or_else(|e| e.into_inner())
    }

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
        let _serial = serial();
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
        let _serial = serial();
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

    /// The table of colors, made by an operation on the lattice, does to a
    /// picture what the operation does, within a level or two nearly
    /// everywhere.
    #[test]
    fn the_table_of_colors_does_what_the_operation_does() {
        use crate::engine::catalog::{self, Images};
        let _serial = serial();
        let Some(gpu) = Compute::headless() else {
            eprintln!("no graphics card that computes: skipped");
            return;
        };
        let img = crate::formats::load_bytes(
            include_bytes!("../../assets/sample.jpg"),
            Some(crate::formats::Format::Jpeg),
        )
        .unwrap();
        let on_card = gpu.upload(&img);
        for (name, params) in [
            ("invert", serde_json::json!({})),
            (
                "brightness_contrast",
                serde_json::json!({"contrast": 30, "brightness": -10, "saturation": 20}),
            ),
            (
                "hue_saturation",
                serde_json::json!({"hue_shift": 40, "saturation": 35}),
            ),
            (
                "vibrance",
                serde_json::json!({"vibrance": 60, "saturation": 10}),
            ),
            (
                "levels",
                serde_json::json!({"in_black": 20, "in_white": 220, "gamma": 1.4}),
            ),
        ] {
            let op = catalog::find(name).unwrap();
            let params = params.as_object().unwrap().clone();
            let made = catalog::run(op, &params, &lattice(), None, &Images::new()).unwrap();
            gpu.set_colors(&made);
            let card = gpu.download(&gpu.apply_colors(&on_card));
            let cpu = catalog::run(op, &params, &img, None, &Images::new()).unwrap();
            let mut diffs: Vec<i32> = cpu
                .px
                .iter()
                .zip(&card.px)
                .flat_map(|(a, b)| (0..3).map(move |k| (a[k] as i32 - b[k] as i32).abs()))
                .collect();
            diffs.sort_unstable();
            let mean = diffs.iter().sum::<i32>() as f32 / diffs.len() as f32;
            let p99 = diffs[diffs.len() * 99 / 100];
            assert!(mean < 0.8 && p99 <= 4, "{name}: mean {mean}, 99th {p99}");
        }
    }

    /// Opacity and a selection's coverage put a result over the picture
    /// exactly as the processor's do, in whole numbers.
    #[test]
    fn blending_is_exactly_the_processors() {
        use crate::core::Mask;
        use crate::engine::blend::Mix;
        let _serial = serial();
        let Some(gpu) = Compute::headless() else {
            eprintln!("no graphics card that computes: skipped");
            return;
        };
        let (w, h) = (53, 31);
        let (a, b) = (photo(w, h), {
            let mut b = photo(w, h);
            for (i, p) in b.px.iter_mut().enumerate() {
                *p = [255 - p[0], p[1] / 2 + (i % 7) as u8, p[2] ^ 0x55];
            }
            b
        });
        let mut mask = Mask {
            w,
            h,
            data: vec![0; w * h],
        };
        for (i, v) in mask.data.iter_mut().enumerate() {
            *v = match i % 5 {
                0 => 0,
                1 => 255,
                _ => (i * 37 % 256) as u8,
            };
        }
        for opacity in [100u32, 63, 1] {
            for masked in [false, true] {
                let mut expect = Mix {
                    mode: crate::engine::blend::BlendMode::Normal,
                    opacity: opacity as u8,
                }
                .apply(&a, b.clone());
                let mut full = a.clone();
                if masked {
                    crate::core::blend_through_mask(&mut full, &expect, &mask);
                    expect = full;
                }
                let (ga, gb) = (gpu.upload(&a), gpu.upload(&b));
                let gm = gpu.upload_mask(&mask);
                gpu.blend(&ga, &gb, opacity, masked.then_some(&gm));
                assert_eq!(
                    gpu.download(&gb),
                    expect,
                    "opacity {opacity}, masked {masked}"
                );
            }
        }
    }

    /// The card's unsharp mask agrees with the processor's to a level.
    #[test]
    fn the_cards_unsharp_mask_agrees_with_the_processors() {
        let _serial = serial();
        let Some(gpu) = Compute::headless() else {
            eprintln!("no graphics card that computes: skipped");
            return;
        };
        let img = crate::formats::load_bytes(
            include_bytes!("../../assets/sample.jpg"),
            Some(crate::formats::Format::Jpeg),
        )
        .unwrap();
        let on_card = gpu.upload(&img);
        for (gain, sigma, threshold) in [(0.8f32, 1.0f32, 0u8), (2.0, 2.5, 6), (1.5, 8.0, 0)] {
            let cpu = crate::ops::fx::enhance_a::unsharp_gaussian(
                &img,
                img.rect(),
                gain,
                sigma,
                threshold,
            );
            let card = gpu.download(&gpu.unsharp_mask(&on_card, gain, sigma, threshold));
            let mut diffs: Vec<i32> = cpu
                .px
                .iter()
                .zip(&card.px)
                .flat_map(|(a, b)| (0..3).map(move |k| (a[k] as i32 - b[k] as i32).abs()))
                .collect();
            diffs.sort_unstable();
            let p999 = diffs[diffs.len() * 999 / 1000];
            assert!(p999 <= 2, "gain {gain} sigma {sigma}: 99.9th {p999}");
        }
    }

    /// The card's motion blur agrees with the processor's within a level,
    /// at several angles and lengths.
    #[test]
    fn the_cards_motion_blur_agrees_with_the_processors() {
        let _serial = serial();
        let Some(gpu) = Compute::headless() else {
            eprintln!("no graphics card that computes: skipped");
            return;
        };
        let img = photo(141, 97);
        let on_card = gpu.upload(&img);
        for (angle, distance) in [
            (0.0f32, 12u32),
            (35.0, 30),
            (-60.0, 7),
            (90.0, 55),
            (0.0, 1),
        ] {
            let cpu = crate::ops::filters::motion_blur(&img, img.rect(), angle, distance);
            let card = gpu.download(&gpu.motion_blur(&on_card, angle, distance));
            let worst = cpu
                .px
                .iter()
                .zip(&card.px)
                .flat_map(|(a, b)| (0..3).map(move |k| (a[k] as i32 - b[k] as i32).abs()))
                .max()
                .unwrap();
            assert!(worst <= 1, "angle {angle}, distance {distance}: {worst}");
        }
    }

    /// The card's glow and halation agree with the processor's within a
    /// level or two.
    #[test]
    fn the_cards_glow_agrees_with_the_processors() {
        use crate::ops::develop::film::{Bloom, bloom};
        let _serial = serial();
        let Some(gpu) = Compute::headless() else {
            eprintln!("no graphics card that computes: skipped");
            return;
        };
        let img = crate::formats::load_bytes(
            include_bytes!("../../assets/sample.jpg"),
            Some(crate::formats::Format::Jpeg),
        )
        .unwrap();
        let on_card = gpu.upload(&img);
        let lin = crate::ops::develop::color::srgb_to_linear;
        for (amount, spread, threshold, tint) in [
            (60.0f32, 30.0f32, 50.0f32, None),
            (100.0, 60.0, 20.0, None),
            (80.0, 40.0, 40.0, Some([255u8, 140, 60])),
        ] {
            let cpu = bloom(
                &img,
                img.rect(),
                &Bloom {
                    amount,
                    spread,
                    threshold,
                    tint,
                },
            );
            let linear_tint = tint.map(|c| c.map(|v| lin(v as f32 / 255.0)));
            let card = gpu.download(&gpu.glow(&on_card, (amount, spread, threshold), linear_tint));
            let mut diffs: Vec<i32> = cpu
                .px
                .iter()
                .zip(&card.px)
                .flat_map(|(a, b)| (0..3).map(move |k| (a[k] as i32 - b[k] as i32).abs()))
                .collect();
            diffs.sort_unstable();
            let p999 = diffs[diffs.len() * 999 / 1000];
            assert!(p999 <= 2, "amount {amount}, tint {tint:?}: 99.9th {p999}");
        }
    }
}
