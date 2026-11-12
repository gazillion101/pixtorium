//! Holds graphics memory, to try the memory manager on a computer with a big
//! card as if it were a small one: `cargo run --release --example hold_vram -- 16`
//! holds 16 GiB until it is stopped (Ctrl+C).
use eframe::egui_wgpu::wgpu;

fn main() {
    let gib: u64 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(8);
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .expect("an adapter");
    let mut limits = wgpu::Limits::default();
    limits.max_buffer_size = adapter.limits().max_buffer_size;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: limits,
        ..Default::default()
    }))
    .expect("a device");
    let mut held = Vec::new();
    for i in 0..gib {
        let b = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ballast"),
            size: 1 << 30,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Touch it, so the memory is really taken.
        let chunk = vec![1u8; 1 << 20];
        for off in (0..(1u64 << 30)).step_by(1 << 26) {
            queue.write_buffer(&b, off, &chunk);
        }
        held.push(b);
        queue.submit([]);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        println!("held {} GiB", i + 1);
    }
    println!("holding {gib} GiB; Ctrl+C to release");
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}
