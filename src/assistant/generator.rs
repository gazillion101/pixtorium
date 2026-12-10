//! OM-29 (docs/design/on-device-resources.md, phase C3): the picture
//! generator on this computer. stable-diffusion.cpp's `sd-server` ships with
//! the program, FLUX.2 klein 4B (picture model, its decoder and its text
//! encoder, about 5 GB) is downloaded on request, and the server is started
//! when a picture is asked for, within the card's budget (the manager, OM-27),
//! and stopped after a quiet minute. It speaks the editing protocol the
//! "server on this computer" picture provider already uses (AS-36).

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::local::{self, ModelFile};
use crate::resources::{self, Decision, Note, Part, Why};

/// The picture model, its decoder and its text encoder (all Apache-2.0,
/// OM-28), pinned to one revision each and checked after the download.
pub const FILES: [ModelFile; 3] = [
    ModelFile {
        name: "flux-2-klein-4b-Q4_0.gguf",
        url: "https://huggingface.co/leejet/FLUX.2-klein-4B-GGUF/resolve/3b1f5a9dc3abb32238b053aeb3d823c30afdacbd/flux-2-klein-4b-Q4_0.gguf",
        sha256: "d1023499ef3f2f82ff7c50e6778495195c1b6cc34835741778868428111f9ff4",
    },
    ModelFile {
        name: "flux2-vae.safetensors",
        url: "https://huggingface.co/black-forest-labs/FLUX.2-klein-4B/resolve/e7b7dc27f91deacad38e78976d1f2b499d76a294/vae/diffusion_pytorch_model.safetensors",
        sha256: "ca70d2202afe6415bdbcb8793ba8cd99fd159cfe6192381504d6c4d3036e0f04",
    },
    ModelFile {
        name: "qwen3-4b-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3-4B-GGUF/resolve/22c9fc8a8c7700b76a1789366280a6a5a1ad1120/Qwen3-4B-Q4_K_M.gguf",
        sha256: "f6f851777709861056efcdad3af01da38b31223a3ba26e61a4f8bf3a2195813a",
    },
];

/// The download, in gigabytes.
pub const DOWNLOAD_GB: f32 = 5.0;

/// The name the person reads.
pub const NAME: &str = "FLUX.2 klein 4B";

/// How long the server stays loaded after the last picture.
pub const QUIET: Duration = Duration::from_secs(60);

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "sd-server.exe"
    } else {
        "sd-server"
    }
}

/// The sd-server to run: `PIXTORIUM_SD_SERVER`, in sd/ next to Pixtorium (or
/// in the macOS bundle's Resources/sd), the data folder, then PATH.
pub fn find_server() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PIXTORIUM_SD_SERVER").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("sd").join(exe_name()));
        candidates.push(dir.join("../Resources/sd").join(exe_name()));
    }
    if let Some(d) = local::data_dir() {
        candidates.push(d.join("sd").join(exe_name()));
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join(exe_name())));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Why the picture server cannot run on this system, in words, or None when it
/// can (OM-29): a system library older than the server was built for (glibc
/// 2.39 on Linux) shows as an error from the loader. Asked once.
pub fn cannot_run() -> Option<String> {
    ANSWER.get_or_init(probe).clone()
}

static ANSWER: OnceLock<Option<String>> = OnceLock::new();

fn probe() -> Option<String> {
    find_server().and_then(|s| why_not(&s))
}

/// OM-33: [`cannot_run`]'s answer if it is known; else it is asked on a
/// thread of its own (it starts the server once) and None comes back at
/// once: the panels that ask are drawn every frame.
fn cannot_run_known(
    answer: &'static OnceLock<Option<String>>,
    probe: fn() -> Option<String>,
) -> Option<Option<String>> {
    if let Some(a) = answer.get() {
        return Some(a.clone());
    }
    static ASKED: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
    let key = answer as *const _ as usize;
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if !asked.contains(&key) {
        asked.push(key);
        let _ = std::thread::Builder::new()
            .name("sd-probe".into())
            .spawn(move || {
                answer.get_or_init(probe);
            });
    }
    None
}

