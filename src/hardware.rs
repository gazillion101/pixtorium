//! OD-1 (docs/design/on-device-resources.md, phase A): what this computer
//! can run. The compute devices (a card, or an Apple chip's shared memory)
//! are read from the model server's own device listing, which ships with
//! the app and sees CUDA, Vulkan and Metal alike; the memory is the
//! system's. A tier says what a computer of that size runs by default:
//! onboarding (phase B) and the resource manager (phase C) both start from
//! it. Pure parts (the parsing, the tiers, the override) are tested without
//! any hardware.

/// What drives a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cuda,
    Vulkan,
    Metal,
    Other,
}

impl Kind {
    fn from_id(id: &str) -> Kind {
        let id = id.to_ascii_lowercase();
        if id.starts_with("cuda") {
            Kind::Cuda
        } else if id.starts_with("vulkan") {
            Kind::Vulkan
        } else if id.starts_with("metal") {
            Kind::Metal
        } else {
            Kind::Other
        }
    }

    fn from_word(w: &str) -> Kind {
        Kind::from_id(w)
    }
}

/// A compute device: memory in MiB.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub kind: Kind,
    pub name: String,
    pub total_mib: u64,
    pub free_mib: u64,
}

/// The computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hardware {
    /// System memory in MiB, total and free (None: not readable).
    pub ram_total_mib: Option<u64>,
    pub ram_free_mib: Option<u64>,
    pub cores: usize,
    /// Real compute devices only (the processor is not one).
    pub devices: Vec<Device>,
    /// Whether the devices have been read. While the model server has not
    /// answered yet this is false and `devices` is empty: that is not the
    /// same as a computer with no card, and nothing is decided from it.
    pub devices_known: bool,
}

/// What a computer of this size runs (the table of the design document).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// A card of 12 GB or more (or an Apple chip with 24 GB and up).
    A,
    /// 6 to 11 GB: an 8 GB gaming card, an Apple chip with 16 GB.
    B,
    /// 3 to 5 GB: a small card, an Apple chip with 8 GB.
    C,
    /// No usable card, or under 3 GB.
    D,
}

pub const TIER_A_MIB: u64 = 12 * 1024;
pub const TIER_B_MIB: u64 = 6 * 1024;
pub const TIER_C_MIB: u64 = 3 * 1024;

/// What the models take of a device's memory, in MiB, as measured (design
/// documents `assistant-small-model.md` sections 5.7, 13, 14 and
/// `on-device-resources.md`): the assistant resident with its 16k context
/// (5.7 GB measured, weights about 3 GB); the picture generator at a
/// 512-pixel picture and at 1024 pixels when it is given the whole card. The
/// ONNX models and the canvas are measured in phase C.
pub const ASSISTANT_MIB: u64 = 5_800;
pub const GENERATOR_512_MIB: u64 = 3_300;
pub const GENERATOR_1024_MIB: u64 = 4_000;

impl Tier {
    pub fn letter(self) -> &'static str {
        match self {
            Tier::A => "A",
            Tier::B => "B",
            Tier::C => "C",
            Tier::D => "D",
        }
    }
}

impl Hardware {
    /// The device with the most memory.
    pub fn best(&self) -> Option<&Device> {
        self.devices.iter().max_by_key(|d| d.total_mib)
    }

    /// Whether the assistant and the picture generator can both stay loaded
    /// (a 1024-pixel picture) on the best device: else one is unloaded while
    /// the other works (phase C's manager).
    pub fn holds_assistant_and_generator(&self) -> bool {
        self.best()
            .is_some_and(|d| d.total_mib >= ASSISTANT_MIB + GENERATOR_1024_MIB)
    }

    pub fn tier(&self) -> Tier {
        match self.best().map(|d| d.total_mib) {
            Some(m) if m >= TIER_A_MIB => Tier::A,
            Some(m) if m >= TIER_B_MIB => Tier::B,
            Some(m) if m >= TIER_C_MIB => Tier::C,
            _ => Tier::D,
        }
    }
}

