//! The built-in model: Gemma 4 E4B run by llama.cpp's `llama-server`,
//! shipped next to Pixtorium and started on a private localhost port when
//! the assistant first needs it. The model file is downloaded once, with
//! the user's go-ahead. Pixtorium then talks to it like any
//! OpenAI-compatible server (tools through the model's own chat template,
//! pictures through its vision projector).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The default model (official GGUF conversions by ggml-org).
pub const MODEL_NAME: &str = "Gemma 4 E4B";
pub const FILES: [(&str, &str); 2] = [
    (
        "gemma-4-E4B-it-Q4_0.gguf",
        "https://huggingface.co/ggml-org/gemma-4-E4B-it-GGUF/resolve/main/gemma-4-E4B-it-Q4_0.gguf",
    ),
    (
        "mmproj-gemma-4-E4B-it-Q8_0.gguf",
        "https://huggingface.co/ggml-org/gemma-4-E4B-it-GGUF/resolve/main/mmproj-gemma-4-E4B-it-Q8_0.gguf",
    ),
];

/// Where Pixtorium keeps downloaded models (and, in development, a
/// llama-server): `~/.local/share/pixtorium` (Linux), `~/Library/Application
/// Support/Pixtorium` (macOS), `%LOCALAPPDATA%\Pixtorium` (Windows);
/// `PIXTORIUM_DATA` overrides it.
pub fn data_dir() -> Option<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(d) = env("PIXTORIUM_DATA") {
        return Some(d);
    }
    Some(if cfg!(target_os = "windows") {
        env("LOCALAPPDATA")?.join("Pixtorium")
    } else if cfg!(target_os = "macos") {
        env("HOME")?.join("Library/Application Support/Pixtorium")
    } else {
        env("XDG_DATA_HOME")
            .or_else(|| env("HOME").map(|h| h.join(".local/share")))?
            .join("pixtorium")
    })
}

pub fn models_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("models"))
}

/// Are the model files there?
pub fn model_ready() -> bool {
    models_dir().is_some_and(|d| FILES.iter().all(|(f, _)| d.join(f).is_file()))
}

/// AS-83: where the built-in model stands, for the Assistant panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Not downloaded.
    Missing,
    /// Downloaded, but llama-server was not found.
    NoServer,
    /// Downloaded and runnable; starts on the first request.
    Ready,
    /// Loading (the server is being started).
    Starting,
    /// Loaded and answering.
    Running,
}

impl Status {
    /// The panel's line for the states that have no controls of their own.
    pub fn line(self) -> Option<&'static str> {
        match self {
            Status::Ready => Some(
                "Ready on this computer; it starts when you ask (a few seconds the first time)",
            ),
            Status::Starting => Some("Starting the model…"),
            Status::Running => Some("Running on this computer"),
            Status::Missing | Status::NoServer => None,
        }
    }
}

/// The built-in model's state now. Starting holds the server lock (see
/// [`ensure_running`]), so a busy lock means it is loading.
pub fn status() -> Status {
    if !model_ready() {
        return Status::Missing;
    }
    let server = match shared().try_lock() {
        Err(std::sync::TryLockError::WouldBlock) => None,
        Ok(mut g) => Some(
            g.as_mut()
                .is_some_and(|s| matches!(s.child.try_wait(), Ok(None))),
        ),
        Err(std::sync::TryLockError::Poisoned(_)) => Some(false),
    };
    decide(true, server, || find_server().is_some())
}

/// [`status`] from what was found: the model files, the server (None while
/// its lock is held, that is starting; else whether it runs), and whether
/// llama-server can be found (asked only when needed).
fn decide(model: bool, server: Option<bool>, found: impl FnOnce() -> bool) -> Status {
    match (model, server) {
        (false, _) => Status::Missing,
        (true, None) => Status::Starting,
        (true, Some(true)) => Status::Running,
        (true, Some(false)) if !found() => Status::NoServer,
        (true, Some(false)) => Status::Ready,
    }
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    }
}