/// [`cannot_run`] for a given server file.
fn why_not(server: &Path) -> Option<String> {
    let mut cmd = Command::new(server);
    cmd.arg("--help").stdin(Stdio::null());
    local::no_console(&mut cmd);
    #[cfg(target_os = "linux")]
    if let Some(dir) = server.parent() {
        cmd.env("LD_LIBRARY_PATH", dir);
    }
    let out = cmd.output();
    match out {
        Err(e) => Some(format!("it cannot be started ({e})")),
        Ok(o) => {
            let said = String::from_utf8_lossy(&o.stderr);
            if said.contains("GLIBC_") || said.contains("GLIBCXX_") {
                Some("this system's libraries are older than the picture server needs".into())
            } else if said.contains("error while loading shared libraries") {
                Some("a library the picture server needs is missing".into())
            } else {
                None
            }
        }
    }
}

/// Is the picture server here and able to run?
pub fn available() -> bool {
    // Until the answer is in, a server that is here counts as able to run.
    find_server().is_some() && cannot_run_known(&ANSWER, probe).is_none_or(|why| why.is_none())
}

/// Do the three model files exist?
pub fn models_ready() -> bool {
    local::models_dir().is_some_and(|d| FILES.iter().all(|f| d.join(f.name).is_file()))
}

/// Deletes the picture model's files, stopping the server first; the bytes
/// freed.
pub fn remove_models() -> u64 {
    stop();
    local::models_dir().map_or(0, |d| local::remove_in(&d, FILES.iter()))
}

/// The files still to download.
pub fn missing_files() -> Vec<ModelFile> {
    let Some(d) = local::models_dir() else {
        return FILES.to_vec();
    };
    FILES
        .iter()
        .filter(|f| !d.join(f.name).is_file())
        .copied()
        .collect()
}

/// How the server is started: pure, for tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Launch {
    /// The card's memory it may take, MiB (None: whatever is free).
    pub max_vram_mib: Option<u64>,
    /// No card: everything on the processor.
    pub processor_only: bool,
    pub threads: usize,
}

/// OM-34: what sd-server takes on the card beyond its `--max-vram` budget
/// (the device's context and buffers): measured 143 to 174 MiB at budgets
/// of 1.5 to 3.2 GiB, with some room over that.
pub const SERVER_OVERHEAD_MIB: u64 = 192;

/// sd-server's arguments (the model files come from `models`).
pub fn args(port: u16, models: &Path, l: Launch) -> Vec<String> {
    let f = |name: &str| models.join(name).display().to_string();
    let mut a: Vec<String> = vec![
        "--diffusion-model".into(),
        f(FILES[0].name),
        "--vae".into(),
        f(FILES[1].name),
        "--llm".into(),
        f(FILES[2].name),
        // klein is a distilled model: four steps, no guidance.
        "--cfg-scale".into(),
        "1.0".into(),
        "--steps".into(),
        "4".into(),
        "--sampling-method".into(),
        "euler".into(),
        "-t".into(),
        l.threads.max(1).to_string(),
        "--listen-ip".into(),
        "127.0.0.1".into(),
        "--listen-port".into(),
        port.to_string(),
    ];
    if l.processor_only {
        a.extend(["--backend".into(), "cpu".into()]);
    } else if let Some(m) = l.max_vram_mib {
        // The planner puts each part where it fits (OM-27's squeeze). OM-34:
        // the server's budget leaves out what it takes beyond it, so it
        // stays inside its grant.
        let budget = m.saturating_sub(SERVER_OVERHEAD_MIB).max(256);
        a.extend([
            "--max-vram".into(),
            format!("{:.2}", budget as f64 / 1024.0),
        ]);
    }
    a
}

struct Running {
    child: Child,
    port: u16,
    /// When a picture was last made (or the server started).
    used: Instant,
}