/// What the setup step offers for a computer of this tier (OM-26): which
/// parts are ticked to begin with. The assistant is not ticked where it
/// would answer in minutes (no card): the person can still tick it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offer {
    pub assistant: bool,
    pub finding: bool,
    /// The picture model (about 5 GB): ticked where it runs well.
    pub pictures: bool,
}

impl Tier {
    pub fn default_offer(self) -> Offer {
        Offer {
            assistant: self != Tier::D,
            finding: true,
            pictures: matches!(self, Tier::A | Tier::B),
        }
    }
}

/// The downloads of the parts ticked, in GB (the assistant's, and what of
/// the finding models is left, in MB) and whether the disk can hold them
/// with a tenth to spare. `free` None (not readable): enough.
pub fn fits_on_disk(need_gb: f32, free_bytes: Option<u64>) -> bool {
    free_bytes.is_none_or(|f| f as f64 >= need_gb as f64 * 1.1 * 1e9)
}

/// The devices in the model server's `--list-devices` text:
/// `  Vulkan0: NVIDIA GeForce RTX 4090 (24810 MiB, 21847 MiB free)`.
/// Lines that are not a device are ignored; a device listed twice (one card
/// seen by two back ends) is kept once, by name and size, preferring the
/// first.
pub fn parse_devices(text: &str) -> Vec<Device> {
    let mut out: Vec<Device> = Vec::new();
    for line in text.lines() {
        let Some((id, rest)) = line.trim().split_once(": ") else {
            continue;
        };
        let Some((name, mem)) = rest.rsplit_once(" (") else {
            continue;
        };
        let nums: Vec<u64> = mem
            .trim_end_matches(')')
            .split(',')
            .filter_map(|p| p.split_whitespace().next()?.parse().ok())
            .collect();
        let [total, free] = nums[..] else {
            continue;
        };
        if id.contains(' ') || total == 0 {
            continue;
        }
        let d = Device {
            kind: Kind::from_id(id),
            name: name.trim().to_string(),
            total_mib: total,
            free_mib: free.min(total),
        };
        if !out
            .iter()
            .any(|o| o.name == d.name && o.total_mib == d.total_mib)
        {
            out.push(d);
        }
    }
    out
}

/// `PIXTORIUM_HARDWARE`, for tests and to try a tier on any machine:
/// `ram=16384/12000;cores=8;cuda:RTX 3060:8192:7000;metal:Apple M2:5461:5000`
/// (memory in MiB: total, then free; devices as kind:name:total:free).
/// `devices=unread` is a computer whose devices have not been read yet.
pub fn parse_override(text: &str) -> Option<Hardware> {
    let mut h = Hardware {
        ram_total_mib: None,
        ram_free_mib: None,
        cores: 4,
        devices: Vec::new(),
        devices_known: true,
    };
    for part in text.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        if let Some(v) = part.strip_prefix("ram=") {
            let (t, f) = v.split_once('/').unwrap_or((v, v));
            h.ram_total_mib = Some(t.trim().parse().ok()?);
            h.ram_free_mib = Some(f.trim().parse().ok()?);
        } else if let Some(v) = part.strip_prefix("cores=") {
            h.cores = v.trim().parse().ok()?;
        } else if part == "devices=unread" {
            h.devices_known = false;
        } else {
            let f: Vec<&str> = part.split(':').collect();
            let [kind, name, total, free] = f[..] else {
                return None;
            };
            let total_mib: u64 = total.trim().parse().ok()?;
            h.devices.push(Device {
                kind: Kind::from_word(kind.trim()),
                name: name.trim().to_string(),
                total_mib,
                free_mib: free.trim().parse::<u64>().ok()?.min(total_mib),
            });
        }
    }
    Some(h)
}