/// The llama-server to run: `PIXTORIUM_LLAMA_SERVER`, in llama/ next to
/// Pixtorium (or in the macOS bundle's Resources/llama), the data folder,
/// then PATH.
pub fn find_server() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PIXTORIUM_LLAMA_SERVER").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        // Packages put it (with its libraries) in llama/ beside Pixtorium,
        // or in the macOS bundle's Resources/llama.
        candidates.push(dir.join("llama").join(exe_name()));
        candidates.push(dir.join("../Resources/llama").join(exe_name()));
        candidates.push(dir.join(exe_name()));
    }
    if let Some(d) = data_dir() {
        candidates.push(d.join("llama").join(exe_name()));
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join(exe_name())));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Progress of a download, readable from the UI.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

/// Downloads the built-in language model's files that are missing.
pub fn download(progress: &Progress) -> Result<(), String> {
    download_files(&FILES, progress)
}

/// Downloads the `files` (name, URL) missing from the models folder (a
/// partial file is fetched again). Blocking; run it on a worker thread.
pub fn download_files(files: &[(&str, &str)], progress: &Progress) -> Result<(), String> {
    let dir = models_dir().ok_or("no place to keep models (HOME is not set)")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(30)))
        .build()
        .into();
    // Sizes first, for one progress bar.
    let mut total = 0u64;
    let missing: Vec<_> = files
        .iter()
        .filter(|(f, _)| !dir.join(f).is_file())
        .collect();
    for (_, url) in &missing {
        if let Ok(r) = agent.head(*url).call() {
            total += r
                .headers()
                .get("content-length")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
        }
    }
    progress.total.store(total, Ordering::Relaxed);
    // Files that come inside a zip are fetched once per zip.
    let mut zips_done: Vec<&str> = Vec::new();
    for (file, url) in missing {
        if url.ends_with(".zip") {
            if zips_done.contains(url) {
                continue;
            }
            zips_done.push(url);
            let part = dir.join(format!("{file}.zip.part"));
            fetch(&agent, url, &part, progress)?;
            let wanted: Vec<&str> = files
                .iter()
                .filter(|(_, u)| u == url)
                .map(|(f, _)| *f)
                .collect();
            let r = extract(&part, &dir, &wanted);
            let _ = std::fs::remove_file(&part);
            r?;
            continue;
        }
        let part = dir.join(format!("{file}.part"));
        fetch(&agent, url, &part, progress)?;
        std::fs::rename(&part, dir.join(file)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// UX-70: why a download failed, in words, with the details after.
pub fn download_problem(e: &ureq::Error) -> String {
    use std::io::ErrorKind as K;
    let words = match e {
        ureq::Error::StatusCode(n) => format!(
            "The download server answered with an error (HTTP {n}). Try again later."
        ),
        ureq::Error::HostNotFound => {
            "Could not find the download server. Check your internet connection and try again."
                .into()
        }
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) | ureq::Error::Pem(_) => {
            "Could not make a secure connection to the download server. Something on the network (a proxy or filter) may be in the way; try another connection.".into()
        }
        ureq::Error::Io(io) if io.kind() == K::StorageFull => {
            "Could not save the model: the disk is full.".into()
        }
        ureq::Error::Io(_)
        | ureq::Error::ConnectionFailed
        | ureq::Error::Timeout(_)
        | ureq::Error::BodyStalled
        | ureq::Error::ConnectProxyFailed(_)
        | ureq::Error::InvalidProxyUrl => {
            "Could not reach the download server. Check your internet connection (and any firewall, proxy or VPN), then try again.".into()
        }
        _ => "The download failed. Try again.".to_string(),
    };
    format!("{words} (Details: {e})")
}

/// UX-70: a download that broke off, or could not be written, in words.
pub fn transfer_problem(e: &std::io::Error, writing: bool) -> String {
    let words = if e.kind() == std::io::ErrorKind::StorageFull {
        "Could not save the model: the disk is full."
    } else if writing {
        "Could not save the model on this computer."
    } else {
        "The download broke off. Check your internet connection and try again."
    };
    format!("{words} (Details: {e})")
}

/// Streams `url` into `part`, counting progress.
fn fetch(agent: &ureq::Agent, url: &str, part: &Path, progress: &Progress) -> Result<(), String> {
    let mut resp = agent.get(url).call().map_err(|e| download_problem(&e))?;
    let mut body = resp.body_mut().with_config().limit(u64::MAX).reader();
    let mut out = std::fs::File::create(part).map_err(|e| transfer_problem(&e, true))?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if progress.cancel.load(Ordering::Relaxed) {
            drop(out);
            let _ = std::fs::remove_file(part);
            return Err("Download canceled.".into());
        }
        let n = body
            .read(&mut buf)
            .map_err(|e| transfer_problem(&e, false))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])
            .map_err(|e| transfer_problem(&e, true))?;
        progress.done.fetch_add(n as u64, Ordering::Relaxed);
    }
    out.flush().map_err(|e| e.to_string())
}