impl Drop for Running {
    fn drop(&mut self) {
        #[cfg(unix)]
        super::local::untie(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Pictures being made now: the server is never stopped under one (a
/// processor-only picture takes minutes, longer than the quiet minute).
static BUSY: AtomicUsize = AtomicUsize::new(0);

fn shared() -> &'static Mutex<Option<Running>> {
    static S: OnceLock<Mutex<Option<Running>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

/// Is the server loaded now?
pub fn running() -> bool {
    shared()
        .try_lock()
        .map(|mut g| {
            g.as_mut()
                .is_some_and(|r| matches!(r.child.try_wait(), Ok(None)))
        })
        .unwrap_or(true)
}

/// Ends the server process only: for a caller that holds the manager's
/// lock and does the bookkeeping itself.
pub fn stop_server() {
    if let Ok(mut g) = shared().lock() {
        *g = None;
    }
}

/// Unloads the server (after a quiet minute, or on exit), and tells the
/// manager. Never call it with the manager's lock held: use `stop_server`.
pub fn stop() {
    stop_server();
    if let Ok(mut m) = resources::shared().lock() {
        m.unloaded(resources::GENERATOR.id);
    }
}

/// The address of the server, starting it if needed, within the card's
/// budget; says what it did in a note (C5).
pub fn ensure_running() -> Result<String, String> {
    // A picture starts now: `used()` ends it, whatever the outcome.
    BUSY.fetch_add(1, Ordering::SeqCst);
    let r = ensure_running_inner();
    if r.is_err() {
        used();
    }
    r
}

fn ensure_running_inner() -> Result<String, String> {
    one_start(start_server)
}

/// OM-33: the server that is up, else one started by `start`, one start at
/// a time: two pictures asked together both found no server and started
/// one each.
fn one_start(start: impl FnOnce() -> Result<String, String>) -> Result<String, String> {
    static STARTING: Mutex<()> = Mutex::new(());
    let _one = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    {
        let mut g = shared().lock().map_err(|_| "generator lock")?;
        if let Some(r) = g.as_mut()
            && matches!(r.child.try_wait(), Ok(None))
        {
            r.used = Instant::now();
            let port = r.port;
            drop(g);
            // A picture is being made on a server that is already up: the
            // manager must not pick it as idle and stop it meanwhile.
            if let Ok(mut m) = resources::shared().lock() {
                m.set_busy(resources::GENERATOR.id, true);
            }
            return Ok(format!("http://127.0.0.1:{port}"));
        }
    }
    start()
}

/// What a person is told when the picture model cannot work (AS-144):
/// what happened and what to do, nothing about programs, folders or files.
pub const NOT_DOWNLOADED: &str = crate::i18n::n_(
    "The built-in picture model is not downloaded yet: download it under Pictures in the Assistant panel.",
);
pub const NO_SERVER: &str = crate::i18n::n_(
    "Pictures cannot be made on this computer: the part of Pixtorium that makes them is missing. Install Pixtorium again to put it back.",
);
pub const CANNOT_RUN: &str = crate::i18n::n_(
    "Pictures cannot be made on this computer: this system cannot run the part of Pixtorium that makes them. Google Gemini or OpenAI with your key (Pictures in the Assistant panel) work on any computer.",
);
pub const DID_NOT_START: &str = crate::i18n::n_(
    "The picture model could not be started. Try again; if it happens again, restart Pixtorium.",
);

/// One of the messages above, with what a developer needs on the error
/// output.
fn said(message: &'static str, detail: &str) -> String {
    eprintln!("picture model: {detail}");
    crate::i18n::en_args(message, &[])
}

/// Starts the picture server within the card's budget.
fn start_server() -> Result<String, String> {
    if !models_ready() {
        return Err(said(
            NOT_DOWNLOADED,
            "its files are not in the models folder",
        ));
    }
    let server = find_server().ok_or_else(|| {
        said(
            NO_SERVER,
            "sd-server was not found; for a development build, put it in the data folder's sd/ or on PATH (scripts/package.py dev)",
        )
    })?;
    if let Some(why) = cannot_run() {
        return Err(said(CANNOT_RUN, &why));
    }
    let launch = plan_launch()?;
    let r = launch_server(&server, launch);
    if r.is_err() {
        // OM-33: a start that failed holds nothing on the card.
        if let Ok(mut m) = resources::shared().lock() {
            m.unloaded(resources::GENERATOR.id);
        }
    }
    r
}

/// Starts the picture server as planned and waits until it listens.
fn launch_server(server: &Path, launch: Launch) -> Result<String, String> {
    let models = local::models_dir().ok_or_else(|| said(DID_NOT_START, "no models folder"))?;
    let port = free_port().ok_or_else(|| said(DID_NOT_START, "no free port"))?;
    let log = local::data_dir().map(|d| d.join("sd-server.log"));
    let stderr = log
        .as_ref()
        .and_then(|p| std::fs::File::create(p).ok())
        .map(Stdio::from)
        .unwrap_or_else(Stdio::null);
    let mut cmd = Command::new(server);
    cmd.args(args(port, &models, launch))
        .stdout(Stdio::null())
        .stderr(stderr);
    // The libraries of the server's own folder.
    if let Some(dir) = server.parent() {
        #[cfg(target_os = "linux")]
        cmd.env("LD_LIBRARY_PATH", dir);
        #[cfg(not(target_os = "linux"))]
        let _ = dir;
    }
    let child = local::spawn_tied(cmd).map_err(|e| {
        said(
            DID_NOT_START,
            &format!("cannot start {}: {e}", server.display()),
        )
    })?;
    let mut run = Running {
        child,
        port,
        used: Instant::now(),
    };
    // It listens once the models are loaded.
    let t = Instant::now();
    loop {
        if let Ok(Some(status)) = run.child.try_wait() {
            return Err(said(
                DID_NOT_START,
                &format!(
                    "the picture server stopped ({status}); see {}",
                    log.map(|p| p.display().to_string()).unwrap_or_default()
                ),
            ));
        }
        if std::net::TcpStream::connect_timeout(
            &([127, 0, 0, 1], port).into(),
            Duration::from_millis(500),
        )
        .is_ok()
        {
            break;
        }
        if t.elapsed() > Duration::from_secs(300) {
            return Err(said(
                DID_NOT_START,
                "the picture server did not start within 5 minutes",
            ));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    shared().lock().map_err(|_| "generator lock")?.replace(run);
    watch_quiet();
    Ok(format!("http://127.0.0.1:{port}"))
}

/// Marks a picture just made (the quiet minute starts again).
pub fn used() {
    // One fewer picture in the making, never below none.
    let mut n = BUSY.load(Ordering::SeqCst);
    while n > 0 {
        match BUSY.compare_exchange_weak(n, n - 1, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => break,
            Err(now) => n = now,
        }
    }
    if let Ok(mut g) = shared().lock()
        && let Some(r) = g.as_mut()
    {
        r.used = Instant::now();
    }
    if let Ok(mut m) = resources::shared().lock() {
        m.touch(resources::GENERATOR.id);
        m.set_busy(resources::GENERATOR.id, false);
    }
}

/// Stops the server when no picture was made for [`QUIET`].
fn watch_quiet() {
    static WATCHER: OnceLock<()> = OnceLock::new();
    WATCHER.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("sd-quiet".into())
            .spawn(|| {
                loop {
                    std::thread::sleep(Duration::from_secs(5));
                    stop_if_quiet();
                }
            });
    });
}

/// OM-33: stops the server after a quiet minute with no picture under way.
/// The look and the stop are one step under the manager's lock, then the
/// server's (the order the assistant takes them in): a picture asked
/// meanwhile either keeps it (it counts as busy before it looks for the
/// server) or finds none and starts its own, whose entry with the manager
/// is never taken for this one's.
fn stop_if_quiet() -> bool {
    let Ok(mut m) = resources::shared().lock() else {
        return false;
    };
    let Ok(mut g) = shared().lock() else {
        return false;
    };
    let quiet =
        BUSY.load(Ordering::SeqCst) == 0 && g.as_ref().is_some_and(|r| r.used.elapsed() >= QUIET);
    if quiet {
        *g = None;
        m.unloaded(resources::GENERATOR.id);
    }
    quiet
}

fn free_port() -> Option<u16> {
    std::net::TcpListener::bind("127.0.0.1:0")
        .ok()?
        .local_addr()
        .ok()
        .map(|a| a.port())
}

/// Asks the manager (OM-27) how to start: whole, squeezed, after making room
/// for it, or on the processor; unloads what it says and notes it.
fn plan_launch() -> Result<Launch, String> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let free = crate::hardware::best_free_mib();
    let mut m = resources::shared().lock().map_err(|_| "resources lock")?;
    let (launch, stop_assistant) = plan_on(&mut m, free, threads);
    // OM-33: the assistant's server is stopped after the manager's lock is
    // let go: its start takes the assistant's lock, then the manager's.
    drop(m);
    if stop_assistant {
        local::shutdown();
        resources::say(Note::AssistantUnloaded);
    }
    Ok(launch)
}

/// [`plan_launch`] on a manager given: the launch, and whether the
/// assistant's server is to be stopped to make room (the caller does it,
/// without the manager's lock).
fn plan_on(m: &mut resources::Manager, free: Option<u64>, threads: usize) -> (Launch, bool) {
    let mut stop_assistant = false;
    let d = match free {
        Some(f) => m.request(resources::GENERATOR, f),
        None => Decision::Processor(Why::NoCard),
    };
    let on_card = |mib| Launch {
        max_vram_mib: Some(mib),
        processor_only: false,
        threads,
    };
    let launch = match d {
        Decision::Grant { mib } => {
            m.loaded_as(resources::GENERATOR, mib);
            m.set_busy(resources::GENERATOR.id, true);
            on_card(mib)
        }
        Decision::MakeRoom { unload, mib } => {
            for id in &unload {
                stop_assistant |= unload_one(id, m);
            }
            m.loaded_as(resources::GENERATOR, mib);
            m.set_busy(resources::GENERATOR.id, true);
            on_card(mib)
        }
        Decision::Squeeze { unload, mib } => {
            for id in &unload {
                stop_assistant |= unload_one(id, m);
            }
            m.loaded_as(resources::GENERATOR, mib);
            m.set_busy(resources::GENERATOR.id, true);
            resources::say(Note::Squeezed(Part::Generator));
            on_card(mib)
        }
        Decision::Processor(why) => {
            resources::say(Note::OnProcessor(Part::Generator, why));
            Launch {
                max_vram_mib: None,
                processor_only: true,
                threads,
            }
        }
    };
    (launch, stop_assistant)
}

/// Marks another component the manager chose to make room unloaded; true
/// for the assistant's server, which the caller stops once it has let the
/// manager's lock go (OM-33).
fn unload_one(id: &str, m: &mut resources::Manager) -> bool {
    m.unloaded(id);
    id == resources::ASSISTANT.id
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests that touch the server state or the busy count take turns.
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// OM-29: the files are the three pinned ones, all in the models folder.
    #[test]
    fn three_pinned_files() {
        assert_eq!(FILES.len(), 3);
        for f in FILES {
            assert_eq!(f.sha256.len(), 64, "{}", f.name);
            assert!(
                f.url.contains("/resolve/"),
                "pinned to a revision: {}",
                f.url
            );
            assert!(!f.url.contains("/main/"), "{}", f.url);
        }
        // Not the non-commercial decoder of the larger model.
        assert!(FILES.iter().all(|f| f.name != "ae.safetensors"));
    }

    /// OM-29: the arguments follow the budget: whole, squeezed, processor.
    #[test]
    fn the_arguments_follow_the_budget() {
        let models = Path::new("/m");
        let l = Launch {
            max_vram_mib: Some(3300),
            processor_only: false,
            threads: 6,
        };
        let a = args(51234, models, l);
        let has = |k: &str, v: &str| a.windows(2).any(|w| w[0] == k && w[1] == v);
        assert!(has("--steps", "4") && has("--cfg-scale", "1.0"));
        assert!(has("--listen-port", "51234") && has("--listen-ip", "127.0.0.1"));
        assert!(has("-t", "6"));
        // OM-34: 3300 MiB granted, 3108 MiB the server's own budget.
        assert!(has("--max-vram", "3.04"), "{a:?}");
        assert!(a.iter().any(|x| x.ends_with("flux-2-klein-4b-Q4_0.gguf")));
        assert!(!a.contains(&"--backend".to_string()));
        let cpu = args(
            1,
            models,
            Launch {
                max_vram_mib: None,
                processor_only: true,
                threads: 0,
            },
        );
        assert!(cpu.windows(2).any(|w| w[0] == "--backend" && w[1] == "cpu"));
        assert!(!cpu.contains(&"--max-vram".to_string()));
        assert!(
            cpu.windows(2).any(|w| w[0] == "-t" && w[1] == "1"),
            "never 0 threads"
        );
    }

    /// OM-29: a picture in the making keeps the server up past the quiet
    /// minute (a processor-only picture takes minutes).
    #[test]
    fn a_picture_in_the_making_is_busy() {
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let before = BUSY.load(Ordering::SeqCst);
        BUSY.fetch_add(1, Ordering::SeqCst);
        assert!(BUSY.load(Ordering::SeqCst) > before);
        used();
        assert_eq!(BUSY.load(Ordering::SeqCst), before);
        // `used` with nothing in the making never goes below zero.
        BUSY.store(0, Ordering::SeqCst);
        used();
        assert_eq!(BUSY.load(Ordering::SeqCst), 0);
    }

    /// OM-29: a server the loader refuses (a system library too old) is said
    /// in words and not offered; one that starts is fine.
    #[cfg(unix)]
    #[test]
    fn a_server_this_system_cannot_run_is_said_in_words() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = |name: &str, body: &str| {
            let p = dir.path().join(name);
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        let old = script(
            "old",
            "echo \"./sd-server: /lib/libc.so.6: version \\`GLIBC_2.38' not found\" >&2; exit 1",
        );
        let why = why_not(&old).expect("refused");
        assert!(why.contains("older than the picture server needs"), "{why}");
        let missing = script(
            "missing",
            "echo 'error while loading shared libraries: libx.so' >&2; exit 127",
        );
        assert!(why_not(&missing).unwrap().contains("library"));
        let fine = script("fine", "echo usage; exit 0");
        assert_eq!(why_not(&fine), None);
        assert!(why_not(&dir.path().join("nothing-here")).is_some());
    }

    /// OM-29: with the models missing it says what to do, not a path error.
    #[test]
    fn without_the_models_it_says_so() {
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        // (This machine's data folder may have them: only the message shape.)
        if !models_ready() {
            let e = ensure_running().unwrap_err();
            assert!(e.contains("not downloaded yet"), "{e}");
        }
        assert!(missing_files().len() <= 3);
    }

    /// A picture asked of a server that is already up keeps it from being
    /// chosen as idle (and stopped) while the picture is made.
    #[cfg(unix)]
    #[test]
    fn a_second_picture_marks_the_running_server_busy() {
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        *shared().lock().unwrap() = Some(Running {
            child,
            port: 1,
            used: Instant::now(),
        });
        {
            let mut m = resources::shared().lock().unwrap();
            m.loaded_as(resources::GENERATOR, 3300);
            m.set_busy(resources::GENERATOR.id, false);
        }
        let url = ensure_running_inner().unwrap();
        assert!(url.ends_with(":1"), "{url}");
        let busy = resources::shared()
            .lock()
            .unwrap()
            .is_busy(resources::GENERATOR.id);
        // Leave nothing behind for the other tests.
        *shared().lock().unwrap() = None;
        resources::shared()
            .lock()
            .unwrap()
            .unloaded(resources::GENERATOR.id);
        assert!(busy);
    }

    /// OM-33: making room for a picture marks the idle assistant unloaded
    /// and leaves stopping it to the caller, which lets the manager's lock
    /// go first (the assistant's start takes its own lock, then the
    /// manager's: the other order waited for ever).
    #[test]
    fn a_picture_makes_room_and_stops_the_assistant_after_the_lock() {
        let mut m = resources::Manager::new(8 * 1024, resources::MARGIN_MIB);
        m.loaded_as(resources::ASSISTANT, 5800);
        m.set_busy(resources::ASSISTANT.id, false);
        let (l, stop) = plan_on(&mut m, Some(1500), 4);
        assert!(stop, "the assistant is to be stopped");
        assert!(!l.processor_only);
        assert_eq!(m.loaded(), ["generator"]);
        // Room enough: nothing stopped.
        let mut m2 = resources::Manager::new(24 * 1024, resources::MARGIN_MIB);
        let (_, stop2) = plan_on(&mut m2, Some(20 * 1024), 4);
        assert!(!stop2);
    }

    /// OM-33: a quiet server is stopped and taken off the manager's list in
    /// one step; one with a picture under way, or used lately, is kept.
    #[cfg(unix)]
    #[test]
    fn a_quiet_server_stops_only_when_no_picture_is_under_way() {
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let start = |used| {
            let child = std::process::Command::new("sleep")
                .arg("30")
                .spawn()
                .unwrap();
            *shared().lock().unwrap() = Some(Running {
                child,
                port: 1,
                used,
            });
            resources::shared()
                .lock()
                .unwrap()
                .loaded_as(resources::GENERATOR, 3300);
        };
        let long_ago = Instant::now() - QUIET - Duration::from_secs(1);
        start(Instant::now());
        assert!(!stop_if_quiet(), "used just now");
        start(long_ago);
        BUSY.fetch_add(1, Ordering::SeqCst);
        let kept = !stop_if_quiet();
        BUSY.fetch_sub(1, Ordering::SeqCst);
        assert!(kept, "a picture is under way");
        assert!(stop_if_quiet(), "quiet for a minute");
        assert!(shared().lock().unwrap().is_none());
        assert!(
            !resources::shared()
                .lock()
                .unwrap()
                .loaded()
                .contains(&"generator")
        );
    }

    /// OM-33: whether the picture server can run is asked on a thread of
    /// its own: the panel that asks every frame gets no answer yet, at once,
    /// and the answer once it is in.
    #[test]
    fn the_server_check_never_waits_on_the_drawing() {
        static SLOW: OnceLock<Option<String>> = OnceLock::new();
        fn slow() -> Option<String> {
            std::thread::sleep(Duration::from_millis(400));
            Some("too old".into())
        }
        let t = Instant::now();
        assert_eq!(cannot_run_known(&SLOW, slow), None);
        assert_eq!(cannot_run_known(&SLOW, slow), None);
        assert!(
            t.elapsed() < Duration::from_millis(200),
            "{:?}",
            t.elapsed()
        );
        let mut answer = None;
        for _ in 0..100 {
            answer = cannot_run_known(&SLOW, slow);
            if answer.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(answer, Some(Some("too old".to_string())));
    }

    /// OM-33: two pictures asked together start one server: the second
    /// waits for the first start and uses its server.
    #[cfg(unix)]
    #[test]
    fn two_pictures_at_once_start_one_server() {
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        *shared().lock().unwrap() = None;
        static STARTS: AtomicUsize = AtomicUsize::new(0);
        fn fake() -> Result<String, String> {
            STARTS.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(300));
            let child = std::process::Command::new("sleep")
                .arg("30")
                .spawn()
                .unwrap();
            *shared().lock().unwrap() = Some(Running {
                child,
                port: 7,
                used: Instant::now(),
            });
            Ok("http://127.0.0.1:7".into())
        }
        let a = std::thread::spawn(|| one_start(fake));
        let b = std::thread::spawn(|| one_start(fake));
        let (a, b) = (a.join().unwrap(), b.join().unwrap());
        let starts = STARTS.load(Ordering::SeqCst);
        // Leave nothing behind for the other tests.
        *shared().lock().unwrap() = None;
        resources::shared()
            .lock()
            .unwrap()
            .unloaded(resources::GENERATOR.id);
        assert_eq!(starts, 1);
        assert_eq!(a.unwrap(), b.unwrap());
    }

    /// AS-144: what a person reads when the picture model cannot work
    /// names no program, folder or file, and says what to do.
    #[test]
    fn the_picture_models_problems_are_said_in_a_persons_words() {
        for m in [NOT_DOWNLOADED, NO_SERVER, CANNOT_RUN, DID_NOT_START] {
            for word in ["sd-server", "PATH", "folder", "server", "lib"] {
                assert!(!m.contains(word), "{word} in {m}");
            }
            assert!(m.ends_with('.'), "{m}");
        }
        assert_eq!(said(NO_SERVER, "detail for the error output"), NO_SERVER);
    }
}