/// This computer, as far as it is known now: never waits. `PIXTORIUM_HARDWARE`
/// decides over what is found. The devices are read in the background (the
/// model server's first answer can take many seconds); until they are,
/// `devices_known` is false.
#[cfg(not(target_arch = "wasm32"))]
pub fn detect() -> Hardware {
    use std::sync::OnceLock;
    static BASE: OnceLock<Hardware> = OnceLock::new();
    if let Some(h) = std::env::var("PIXTORIUM_HARDWARE")
        .ok()
        .and_then(|v| parse_override(&v))
    {
        return h;
    }
    let mut h = BASE
        .get_or_init(|| {
            let mib = |b: u64| b / (1024 * 1024);
            Hardware {
                ram_total_mib: crate::assistant::local::memory_bytes().map(mib),
                ram_free_mib: crate::mem::available_bytes().map(mib),
                cores: std::thread::available_parallelism().map_or(1, |n| n.get()),
                devices: Vec::new(),
                devices_known: false,
            }
        })
        .clone();
    if let Some(d) = devices_read() {
        h.devices = d;
        h.devices_known = true;
    }
    h
}

/// How long the model server is given to list its devices, in seconds, try
/// after try: its first run on a computer can be slow, and a listing that
/// did not come is asked for again, not taken as "no card".
#[cfg(not(target_arch = "wasm32"))]
const LISTING_WAITS: [u64; 3] = [10, 20, 30];

/// The devices once a reading has an answer: `tries` are made in turn, and
/// the first that answers decides; when none does there are no devices.
#[cfg(not(target_arch = "wasm32"))]
fn read_with_retries(tries: impl IntoIterator<Item = Option<String>>) -> Vec<Device> {
    tries
        .into_iter()
        .flatten()
        .next()
        .map(|t| parse_devices(&t))
        .unwrap_or_default()
}

#[cfg(not(target_arch = "wasm32"))]
static DEVICES: std::sync::Mutex<Option<Vec<Device>>> = std::sync::Mutex::new(None);

/// The devices when they have been read; the first call starts the reading
/// on a thread of its own.
#[cfg(not(target_arch = "wasm32"))]
fn devices_read() -> Option<Vec<Device>> {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        std::thread::spawn(|| {
            let found = match crate::assistant::local::find_server() {
                Some(s) => read_with_retries(
                    LISTING_WAITS
                        .iter()
                        .map(|&secs| list_devices(&s, std::time::Duration::from_secs(secs))),
                ),
                None => Vec::new(),
            };
            // The manager of the card learns its size before anyone is told
            // the devices are known (an override decides for itself).
            if std::env::var_os("PIXTORIUM_HARDWARE").is_none()
                && let Ok(mut m) = crate::resources::shared().lock()
            {
                m.set_total(found.iter().map(|d| d.total_mib).max().unwrap_or(0));
            }
            if let Ok(mut g) = DEVICES.lock() {
                *g = Some(found);
            }
        });
    });
    DEVICES.lock().ok().and_then(|g| g.clone())
}

/// Waits until the devices have been read (at most the listing's tries):
/// for the workers that load a model, never for the window.
#[cfg(not(target_arch = "wasm32"))]
fn wait_for_devices() {
    while devices_read().is_none() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// The devices as the model server lists them now.
#[cfg(not(target_arch = "wasm32"))]
fn read_devices() -> Vec<Device> {
    crate::assistant::local::find_server()
        .and_then(|s| list_devices(&s, std::time::Duration::from_secs(LISTING_WAITS[0])))
        .map(|t| parse_devices(&t))
        .unwrap_or_default()
}

/// The best device's memory free right now, MiB (the picture generator and
/// the assistant ask it before they load, OM-27): read again each time, as
/// other programs come and go; the override's number when there is one.
/// Waits for the first reading of the devices: call it from a worker.
#[cfg(not(target_arch = "wasm32"))]
pub fn best_free_mib() -> Option<u64> {
    if let Some(h) = std::env::var("PIXTORIUM_HARDWARE")
        .ok()
        .and_then(|v| parse_override(&v))
    {
        return h.best().map(|d| d.free_mib);
    }
    wait_for_devices();
    read_devices()
        .into_iter()
        .max_by_key(|d| d.total_mib)
        .map(|d| d.free_mib)
}

/// [`best_free_mib`] for a panel that is drawn every frame: the last answer
/// when it is under three seconds old (reading it starts the model server's
/// device listing, which takes a moment), and None, without waiting, while
/// the devices have not been read yet.
#[cfg(not(target_arch = "wasm32"))]
pub fn best_free_mib_recent() -> Option<u64> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static LAST: Mutex<Option<(Instant, Option<u64>)>> = Mutex::new(None);
    // The override is a plain read: always current.
    if std::env::var_os("PIXTORIUM_HARDWARE").is_some() {
        return best_free_mib();
    }
    devices_read()?;
    if let Ok(mut g) = LAST.lock() {
        if let Some((at, v)) = *g
            && at.elapsed() < Duration::from_secs(3)
        {
            return v;
        }
        let v = best_free_mib();
        *g = Some((Instant::now(), v));
        return v;
    }
    best_free_mib()
}