/// Takes the `wanted` files (by name, wherever they are in the zip) out of
/// a downloaded zip into `dir`.
fn extract(zip_path: &Path, dir: &Path, wanted: &[&str]) -> Result<(), String> {
    let f = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("bad download: {e}"))?;
    for k in 0..z.len() {
        let mut e = z.by_index(k).map_err(|e| e.to_string())?;
        let Ok(full) = e.name() else { continue };
        let name = full.rsplit('/').next().unwrap_or("").to_string();
        if wanted.contains(&name.as_str()) {
            let tmp = dir.join(format!("{name}.part"));
            let mut out = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
            std::io::copy(&mut e, &mut out).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, dir.join(&name)).map_err(|e| e.to_string())?;
        }
    }
    match wanted.iter().find(|w| !dir.join(w).is_file()) {
        Some(w) => Err(format!("the download did not contain {w}")),
        None => Ok(()),
    }
}

/// A running llama-server.
pub struct Server {
    child: Child,
    pub port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        #[cfg(unix)]
        CHILD.store(0, Ordering::Relaxed);
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(pidfile) = pid_file() {
            let _ = std::fs::remove_file(pidfile);
        }
    }
}

/// Held by the app: stops the built-in model when the app goes.
#[derive(Default)]
pub struct StopOnDrop;

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        shutdown();
    }
}

fn free_port() -> Option<u16> {
    std::net::TcpListener::bind("127.0.0.1:0")
        .ok()?
        .local_addr()
        .ok()
        .map(|a| a.port())
}

/// AS-83: this instance's record of its llama-server: the server's process
/// id, in a file named after this Pixtorium's own process id, so a second
/// Pixtorium never takes the first one's server for a leftover.
fn pid_file() -> Option<PathBuf> {
    data_dir().map(|d| d.join(format!("llama-server-{}.pid", std::process::id())))
}

/// The records in `dir` left by a Pixtorium that is gone (`alive` says
/// whether a process id runs), with the server's process id in each.
fn leftovers(dir: &Path, alive: impl Fn(u32) -> bool) -> Vec<(PathBuf, String)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let owner = match name
            .strip_prefix("llama-server")
            .and_then(|r| r.strip_suffix(".pid"))
        {
            // A record without an owner's id: no Pixtorium can claim it.
            Some("") => None,
            Some(r) => match r.strip_prefix('-').and_then(|n| n.parse::<u32>().ok()) {
                Some(n) => Some(n),
                None => continue,
            },
            None => continue,
        };
        if owner.is_some_and(|o| o == std::process::id() || alive(o)) {
            continue;
        }
        let pid = std::fs::read_to_string(e.path()).unwrap_or_default();
        found.push((e.path(), pid.trim().to_string()));
    }
    found
}

/// Does process `pid` run?
fn process_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        // SAFETY: signal 0 only checks that the process exists.
        let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
        r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(windows)]
    {
        Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")))
            .unwrap_or(true)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        true
    }
}

/// llama-servers left running by a Pixtorium that crashed: stopped, so
/// they do not hold memory. Servers of other Pixtoriums still running are
/// left alone.
fn stop_leftover() {
    let Some(dir) = data_dir() else { return };
    for (pidfile, pid) in leftovers(&dir, process_alive) {
        stop_if_llama(&pid);
        let _ = std::fs::remove_file(pidfile);
    }
}