/// The server's device listing, or None when it cannot be started or does
/// not answer within `wait`.
#[cfg(not(target_arch = "wasm32"))]
fn list_devices(server: &std::path::Path, wait: std::time::Duration) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let mut cmd = Command::new(server);
    cmd.arg("--list-devices")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().ok()?;
    let t = Instant::now();
    loop {
        match child.try_wait().ok()? {
            Some(_) => break,
            None if t.elapsed() > wait => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    // The listing goes to stdout or stderr, by version.
    let mut text = String::new();
    if let Some(mut o) = child.stdout.take() {
        let _ = o.read_to_string(&mut text);
    }
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut text);
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = "ggml_vulkan: Found 1 Vulkan devices:\nAvailable devices:\n  Vulkan0: NVIDIA GeForce RTX 4090 (24810 MiB, 21847 MiB free)\n";

    /// OD-1: the server's listing is read, and what is not a device is not.
    #[test]
    fn the_device_listing_is_read() {
        let d = parse_devices(LISTING);
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(d[0].kind, Kind::Vulkan);
        assert_eq!(d[0].name, "NVIDIA GeForce RTX 4090");
        assert_eq!((d[0].total_mib, d[0].free_mib), (24810, 21847));
        // Metal and CUDA, a card seen twice, noise, and a bad number.
        let more = "Available devices:\n  CUDA0: NVIDIA GeForce RTX 3060 (12288 MiB, 11000 MiB free)\n  Vulkan0: NVIDIA GeForce RTX 3060 (12288 MiB, 11000 MiB free)\n  Metal: Apple M2 (5461 MiB, 5400 MiB free)\n  Vulkan1: broken (many MiB, ? MiB free)\nsome other line (1, 2)\n";
        let d = parse_devices(more);
        assert_eq!(
            d.iter().map(|d| d.kind).collect::<Vec<_>>(),
            [Kind::Cuda, Kind::Metal],
            "{d:?}"
        );
        assert!(parse_devices("").is_empty());
        assert!(parse_devices("no devices found").is_empty());
    }

    /// OD-1: the tier is by the biggest device's memory; no device is D.
    #[test]
    fn the_tier_follows_the_biggest_device() {
        let hw = |gb: &[u64]| Hardware {
            ram_total_mib: Some(16384),
            ram_free_mib: Some(10000),
            cores: 8,
            devices_known: true,
            devices: gb
                .iter()
                .map(|&m| Device {
                    kind: Kind::Cuda,
                    name: "x".into(),
                    total_mib: m,
                    free_mib: m,
                })
                .collect(),
        };
        assert_eq!(hw(&[]).tier(), Tier::D);
        assert_eq!(hw(&[2048]).tier(), Tier::D);
        assert_eq!(hw(&[3072]).tier(), Tier::C);
        assert_eq!(hw(&[5461]).tier(), Tier::C, "an 8 GB Apple chip");
        assert_eq!(hw(&[6144]).tier(), Tier::B);
        assert_eq!(hw(&[8192]).tier(), Tier::B, "an 8 GB gaming card");
        assert_eq!(hw(&[12287]).tier(), Tier::B);
        assert_eq!(hw(&[12288]).tier(), Tier::A);
        assert_eq!(hw(&[2048, 8192]).tier(), Tier::B, "the best one counts");
        assert!(Tier::A < Tier::D);
    }

    /// OD-1: both models stay loaded on a big card, not on an 8 GB one.
    #[test]
    fn two_models_at_once_need_a_big_card() {
        let hw = |s: &str| parse_override(s).unwrap();
        assert!(hw("cuda:x:12288:12000").holds_assistant_and_generator());
        assert!(hw("cuda:x:24576:20000").holds_assistant_and_generator());
        assert!(!hw("cuda:x:8192:7000").holds_assistant_and_generator());
        assert!(!hw("ram=32768").holds_assistant_and_generator());
    }

    /// OM-26: what is ticked at first, and when a download fits.
    #[test]
    fn the_offer_and_the_disk() {
        assert_eq!(
            Tier::A.default_offer(),
            Offer {
                assistant: true,
                finding: true,
                pictures: true
            }
        );
        assert!(
            Tier::B.default_offer().pictures,
            "an 8 GB card makes pictures"
        );
        assert!(
            !Tier::C.default_offer().pictures,
            "5 GB for a slow squeeze: asked"
        );
        assert!(!Tier::D.default_offer().pictures);
        assert!(Tier::C.default_offer().assistant);
        assert!(!Tier::D.default_offer().assistant, "slow without a card");
        assert!(Tier::D.default_offer().finding);
        assert!(fits_on_disk(4.0, Some(10_000_000_000)));
        assert!(!fits_on_disk(4.0, Some(4_200_000_000)), "a tenth to spare");
        assert!(fits_on_disk(4.0, None), "unknown: not refused");
        assert!(fits_on_disk(0.0, Some(0)));
    }

    /// OD-1: any machine can act as any tier.
    #[test]
    fn the_override_makes_any_computer() {
        let h = parse_override(
            "ram=16384/12000;cores=8;cuda:RTX 3060:8192:7000;metal:Apple M2:5461:5000",
        )
        .unwrap();
        assert_eq!(
            (h.ram_total_mib, h.ram_free_mib),
            (Some(16384), Some(12000))
        );
        assert_eq!(h.cores, 8);
        assert_eq!(h.devices.len(), 2);
        assert_eq!(h.tier(), Tier::B);
        assert_eq!(h.devices[1].kind, Kind::Metal);
        assert_eq!(parse_override("ram=4096").unwrap().tier(), Tier::D);
        // A broken override is ignored, not half-read.
        assert!(parse_override("cuda:x:1").is_none());
        assert!(parse_override("ram=lots").is_none());
        // Free memory above the total is cut to it.
        let h = parse_override("cuda:x:1000:5000").unwrap();
        assert_eq!(h.devices[0].free_mib, 1000);
    }

    /// OD-1: devices that have not been read are not "no card": the override
    /// can say so, and a listing that did not come is asked for again.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_listing_that_did_not_come_is_not_no_card() {
        let h = parse_override("ram=16384/12000;devices=unread").unwrap();
        assert!(!h.devices_known);
        assert!(h.devices.is_empty());
        assert!(parse_override("ram=16384").unwrap().devices_known);
        // The first try timed out, the second answered.
        let d = read_with_retries([None, Some(LISTING.to_string()), None]);
        assert_eq!(d.len(), 1, "{d:?}");
        // The listing of an Apple chip, with the entry that is not a device.
        let apple = "Available devices:\n  MTL0: Apple M5 (12124 MiB, 12123 MiB free)\n  BLAS: Accelerate (0 MiB, 0 MiB free)\n";
        let d = read_with_retries([Some(apple.to_string())]);
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!((d[0].name.as_str(), d[0].total_mib), ("Apple M5", 12124));
        // No try answered: no devices.
        assert!(read_with_retries([None, None, None]).is_empty());
    }

    /// OD-1: detecting never fails, and the override decides.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn detecting_gives_a_profile() {
        let h = detect();
        assert!(h.cores >= 1);
        // Whatever it found, the tier is one of the four and agrees with the
        // best device.
        let _ = h.tier();
        assert_eq!(h.best().is_none(), h.devices.is_empty());
        // Devices that are not read yet are none, and never the reverse.
        assert!(h.devices_known || h.devices.is_empty());
    }
}