/// Stops process `pid` if it really is a llama-server (the number may
/// have been reused).
fn stop_if_llama(pid: &str) {
    if pid.is_empty() || !pid.chars().all(|c| c.is_ascii_digit()) {
        return;
    }
    #[cfg(unix)]
    {
        let cmd = Command::new("ps")
            .args(["-p", pid, "-o", "command="])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        if cmd.contains("llama-server") {
            let _ = Command::new("kill").arg(pid).status();
        }
    }
    #[cfg(windows)]
    {
        let list = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        if list.contains("llama-server") {
            let _ = Command::new("taskkill").args(["/PID", pid, "/F"]).status();
        }
    }
}

/// The context, in tokens: the tools and a picture need about 16k. One
/// conversation at a time (one slot), so the memory llama.cpp sets aside
/// for it stays small and the GPU keeps room for the window.
pub const CONTEXT: u32 = 16384;
/// The GPU memory, in MiB, llama.cpp leaves free when it fits the model.
pub const GPU_MARGIN_MIB: u32 = 1536;

/// llama-server's arguments after the model files.
fn server_args(port: u16) -> Vec<String> {
    [
        "--jinja",
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        // A fixed context and one slot: llama.cpp would otherwise size
        // the context to what the GPU holds (the model's full window, for
        // several slots), leaving the window without memory.
        "--ctx-size",
        &CONTEXT.to_string(),
        "--parallel",
        "1",
        // The layers are fitted to the memory there is (other programs
        // may hold the GPU), keeping this margin free.
        "--fit-target",
        &GPU_MARGIN_MIB.to_string(),
        // No thinking: answers come in seconds, and tool use does not
        // need it.
        "--reasoning",
        "off",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect()
}

/// The running server's process id, for the signal handler (0: none).
#[cfg(unix)]
static CHILD: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// SIGTERM, SIGINT or SIGHUP to Pixtorium: the server goes too, then the
/// signal does what it would have done.
#[cfg(unix)]
extern "C" fn on_signal(sig: libc::c_int) {
    let pid = CHILD.load(Ordering::Relaxed);
    // SAFETY: kill, signal and raise are async-signal-safe.
    unsafe {
        if pid > 0 {
            libc::kill(pid, libc::SIGTERM);
        }
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
}

/// Makes sure the server ends with Pixtorium however Pixtorium ends.
#[cfg(unix)]
fn tie_to_this_process(child: &Child) {
    CHILD.store(child.id() as i32, Ordering::Relaxed);
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            // SAFETY: installs a handler that only makes signal-safe calls;
            // a signal someone chose to ignore stays ignored.
            unsafe {
                let old = libc::signal(sig, on_signal as *const () as libc::sighandler_t);
                if old == libc::SIG_IGN {
                    libc::signal(sig, libc::SIG_IGN);
                }
            }
        }
    });
}

/// A job object that ends its processes when Pixtorium ends (its handle
/// closes with the process, whatever the cause).
#[cfg(windows)]
fn tie_to_this_process(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    static JOB: OnceLock<usize> = OnceLock::new();
    let job = *JOB.get_or_init(|| {
        // SAFETY: plain Win32 calls on a job object this function owns; the
        // handle is kept open for the life of the process on purpose.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return 0;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            job as usize
        }
    });
    if job != 0 {
        // SAFETY: both handles are valid: the job above, the child's own.
        unsafe {
            AssignProcessToJobObject(job as _, child.as_raw_handle() as _);
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn tie_to_this_process(_child: &Child) {}

/// Spawns `cmd`. On Linux the child is told to end when its parent thread
/// ends (PR_SET_PDEATHSIG), so it is spawned from a thread that lives as
/// long as Pixtorium: the server then ends even when Pixtorium is killed or
/// crashes.
fn spawn_tied(mut cmd: Command) -> std::io::Result<Child> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        use std::sync::mpsc;
        type Job = (Command, mpsc::Sender<std::io::Result<Child>>);
        static SPAWNER: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
        // SAFETY: prctl and getppid are async-signal-safe, as pre_exec needs.
        unsafe {
            let parent = libc::getpid();
            cmd.pre_exec(move || {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                // The parent may have ended before the line above.
                if libc::getppid() != parent {
                    libc::_exit(1);
                }
                Ok(())
            });
        }
        let spawner = SPAWNER.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Job>();
            let _ = std::thread::Builder::new()
                .name("model-server".into())
                .spawn(move || {
                    for (mut cmd, back) in rx {
                        let _ = back.send(cmd.spawn());
                    }
                });
            Mutex::new(tx)
        });
        let (back, answer) = mpsc::channel();
        spawner
            .lock()
            .map_err(|_| std::io::Error::other("spawner lock"))?
            .send((cmd, back))
            .map_err(|_| std::io::Error::other("no spawner thread"))?;
        let child = answer
            .recv()
            .map_err(|_| std::io::Error::other("no spawner thread"))??;
        tie_to_this_process(&child);
        Ok(child)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let child = cmd.spawn()?;
        tie_to_this_process(&child);
        Ok(child)
    }
}

/// Starts llama-server with the model and waits until it answers.
pub fn start(server: &Path, models: &Path) -> Result<Server, String> {
    stop_leftover();
    let port = free_port().ok_or("no free port")?;
    let log = data_dir().map(|d| d.join("llama-server.log"));
    let stderr = log
        .as_ref()
        .and_then(|p| std::fs::File::create(p).ok())
        .map(Stdio::from)
        .unwrap_or_else(Stdio::null);
    let mut cmd = Command::new(server);
    cmd.arg("-m")
        .arg(models.join(FILES[0].0))
        .arg("--mmproj")
        .arg(models.join(FILES[1].0))
        .args(server_args(port))
        .stdout(Stdio::null())
        .stderr(stderr);
    let child = spawn_tied(cmd).map_err(|e| format!("cannot start {}: {e}", server.display()))?;
    if let Some(pidfile) = pid_file() {
        let _ = std::fs::write(pidfile, child.id().to_string());
    }
    let mut s = Server { child, port };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(2)))
        .http_status_as_error(false)
        .build()
        .into();
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(300) {
        if let Ok(Some(status)) = s.child.try_wait() {
            return Err(format!(
                "the model server stopped ({status}); see {}",
                log.map(|p| p.display().to_string()).unwrap_or_default()
            ));
        }
        if let Ok(r) = agent.get(&format!("http://127.0.0.1:{port}/health")).call()
            && r.status().is_success()
        {
            return Ok(s);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err("the model server did not start within 5 minutes".into())
}

/// The one built-in model server of this process, started on demand.
pub fn shared() -> &'static Mutex<Option<Server>> {
    static SERVER: OnceLock<Mutex<Option<Server>>> = OnceLock::new();
    SERVER.get_or_init(|| Mutex::new(None))
}

/// The port of the running built-in model, starting it if needed.
pub fn ensure_running() -> Result<u16, String> {
    let mut guard = shared().lock().map_err(|_| "model server lock")?;
    if let Some(s) = guard.as_mut()
        && matches!(s.child.try_wait(), Ok(None))
    {
        return Ok(s.port);
    }
    if !model_ready() {
        return Err(format!(
            "{MODEL_NAME} is not downloaded yet: download it in the Assistant panel."
        ));
    }
    let server = find_server().ok_or(
        "llama-server was not found: it ships with Pixtorium; for a development build, put it in the data folder's llama/ or on PATH",
    )?;
    let s = start(&server, &models_dir().ok_or("no models folder")?)?;
    let port = s.port;
    *guard = Some(s);
    Ok(port)
}

/// Stops the built-in model (on exit).
pub fn shutdown() {
    if let Ok(mut g) = shared().lock() {
        *g = None;
    }
}

/// Shared progress for the UI.
pub type SharedProgress = Arc<Progress>;

/// AS-81: this computer's memory in bytes, where it can be read.
pub fn memory_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let info = std::fs::read_to_string("/proc/meminfo").ok()?;
        let kb: u64 = info
            .lines()
            .find_map(|l| l.strip_prefix("MemTotal:"))?
            .trim()
            .trim_end_matches("kB")
            .trim()
            .parse()
            .ok()?;
        Some(kb * 1024)
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        String::from_utf8_lossy(&out.stdout).trim().parse().ok()
    }
    #[cfg(target_os = "windows")]
    {
        let out = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory",
            ])
            .output()
            .ok()?;
        String::from_utf8_lossy(&out.stdout).trim().parse().ok()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

/// AS-81: below this much memory the built-in model swaps and crawls (its
/// weights take about 5 GB, the editor a few more; an 8 GB laptop swaps).
pub const COMFORTABLE_MEMORY: u64 = 12 * 1024 * 1024 * 1024;

/// AS-81: what to tell the person before the download, if anything, for a
/// computer with `memory` bytes (None: unknown, nothing said) and `cores`.
pub fn hardware_advice(memory: Option<u64>, cores: usize) -> Option<String> {
    let gb = memory? as f64 / (1024.0 * 1024.0 * 1024.0);
    if memory? >= COMFORTABLE_MEMORY {
        return None;
    }
    let mut s = format!(
        "This computer has {gb:.0} GB of memory; {MODEL_NAME} needs about 8 GB free to run well, so it will be slow here."
    );
    if cores < 4 {
        s.push_str(&format!(
            " With {cores} processor core{}, expect replies to take minutes.",
            if cores == 1 { "" } else { "s" }
        ));
    }
    s.push_str(
        " Use Ollama on a stronger computer, or your own key with a hosted model, under Settings.",
    );
    Some(s)
}

#[cfg(test)]
mod hardware_tests {
    /// AS-81: the advice appears below 12 GB, names the memory and the
    /// cores, and is silent when the memory is unknown or enough.
    #[test]
    fn hardware_advice_is_given_only_when_memory_is_short() {
        use super::hardware_advice;
        const GB: u64 = 1024 * 1024 * 1024;
        assert_eq!(hardware_advice(None, 2), None);
        assert_eq!(hardware_advice(Some(16 * GB), 2), None);
        assert_eq!(hardware_advice(Some(12 * GB), 8), None);
        let a = hardware_advice(Some(8 * GB), 8).unwrap();
        assert!(a.starts_with("This computer has 8 GB of memory"), "{a}");
        assert!(
            a.contains("slow here") && a.contains("under Settings"),
            "{a}"
        );
        assert!(!a.contains("processor core"), "{a}");
        let b = hardware_advice(Some(4 * GB), 2).unwrap();
        assert!(
            b.contains("With 2 processor cores, expect replies to take minutes"),
            "{b}"
        );
        let c = hardware_advice(Some(4 * GB), 1).unwrap();
        assert!(c.contains("With 1 processor core,"), "{c}");
        // The probe itself does not fail where it is known to work.
        #[cfg(target_os = "linux")]
        assert!(super::memory_bytes().is_some_and(|m| m > 256 * 1024 * 1024));
    }
}

#[cfg(test)]
mod server_tests {
    use super::*;

    /// AS-83: one conversation, a capped context, and room left on the GPU.
    #[test]
    fn the_server_is_started_small() {
        let a = server_args(8080).join(" ");
        assert!(a.contains("--ctx-size 16384"), "{a}");
        assert!(a.contains("--parallel 1"), "{a}");
        assert!(a.contains("--fit-target 1536"), "{a}");
        assert!(a.contains("--host 127.0.0.1 --port 8080"), "{a}");
    }

    /// AS-83: a record is a leftover only when the Pixtorium that wrote
    /// it is gone; another running Pixtorium keeps its server.
    #[test]
    fn only_a_gone_pixtoriums_server_is_a_leftover() {
        let dir = tempfile::tempdir().unwrap();
        let me = std::process::id();
        std::fs::write(dir.path().join(format!("llama-server-{me}.pid")), "11").unwrap();
        std::fs::write(dir.path().join("llama-server-777.pid"), "12").unwrap();
        std::fs::write(dir.path().join("llama-server-778.pid"), "13").unwrap();
        std::fs::write(dir.path().join("llama-server.pid"), "14").unwrap();
        std::fs::write(dir.path().join("llama-server.log"), "x").unwrap();
        let mut found: Vec<String> = leftovers(dir.path(), |p| p == 777)
            .into_iter()
            .map(|(_, pid)| pid)
            .collect();
        found.sort();
        assert_eq!(found, ["13", "14"]);
    }

    /// The server outlives the thread that asked for it (on Linux it is
    /// told to end with the thread that spawned it).
    #[cfg(unix)]
    #[test]
    fn a_tied_child_outlives_the_thread_that_asked() {
        let mut child = std::thread::spawn(|| {
            let mut c = Command::new("sleep");
            c.arg("30");
            spawn_tied(c).unwrap()
        })
        .join()
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(matches!(child.try_wait(), Ok(None)), "still running");
        CHILD.store(0, Ordering::Relaxed);
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {

    /// AS-83: ready, starting and running each have their line; the
    /// states with their own controls have none.
    #[test]
    fn each_model_state_has_its_line() {
        use super::Status;
        assert!(
            Status::Ready
                .line()
                .unwrap()
                .starts_with("Ready on this computer")
        );
        assert_eq!(Status::Starting.line(), Some("Starting the model…"));
        assert_eq!(Status::Running.line(), Some("Running on this computer"));
        assert_eq!(Status::Missing.line(), None);
        assert_eq!(Status::NoServer.line(), None);
    }

    /// AS-83: the state from what was found: no model is Missing whatever
    /// else; a held lock is Starting; a live server is Running; otherwise
    /// Ready, or NoServer when llama-server cannot be found.
    #[test]
    fn the_state_follows_what_was_found() {
        use super::{Status, decide};
        assert_eq!(decide(false, None, || true), Status::Missing);
        assert_eq!(decide(false, Some(true), || true), Status::Missing);
        assert_eq!(decide(true, None, || false), Status::Starting);
        assert_eq!(decide(true, Some(true), || false), Status::Running);
        assert_eq!(decide(true, Some(false), || true), Status::Ready);
        assert_eq!(decide(true, Some(false), || false), Status::NoServer);
    }

    /// UX-70: download failures are said in words, details after.
    #[test]
    fn download_failures_are_said_in_words() {
        use std::io::{Error, ErrorKind};
        let refused = download_problem(&ureq::Error::Io(Error::new(
            ErrorKind::ConnectionRefused,
            "Connection refused (os error 111)",
        )));
        assert!(
            refused
                .starts_with("Could not reach the download server. Check your internet connection"),
            "{refused}"
        );
        assert!(
            refused.ends_with("(Details: io: Connection refused (os error 111))"),
            "{refused}"
        );
        assert!(
            download_problem(&ureq::Error::HostNotFound)
                .starts_with("Could not find the download server")
        );
        assert!(download_problem(&ureq::Error::StatusCode(503)).contains("(HTTP 503)"));
        assert!(download_problem(&ureq::Error::Tls("x")).contains("secure connection"));
        let full = Error::new(ErrorKind::StorageFull, "No space left on device");
        assert!(
            transfer_problem(&full, true)
                .starts_with("Could not save the model: the disk is full.")
        );
        let reset = Error::new(ErrorKind::ConnectionReset, "reset");
        assert!(transfer_problem(&reset, false).starts_with("The download broke off."));
        // Nothing names an internal file.
        assert!(!refused.contains(".onnx"));
    }

    use super::*;

    #[test]
    fn folders_follow_the_platform_and_the_override() {
        // SAFETY: test-only, read immediately.
        unsafe { std::env::set_var("PIXTORIUM_DATA", "/tmp/pixtorium-data-test") };
        assert_eq!(
            data_dir().unwrap(),
            PathBuf::from("/tmp/pixtorium-data-test")
        );
        assert_eq!(
            models_dir().unwrap(),
            PathBuf::from("/tmp/pixtorium-data-test/models")
        );
        assert!(!model_ready());
        unsafe { std::env::remove_var("PIXTORIUM_DATA") };
    }
}
