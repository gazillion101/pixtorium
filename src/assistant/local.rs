//! The built-in model: Pixtorium Assistant 4B run by llama.cpp's `llama-server`,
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

/// A file a model needs: its name in the models folder, where it is
/// downloaded from (pinned to one revision), and its SHA-256, checked
/// after the download so a file changed upstream is never run. For a zip,
/// the URL is the zip's and the hash the file's inside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelFile {
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
}

/// A built-in model: its name, its files and its download in gigabytes.
#[derive(Debug, PartialEq)]
pub struct Builtin {
    pub name: &'static str,
    pub files: [ModelFile; 2],
    pub download_gb: f32,
}

/// The picture part of Pixtorium Assistant 4B, the base model's, the same
/// file in every version (AS-147).
const MMPROJ_4B: ModelFile = ModelFile {
    name: "mmproj-pixtorium-assistant-4b.gguf",
    url: "https://huggingface.co/pixtorium/pixtorium-assistant-4b/resolve/b0a18f3e814ba394252fe44776cb31f83c62be59/mmproj-pixtorium-assistant-4b.gguf",
    sha256: "64adfceb1413a74d56feeb5d984723069ddf7a9353ee1d9889d714023686a57b",
};

/// AS-135: the built-in model, Pixtorium Assistant 4B: Qwen3.5-4B
/// (Alibaba, Apache-2.0) tuned for Pixtorium's tools, prompt and editor
/// findings, published by Pixtorium (Apache-2.0); the picture part is the
/// base model's.
pub static ASSISTANT_4B: Builtin = Builtin {
    name: "Pixtorium Assistant 4B",
    files: [
        ModelFile {
            name: "pixtorium-assistant-4b-2026-12-11-Q4_K_M.gguf",
            url: "https://huggingface.co/pixtorium/pixtorium-assistant-4b/resolve/b0a18f3e814ba394252fe44776cb31f83c62be59/pixtorium-assistant-4b-Q4_K_M.gguf",
            sha256: "f27c80098c368594b9881787a7699dfd1f444d4db1581040fe70c101cfbb7d46",
        },
        MMPROJ_4B,
    ],
    download_gb: 3.0,
};

/// The picture part of Pixtorium Assistant 2B, the base model's, the same
/// file in every version (AS-147).
const MMPROJ_2B: ModelFile = ModelFile {
    name: "mmproj-pixtorium-assistant-2b.gguf",
    url: "https://huggingface.co/pixtorium/pixtorium-assistant-2b/resolve/deb3a7c33ea75c2dd2564d55cfc9347f1b83d407/mmproj-pixtorium-assistant-2b.gguf",
    sha256: "20f76264b25dac907da7b2624c5531bd99d357ea5b3becd033b2e2f89abd0fbd",
};

/// AS-138: the smaller built-in model, Pixtorium Assistant 2B: Qwen3.5-2B
/// (Alibaba, Apache-2.0) tuned for Pixtorium's tools, prompt and editor
/// findings, published by Pixtorium (Apache-2.0); the picture part is the
/// base model's.
pub static ASSISTANT_2B: Builtin = Builtin {
    name: "Pixtorium Assistant 2B",
    files: [
        ModelFile {
            name: "pixtorium-assistant-2b-2026-12-11-Q4_K_M.gguf",
            url: "https://huggingface.co/pixtorium/pixtorium-assistant-2b/resolve/deb3a7c33ea75c2dd2564d55cfc9347f1b83d407/pixtorium-assistant-2b-Q4_K_M.gguf",
            sha256: "08986ddf590f7b8a7d2ecc81d94bb98001212ecc4dea1c8a2fdc9926c637941b",
        },
        MMPROJ_2B,
    ],
    // 1,274,396,288 and 364,663,936 bytes.
    download_gb: 1.64,
};

/// AS-138: the built-in models, the larger first.
pub static BUILTIN: [&Builtin; 2] = [&ASSISTANT_4B, &ASSISTANT_2B];

fn builtin_files() -> impl Iterator<Item = &'static ModelFile> {
    BUILTIN.iter().flat_map(|b| b.files.iter())
}

/// An earlier built-in model: its name and files.
#[derive(Debug, PartialEq)]
pub struct Earlier {
    pub name: &'static str,
    pub files: [ModelFile; 2],
    /// AS-141: tuned on the short prompt, so it is sent it.
    pub tuned: bool,
}

/// AS-103, AS-135, AS-147: the earlier built-in models, newest first, each
/// still run where it was downloaded and the new one is not. An earlier
/// version of a built-in model keeps its name; its picture part, unchanged,
/// is the new version's file.
pub const EARLIER: [Earlier; 4] = [
    // Pixtorium Assistant 4B and 2B as first published (2026-11, 2026-12).
    Earlier {
        name: "Pixtorium Assistant 4B",
        files: [
            ModelFile {
                name: "pixtorium-assistant-4b-Q4_K_M.gguf",
                url: "https://huggingface.co/pixtorium/pixtorium-assistant-4b/resolve/3ff83126b625b359303e1de38b4193ccec49471f/pixtorium-assistant-4b-Q4_K_M.gguf",
                sha256: "f1d01aee552d6118e8223dbc306f2e065ad9524b2c64291407203e1100952033",
            },
            MMPROJ_4B,
        ],
        tuned: true,
    },
    Earlier {
        name: "Pixtorium Assistant 2B",
        files: [
            ModelFile {
                name: "pixtorium-assistant-2b-Q4_K_M.gguf",
                url: "https://huggingface.co/pixtorium/pixtorium-assistant-2b/resolve/d39d3329a697f81592d7059967c6bf93b4457795/pixtorium-assistant-2b-Q4_K_M.gguf",
                sha256: "7f307c8eda21fd93cc8e4db10cc5c99db296f51f4e49e3d36a4cc3c94b057e0d",
            },
            MMPROJ_2B,
        ],
        tuned: true,
    },
    // Qwen3-VL 4B Instruct, Qwen's own GGUF conversion.
    Earlier {
        name: "Qwen3-VL 4B",
        files: [
            ModelFile {
                name: "Qwen3VL-4B-Instruct-Q4_K_M.gguf",
                url: "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF/resolve/1cd86afb9a95c410a6038ab3b40d8b578c892266/Qwen3VL-4B-Instruct-Q4_K_M.gguf",
                sha256: "66358cb18bb6b3b1b6675aa412c7a88ef01d228f481184d13668e5201c730a0a",
            },
            ModelFile {
                name: "mmproj-Qwen3VL-4B-Instruct-Q8_0.gguf",
                url: "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF/resolve/1cd86afb9a95c410a6038ab3b40d8b578c892266/mmproj-Qwen3VL-4B-Instruct-Q8_0.gguf",
                sha256: "30ba2c7dd3127a4561b6cba9d13d0f711c91bdb38742e2f56d73c8cb596bd06d",
            },
        ],
        tuned: false,
    },
    // Gemma 4 E4B, official GGUF conversions by ggml-org.
    Earlier {
        name: "Gemma 4 E4B",
        files: [
            ModelFile {
                name: "gemma-4-E4B-it-Q4_0.gguf",
                url: "https://huggingface.co/ggml-org/gemma-4-E4B-it-GGUF/resolve/a69f018d7678a2b9f5e705f8903d6fb29b9b25dc/gemma-4-E4B-it-Q4_0.gguf",
                sha256: "a555b900214b477d8880e7832e0b8925e139b0159640036b09fe472b6f2097f2",
            },
            ModelFile {
                name: "mmproj-gemma-4-E4B-it-Q8_0.gguf",
                url: "https://huggingface.co/ggml-org/gemma-4-E4B-it-GGUF/resolve/a69f018d7678a2b9f5e705f8903d6fb29b9b25dc/mmproj-gemma-4-E4B-it-Q8_0.gguf",
                sha256: "197f49a93027f9843772bd24a6a9e0be2a32a788de5a3def330e9c585d86edd1",
            },
        ],
        tuned: false,
    },
];

fn earlier_files() -> impl Iterator<Item = &'static ModelFile> {
    EARLIER.iter().flat_map(|e| e.files.iter())
}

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

fn files_in(dir: &Path, files: &[ModelFile]) -> bool {
    files.iter().all(|f| dir.join(f.name).is_file())
}

fn files_here(files: &[ModelFile]) -> bool {
    models_dir().is_some_and(|d| files_in(&d, files))
}

/// Deletes the built-in models' files (both, and the earlier models'),
/// stopping the server first; the bytes freed.
pub fn remove_model() -> u64 {
    shutdown();
    // AS-109: its readings of the prompt go with it.
    let readings = super::prefix::dir().map_or(0, |d| super::prefix::remove_all(&d, None));
    let Some(d) = models_dir() else {
        return readings;
    };
    readings + remove_in(&d, all_files())
}

/// Every file of a built-in model, earlier ones included.
fn all_files() -> impl Iterator<Item = &'static ModelFile> {
    builtin_files().chain(earlier_files())
}

/// Deletes `files` from `dir`; the bytes freed.
pub fn remove_in<'a>(dir: &Path, files: impl Iterator<Item = &'a ModelFile>) -> u64 {
    let mut freed = 0;
    for f in files {
        let p = dir.join(f.name);
        if let Ok(m) = std::fs::metadata(&p)
            && std::fs::remove_file(&p).is_ok()
        {
            freed += m.len();
        }
    }
    freed
}

/// The bytes the built-in models' files (earlier ones included) take.
pub fn bytes_here() -> u64 {
    models_dir().map_or(0, |d| bytes_here_in(&d))
}

/// The bytes the built-in models' files take in `dir`, a file two versions
/// share (AS-147) once.
fn bytes_here_in(dir: &Path) -> u64 {
    let mut seen = Vec::new();
    all_files()
        .filter(|f| {
            let new = !seen.contains(&f.name);
            seen.push(f.name);
            new
        })
        .filter_map(|f| std::fs::metadata(dir.join(f.name)).ok())
        .map(|m| m.len())
        .sum()
}

/// AS-138: the built-in model wanted for `choice` on a computer with
/// `memory` bytes: Automatic takes the 2B below [`COMFORTABLE_MEMORY`],
/// else (or when the memory is not known) the 4B.
pub fn wanted(choice: super::BuiltinChoice, memory: Option<u64>) -> &'static Builtin {
    use super::BuiltinChoice as C;
    match choice {
        C::Assistant4B => &ASSISTANT_4B,
        C::Assistant2B => &ASSISTANT_2B,
        C::Automatic if memory.is_some_and(|m| m < COMFORTABLE_MEMORY) => &ASSISTANT_2B,
        C::Automatic => &ASSISTANT_4B,
    }
}

/// The model that runs: a built-in one or an earlier one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Runs {
    Builtin(&'static Builtin),
    Earlier(&'static Earlier),
}

impl Runs {
    pub fn name(self) -> &'static str {
        match self {
            Runs::Builtin(b) => b.name,
            Runs::Earlier(e) => e.name,
        }
    }

    pub fn files(self) -> &'static [ModelFile; 2] {
        match self {
            Runs::Builtin(b) => &b.files,
            Runs::Earlier(e) => &e.files,
        }
    }
}

/// AS-138, AS-103: what runs, from the choice, the memory and which files
/// are here (`here`): the wanted built-in model; else the other built-in
/// one; else an earlier model, an earlier version of the wanted one first
/// (AS-147), then the newest; else nothing.
pub fn runs_with(
    choice: super::BuiltinChoice,
    memory: Option<u64>,
    here: impl Fn(&[ModelFile]) -> bool,
) -> Option<Runs> {
    let want = wanted(choice, memory);
    let other = BUILTIN.iter().copied().filter(|b| !std::ptr::eq(*b, want));
    std::iter::once(want)
        .chain(other)
        .find(|b| here(&b.files))
        .map(Runs::Builtin)
        .or_else(|| {
            let same = EARLIER.iter().filter(|e| e.name == want.name);
            let rest = EARLIER.iter().filter(|e| e.name != want.name);
            same.chain(rest).find(|e| here(&e.files)).map(Runs::Earlier)
        })
}

/// AS-81, AS-138: the memory advice is about the 4B only, so it is given
/// when the 4B is the model wanted: on a computer short of memory, when the
/// person chose it.
pub fn advice_applies(choice: super::BuiltinChoice, memory: Option<u64>) -> bool {
    std::ptr::eq(wanted(choice, memory), &ASSISTANT_4B)
}

/// AS-138: the built-in model chosen in the settings (the app sets it).
static CHOICE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn set_choice(c: super::BuiltinChoice) {
    let i = super::BuiltinChoice::ALL
        .iter()
        .position(|x| *x == c)
        .unwrap_or(0);
    CHOICE.store(i as u8, Ordering::Relaxed);
}

pub fn choice() -> super::BuiltinChoice {
    super::BuiltinChoice::ALL
        .get(CHOICE.load(Ordering::Relaxed) as usize)
        .copied()
        .unwrap_or_default()
}

/// This computer's memory, read once (`PIXTORIUM_HARDWARE` decides, as for
/// the hardware survey, in tests).
pub fn this_memory() -> Option<u64> {
    if std::env::var_os("PIXTORIUM_HARDWARE").is_some() {
        return crate::hardware::detect()
            .ram_total_mib
            .map(|m| m * 1024 * 1024);
    }
    static FOUND: OnceLock<Option<u64>> = OnceLock::new();
    *FOUND.get_or_init(memory_bytes)
}

/// AS-138: the built-in model wanted here, now.
pub fn wanted_here() -> &'static Builtin {
    wanted_for(choice())
}

/// AS-138: the built-in model wanted here for `choice`.
pub fn wanted_for(choice: super::BuiltinChoice) -> &'static Builtin {
    wanted(choice, this_memory())
}

/// Whether `files` are all in the models folder (tests may pretend an
/// earlier model is the only one there).
fn here(files: &[ModelFile]) -> bool {
    match PRETEND_EARLIER.load(Ordering::Relaxed) {
        0 => files_here(files),
        n => EARLIER.get(n - 1).is_some_and(|e| e.files == *files),
    }
}

/// The model that runs here now, if one is downloaded.
pub fn runs() -> Option<Runs> {
    runs_for(choice())
}

/// The model that runs here for `choice`, if one is downloaded.
pub fn runs_for(choice: super::BuiltinChoice) -> Option<Runs> {
    runs_with(choice, this_memory(), here)
}

/// Is a built-in model there (or an earlier one, AS-103)?
pub fn model_ready() -> bool {
    !PRETEND_MISSING.load(Ordering::Relaxed) && runs().is_some()
}

/// How a request ends when it needs the built-in model and none is
/// downloaded, after the model's name. An agent reads it; the panel keeps
/// the question and offers the download instead (AS-139).
const NOT_DOWNLOADED: &str = " is not downloaded yet: download it in the Assistant panel.";

/// AS-140: said when the program that runs the built-in model is not in
/// this copy of Pixtorium: every package has it, so the copy is damaged.
pub const NO_SERVER: &str = crate::i18n::n_(
    "The assistant cannot start: the part of Pixtorium that runs it is missing. Install Pixtorium again to put it back.",
);

/// AS-139: whether `error` says the built-in model is not downloaded.
pub fn says_not_downloaded(error: &str) -> bool {
    error.ends_with(NOT_DOWNLOADED)
}

/// What a request says when the model wanted here is not downloaded.
fn not_downloaded() -> String {
    format!("{}{NOT_DOWNLOADED}", wanted_here().name)
}

#[cfg(test)]
pub fn ensure_running_error_for_test() -> String {
    not_downloaded()
}

static PRETEND_MISSING: AtomicBool = AtomicBool::new(false);

/// For tests of the panel: act as if no built-in model were downloaded.
#[doc(hidden)]
pub fn pretend_missing_for_test(on: bool) {
    PRETEND_MISSING.store(on, Ordering::Relaxed);
}

/// AS-103, AS-138: the model that runs for `choice` in place of the one
/// wanted, which is not downloaded; the panel offers the wanted one.
pub fn runs_instead(choice: super::BuiltinChoice) -> Option<Runs> {
    runs_for(choice).filter(|r| *r != Runs::Builtin(wanted_for(choice)))
}

/// Tests: act as if `EARLIER[i]` were downloaded and no built-in model
/// (`None`: look at the folder).
pub static PRETEND_EARLIER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn pretend_earlier_for_test(i: Option<usize>) {
    PRETEND_EARLIER.store(i.map_or(0, |i| i + 1), Ordering::Relaxed);
}

/// The name and files of the model that runs (the wanted one when none is
/// downloaded).
pub fn running_model() -> (&'static str, &'static [ModelFile; 2]) {
    match runs() {
        Some(r) => (r.name(), r.files()),
        None => {
            let w = wanted_here();
            (w.name, &w.files)
        }
    }
}

/// AS-103: once a built-in model is here, the earlier ones' files go.
pub fn remove_earlier() {
    if let Some(d) = models_dir() {
        remove_earlier_in(&d);
    }
}

fn remove_earlier_in(dir: &Path) {
    if BUILTIN.iter().any(|b| files_in(dir, &b.files)) {
        // AS-147: a file the built-in models still use stays.
        for f in earlier_files().filter(|f| builtin_files().all(|b| b.name != f.name)) {
            let _ = std::fs::remove_file(dir.join(f.name));
        }
    }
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
            Status::Ready => Some(crate::i18n::n_(
                "Ready on this computer; it starts when you ask (a few seconds the first time)",
            )),
            Status::Starting => Some(crate::i18n::n_("Starting the model…")),
            Status::Running => Some(crate::i18n::n_("Running on this computer")),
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

/// Downloads the files of the built-in model `model` that are missing; the
/// other built-in model stays (AS-138), the earlier ones go.
pub fn download(model: &Builtin, progress: &Progress) -> Result<(), String> {
    download_with(model, &[], progress)
}

/// AS-149: [`download`], and the files `also` (the finding models) in the
/// same download, under one progress.
pub fn download_with(
    model: &Builtin,
    also: &[ModelFile],
    progress: &Progress,
) -> Result<(), String> {
    let mut files: Vec<ModelFile> = model.files.to_vec();
    files.extend_from_slice(also);
    download_files(&files, progress)?;
    remove_earlier();
    Ok(())
}

/// AS-149: what the built-in model's download is, said before it starts:
/// its size in all (with the finding models where they come along, of
/// `finding_mb` megabytes), and that it then works without internet.
pub fn offer(show: bool, model: &Builtin, finding_mb: u32) -> String {
    use crate::i18n::tl_args;
    if finding_mb == 0 {
        tl_args(
            show,
            "{model} runs on this computer: private, free, no account, and without internet once it is here. It needs a one-time download of about {gb} GB.",
            &[
                ("model", &model.name),
                ("gb", &format!("{:.1}", model.download_gb)),
            ],
        )
    } else {
        let gb = model.download_gb + finding_mb as f32 / 1000.0;
        tl_args(
            show,
            "{model} runs on this computer: private, free, no account, and without internet once it is here. It needs a one-time download of about {gb} GB in all: the assistant, and the models that find things in a picture.",
            &[("model", &model.name), ("gb", &format!("{gb:.1}"))],
        )
    }
}

/// AS-149: the bytes the download of `model` (and `finding_mb` megabytes
/// of finding models) takes on the disk.
pub fn download_bytes(model: &Builtin, finding_mb: u32) -> u64 {
    (model.download_gb as f64 * 1e9) as u64 + finding_mb as u64 * 1_000_000
}

/// AS-149: what is said in place of starting a download of `need` bytes
/// that the disk has no room for (`free` bytes; unknown is no problem). A
/// little room is left over, as a disk filled to the last byte is trouble.
pub fn no_room(show: bool, need: u64, free: Option<u64>) -> Option<String> {
    const SPARE: u64 = 300_000_000;
    let free = free?;
    (free < need + SPARE).then(|| {
        crate::i18n::tl_args(
            show,
            "This needs about {need} GB of disk space, and {free} GB is free here. Free some space, then download.",
            &[
                ("need", &format!("{:.1}", need as f64 / 1e9)),
                ("free", &format!("{:.1}", free as f64 / 1e9)),
            ],
        )
    })
}

/// AS-149: the free bytes of the disk the models are kept on (unknown
/// where the system will not say).
pub fn free_space() -> Option<u64> {
    let mut dir = models_dir()?;
    // The folder may not be made yet: the disk is its nearest parent's.
    while !dir.exists() {
        dir = dir.parent()?.to_path_buf();
    }
    free_space_of(&dir)
}

#[cfg(unix)]
fn free_space_of(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut v: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is a NUL-terminated string and `v` is a statvfs the
    // call fills in.
    if unsafe { libc::statvfs(path.as_ptr(), &mut v) } != 0 {
        return None;
    }
    // The fields' widths differ between systems (32 bits on macOS).
    #[allow(clippy::unnecessary_cast)]
    let free = v.f_bavail as u64 * v.f_frsize as u64;
    Some(free)
}

#[cfg(windows)]
fn free_space_of(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is a NUL-terminated UTF-16 path and `free` is where
    // the call writes the bytes free to this user.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(free)
}

/// Downloads the `files` missing from the models folder (a partial file
/// is fetched again), each checked against its SHA-256 before it is put
/// in place. Blocking; run it on a worker thread.
pub fn download_files(files: &[ModelFile], progress: &Progress) -> Result<(), String> {
    let dir = models_dir().ok_or("no place to keep models (HOME is not set)")?;
    download_into(&dir, files, progress)
}

/// [`download_files`] into `dir`.
fn download_into(dir: &Path, files: &[ModelFile], progress: &Progress) -> Result<(), String> {
    let dir = dir.to_path_buf();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(30)))
        .build()
        .into();
    // Sizes first, for one progress bar.
    let mut total = 0u64;
    let missing: Vec<&ModelFile> = files
        .iter()
        .filter(|f| !dir.join(f.name).is_file())
        .collect();
    let mut sized: Vec<&str> = Vec::new();
    for f in &missing {
        if sized.contains(&f.url) {
            continue;
        }
        sized.push(f.url);
        if let Ok(r) = agent.head(f.url).call() {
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
    for f in missing {
        if f.url.ends_with(".zip") {
            if zips_done.contains(&f.url) {
                continue;
            }
            zips_done.push(f.url);
            let part = dir.join(format!("{}.zip.part", f.name));
            fetch(&agent, f.url, &part, progress)?;
            let wanted: Vec<&ModelFile> = files.iter().filter(|w| w.url == f.url).collect();
            let r = extract(&part, &dir, &wanted);
            let _ = std::fs::remove_file(&part);
            r?;
            continue;
        }
        // OM-1: a model's files may sit in a folder of their own.
        if let Some(parent) = dir.join(f.name).parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let part = dir.join(format!("{}.part", f.name));
        fetch(&agent, f.url, &part, progress)?;
        if let Err(e) = verify(&part, f) {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        std::fs::rename(&part, dir.join(f.name)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The SHA-256 of a file, as lowercase hex.
pub fn sha256_of(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// AS-96: the downloaded `path` is the file `f` names, byte for byte.
fn verify(path: &Path, f: &ModelFile) -> Result<(), String> {
    let got = sha256_of(path).map_err(|e| transfer_problem(&e, true))?;
    if got == f.sha256 {
        Ok(())
    } else {
        Err(format!(
            "The downloaded {} is not the file Pixtorium expects (it may have been changed where it is published), so it was not kept. Try again later. (Details: SHA-256 {got}, expected {})",
            f.name, f.sha256
        ))
    }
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
            return Err(crate::i18n::en_args("Download canceled.", &[]));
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
/// a downloaded zip into `dir`, each checked against its SHA-256.
fn extract(zip_path: &Path, dir: &Path, wanted: &[&ModelFile]) -> Result<(), String> {
    let f = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("bad download: {e}"))?;
    for k in 0..z.len() {
        let mut e = z.by_index(k).map_err(|e| e.to_string())?;
        let Ok(full) = e.name() else { continue };
        let name = full.rsplit('/').next().unwrap_or("").to_string();
        if let Some(w) = wanted.iter().find(|w| w.name == name) {
            let tmp = dir.join(format!("{name}.part"));
            let mut out = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
            std::io::copy(&mut e, &mut out).map_err(|e| e.to_string())?;
            drop(out);
            if let Err(e) = verify(&tmp, w) {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
            std::fs::rename(&tmp, dir.join(&name)).map_err(|e| e.to_string())?;
        }
    }
    match wanted.iter().find(|w| !dir.join(w.name).is_file()) {
        Some(w) => Err(format!("the download did not contain {}", w.name)),
        None => Ok(()),
    }
}

/// A running llama-server.
pub struct Server {
    child: Child,
    pub port: u16,
    /// AS-138: the model file it runs, so a server of a model no longer
    /// chosen is replaced.
    model: &'static str,
    /// AS-109: the fixed prompt this server holds a reading of (a hash of
    /// the system prompt and the tools), once prepared.
    prepared: Option<u64>,
}

impl Drop for Server {
    fn drop(&mut self) {
        #[cfg(unix)]
        untie(self.child.id());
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
        hidden("tasklist")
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
        let list = hidden("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        if list.contains("llama-server") {
            let _ = hidden("taskkill").args(["/PID", pid, "/F"]).status();
        }
    }
}

/// The context, in tokens: the tools and a picture need about 16k. One
/// conversation at a time (one slot), so the memory llama.cpp sets aside
/// for it stays small and the GPU keeps room for the window.
pub const CONTEXT: u32 = 16384;
/// The GPU memory, in MiB, llama.cpp leaves free when it fits the model.
pub const GPU_MARGIN_MIB: u32 = 1536;

/// llama-server's arguments after the model files; `readings`: the folder
/// it saves and loads readings of the prompt in (AS-109).
fn server_args(port: u16, extra_margin_mib: u32, readings: Option<&Path>) -> Vec<String> {
    let mut args: Vec<String> = [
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
        &(GPU_MARGIN_MIB + extra_margin_mib).to_string(),
        // No thinking: answers come in seconds, and tool use does not
        // need it.
        "--reasoning",
        "off",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    if let Some(d) = readings {
        args.push("--slot-save-path".into());
        args.push(d.display().to_string());
    }
    args
}

/// The running servers' process ids (the model server and the picture
/// server), for the signal handler (0: a free place).
#[cfg(unix)]
static CHILDREN: [std::sync::atomic::AtomicI32; 4] =
    [const { std::sync::atomic::AtomicI32::new(0) }; 4];

/// Forgets a server that ended (its process id may be given to another
/// program).
#[cfg(unix)]
pub(super) fn untie(pid: u32) {
    for c in &CHILDREN {
        let _ = c.compare_exchange(pid as i32, 0, Ordering::Relaxed, Ordering::Relaxed);
    }
}

/// SIGTERM, SIGINT or SIGHUP to Pixtorium: the server goes too, then the
/// signal does what it would have done.
#[cfg(unix)]
extern "C" fn on_signal(sig: libc::c_int) {
    // SAFETY: kill, signal and raise are async-signal-safe.
    unsafe {
        for c in &CHILDREN {
            let pid = c.load(Ordering::Relaxed);
            if pid > 0 {
                libc::kill(pid, libc::SIGTERM);
            }
        }
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
}

/// Makes sure the server ends with Pixtorium however Pixtorium ends.
#[cfg(unix)]
fn tie_to_this_process(child: &Child) {
    let pid = child.id() as i32;
    for c in &CHILDREN {
        if c.compare_exchange(0, pid, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            break;
        }
    }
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
pub(super) fn spawn_tied(mut cmd: Command) -> std::io::Result<Child> {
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
        no_console(&mut cmd);
        let child = cmd.spawn()?;
        tie_to_this_process(&child);
        Ok(child)
    }
}

/// A command whose program runs without a console window on Windows.
#[cfg(windows)]
fn hidden(program: &str) -> Command {
    let mut c = Command::new(program);
    no_console(&mut c);
    c
}

/// OM-33: on Windows a server (a console program) is started without a
/// console window of its own, which would flash up over the editor.
pub(super) fn no_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Asks the manager for the assistant: unloads the picture model when it is
/// in the way, and returns how many MiB more than the usual margin llama.cpp
/// is to keep free (the assistant is squeezed: fewer layers on the card).
fn make_room_for_assistant() -> u32 {
    use crate::resources;
    let free = crate::hardware::best_free_mib();
    let Ok(mut m) = resources::shared().lock() else {
        return 0;
    };
    // The manager's lock is held: the picture server is ended without
    // touching it again (`stop_server`; `stop` would wait for this lock).
    plan_assistant(&mut m, free, &mut super::generator::stop_server)
}

/// [`make_room_for_assistant`] on a manager given: for tests.
fn plan_assistant(
    m: &mut crate::resources::Manager,
    free: Option<u64>,
    stop_generator: &mut dyn FnMut(),
) -> u32 {
    use crate::resources::{self, Decision, Note, Part};
    let Some(free) = free else {
        return 0;
    };
    let mut unload_all = |unload: &[&'static str], m: &mut resources::Manager| {
        for id in unload {
            if *id == resources::GENERATOR.id {
                stop_generator();
                resources::say(Note::GeneratorUnloaded);
            }
            m.unloaded(id);
        }
    };
    match m.request(resources::ASSISTANT, free) {
        Decision::Grant { mib } => {
            m.loaded_as(resources::ASSISTANT, mib);
            0
        }
        Decision::MakeRoom { unload, mib } => {
            unload_all(&unload, m);
            m.loaded_as(resources::ASSISTANT, mib);
            0
        }
        Decision::Squeeze { unload, mib } => {
            unload_all(&unload, m);
            m.loaded_as(resources::ASSISTANT, mib);
            resources::say(Note::Squeezed(Part::Assistant));
            // llama.cpp fits itself to what is free, less its own margin,
            // which is the room the manager counted: no more is held back
            // (adding the shortfall again left it 2 x free - 8.8 GB, and
            // nothing at all on a card with 4.3 GB free).
            0
        }
        // llama.cpp fits itself to what is free, down to the processor.
        Decision::Processor(why) => {
            resources::say(Note::OnProcessor(Part::Assistant, why));
            0
        }
    }
}

/// Starts llama-server with the model and waits until it answers;
/// `extra_margin_mib` more graphics memory than usual is left free.
pub fn start(server: &Path, models: &Path, extra_margin_mib: u32) -> Result<Server, String> {
    stop_leftover();
    let port = free_port().ok_or("no free port")?;
    let log = data_dir().map(|d| d.join("llama-server.log"));
    let stderr = log
        .as_ref()
        .and_then(|p| std::fs::File::create(p).ok())
        .map(Stdio::from)
        .unwrap_or_else(Stdio::null);
    let (_, files) = running_model();
    let mut cmd = Command::new(server);
    cmd.arg("-m")
        .arg(models.join(files[0].name))
        .arg("--mmproj")
        .arg(models.join(files[1].name))
        .args(server_args(
            port,
            extra_margin_mib,
            super::prefix::dir()
                .filter(|d| std::fs::create_dir_all(d).is_ok())
                .as_deref(),
        ))
        .stdout(Stdio::null())
        .stderr(stderr);
    let child = spawn_tied(cmd).map_err(|e| format!("cannot start {}: {e}", server.display()))?;
    if let Some(pidfile) = pid_file() {
        let _ = std::fs::write(pidfile, child.id().to_string());
    }
    let mut s = Server {
        child,
        port,
        model: files[0].name,
        prepared: None,
    };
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
    // AS-138: a server of a model no longer chosen (or downloaded since)
    // makes way for the one that runs now.
    if guard
        .as_ref()
        .is_some_and(|s| s.model != running_model().1[0].name)
    {
        *guard = None;
        forget_on_card();
    }
    if let Some(port) = running_port(&mut guard) {
        return Ok(port);
    }
    if !model_ready() {
        return Err(not_downloaded());
    }
    let Some(server) = find_server() else {
        // AS-140: a person is told what to do, in their words; where the
        // program was looked for is for whoever builds Pixtorium.
        eprintln!(
            "llama-server was not found beside Pixtorium, in the data folder's llama/ or on PATH (a development build: scripts/package.py dev)"
        );
        return Err(crate::i18n::en_args(NO_SERVER, &[]));
    };
    // OM-27: the card's memory has one owner: unload the picture model if it
    // holds what the assistant needs.
    let extra_margin = make_room_for_assistant();
    let s = start(
        &server,
        &models_dir().ok_or("no models folder")?,
        extra_margin,
    )?;
    let port = s.port;
    *guard = Some(s);
    Ok(port)
}

/// AS-109: before a request to the server at `port`, has it hold its
/// reading of the request's fixed prompt: loaded when saved before, else
/// read once and saved. Done once a server and prompt; anything that goes
/// wrong leaves the request to be read in full.
pub fn prepare_prefix(
    port: u16,
    turns: &[super::provider::Turn],
    tools: &[super::provider::ToolDef],
) -> bool {
    use std::hash::{Hash, Hasher};
    // AS-128: one reading at a time (the start's and a request's).
    static PREPARING: Mutex<()> = Mutex::new(());
    let _one = PREPARING.lock();
    let Some(super::provider::Turn::System(system)) = turns.first() else {
        return false;
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    system.hash(&mut h);
    for t in tools {
        (&t.name, &t.description, t.schema.to_string()).hash(&mut h);
    }
    let wanted = h.finish();
    let done = |g: &Option<Server>| {
        g.as_ref()
            .is_some_and(|s| s.port == port && s.prepared == Some(wanted))
    };
    if shared().lock().map_or(true, |g| done(&g)) {
        return true;
    }
    let Some(dir) = super::prefix::dir() else {
        return false;
    };
    let root = format!("http://127.0.0.1:{port}");
    let mut call = |path: &str, body: Option<&serde_json::Value>| {
        let secs = if path == "/completion" {
            super::provider::LOCAL_REPLY_SECS
        } else {
            20
        };
        super::provider::call_json_within(&format!("{root}{path}"), &[], body, secs)
    };
    let outcome = super::prefix::prepare(&mut call, &dir, running_model().1[0].name, turns, tools);
    if let super::prefix::Outcome::Failed(e) = &outcome {
        eprintln!("the prompt's reading was not kept: {e}");
    }
    // Tried once a server and prompt, whatever came of it.
    if let Ok(mut g) = shared().lock()
        && let Some(s) = g.as_mut()
        && s.port == port
    {
        s.prepared = Some(wanted);
    }
    matches!(
        outcome,
        super::prefix::Outcome::Loaded | super::prefix::Outcome::Saved
    )
}

/// AS-128: the fingerprint of what the built-in model reads first on the
/// short prompt: the prompt, its tools and the model's file.
pub fn prompt_stamp() -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(running_model().1[0].name.as_bytes());
    h.update([0]);
    h.update(super::short::dump().as_bytes());
    h.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// AS-128: where the fingerprint of the last reading made is kept.
fn stamp_file(dir: &Path) -> PathBuf {
    dir.join("prepared.txt")
}

/// AS-128: whether the reading in `dir` was made for `stamp` (and is still
/// there: removing the model removes the readings, not the fingerprint).
pub fn prepared_for(dir: &Path, stamp: &str) -> bool {
    let kept = std::fs::read_dir(dir).is_ok_and(|mut d| {
        d.any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().ends_with(".bin")))
    });
    kept && std::fs::read_to_string(stamp_file(dir)).is_ok_and(|s| s.trim() == stamp)
}

/// AS-141: whether the built-in model that runs here was tuned on the
/// short prompt: the built-in models are, and their earlier versions
/// (AS-147); the earlier models of AS-103 are not.
pub fn tuned() -> bool {
    match runs() {
        Some(Runs::Earlier(e)) => e.tuned,
        _ => true,
    }
}

/// AS-128, AS-141: whether the built-in model is the one that will answer
/// with the short prompt, so its reading is made ahead: the built-in model
/// chosen, or Automatic where no Ollama has a model for it (`ollama` looks,
/// only when asked), and the short prompt set or the model tuned on it.
pub fn warms(provider: &str, short: bool, tuned: bool, ollama: impl FnOnce() -> bool) -> bool {
    (short || tuned)
        && match provider {
            "local" => true,
            "auto" => !ollama(),
            _ => false,
        }
}

/// [`warm_up`] where [`warms`] says so for these settings.
pub fn warm_up_for(provider: &str, ollama_url: &str, short: bool) {
    if !model_ready() || find_server().is_none() {
        return;
    }
    let ollama = || {
        super::provider::ollama_models(ollama_url)
            .and_then(|(i, l)| super::provider::pick_gemma(&i, &l))
            .is_some()
    };
    if warms(provider, short, tuned(), ollama) {
        warm_up();
    }
}

/// AS-128: at the start, with the built-in model on the short prompt: when
/// the prompt or the model is new, the model is started and reads and saves
/// the prompt now, before the person asks. Nothing starts otherwise.
pub fn warm_up() {
    if !model_ready() || find_server().is_none() {
        return;
    }
    let Some(dir) = super::prefix::dir() else {
        return;
    };
    let stamp = prompt_stamp();
    if prepared_for(&dir, &stamp) {
        return;
    }
    let Ok(port) = ensure_running() else {
        return;
    };
    let defs = super::parse_tools(&serde_json::json!({"tools": crate::mcp::tool_list()}));
    let turns = [super::provider::Turn::System(super::short::system())];
    if prepare_prefix(port, &turns, &super::short::fixed_tools(&defs)) {
        let _ = std::fs::write(stamp_file(&dir), &stamp);
    }
}

/// Stops the built-in model (on exit, to make room, or as its files go),
/// and takes it off the manager's list (OM-33).
pub fn shutdown() {
    if let Ok(mut g) = shared().lock() {
        *g = None;
    }
    forget_on_card();
}

/// The port of the server when it is still running; a server that ended
/// (it crashed) is forgotten, and what it held on the card is free (OM-33).
fn running_port(server: &mut Option<Server>) -> Option<u16> {
    let s = server.as_mut()?;
    if matches!(s.child.try_wait(), Ok(None)) {
        return Some(s.port);
    }
    *server = None;
    forget_on_card();
    None
}

/// OM-33: the assistant holds nothing on the card any more.
fn forget_on_card() {
    if let Ok(mut m) = crate::resources::shared().lock() {
        m.unloaded(crate::resources::ASSISTANT.id);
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
        let out = hidden("powershell")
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

/// AS-81: below this much memory the 4B swaps and crawls (its weights and
/// the context take about 4 GB, the editor a few more; an 8 GB laptop
/// swaps). AS-138: 11 GB, so a computer sold with 12 GB (which reads as
/// about 11.5 GB) counts as enough.
pub const COMFORTABLE_MEMORY: u64 = 11 * 1024 * 1024 * 1024;

/// AS-81: what to tell the person before the download, if anything, for a
/// computer with `memory` bytes (None: unknown, nothing said) and `cores`.
pub fn hardware_advice(memory: Option<u64>, cores: usize) -> Option<String> {
    hardware_advice_in(false, memory, cores)
}

/// [`hardware_advice`] in the interface's language.
pub fn hardware_advice_shown(memory: Option<u64>, cores: usize) -> Option<String> {
    hardware_advice_in(true, memory, cores)
}

fn hardware_advice_in(show: bool, memory: Option<u64>, cores: usize) -> Option<String> {
    use crate::i18n::{tl, tl_args, tl_n};
    let gb = memory? as f64 / (1024.0 * 1024.0 * 1024.0);
    if memory? >= COMFORTABLE_MEMORY {
        return None;
    }
    let mut s = tl_args(
        show,
        "This computer has {gb} GB of memory; {model} needs about 6 GB free to run well, so it will be slow here.",
        &[("gb", &format!("{gb:.0}")), ("model", &ASSISTANT_4B.name)],
    );
    if cores < 4 {
        s.push(' ');
        s.push_str(&tl_n(
            show,
            "With {n} processor core, expect replies to take minutes.",
            "With {n} processor cores, expect replies to take minutes.",
            cores as u64,
            &[],
        ));
    }
    s.push(' ');
    s.push_str(tl(
        show,
        "Use Ollama on a stronger computer, or your own key with a hosted model, under Settings.",
    ));
    Some(s)
}

/// Tests that move the data folder (`PIXTORIUM_DATA`), or read the model
/// that runs, take this.
#[cfg(test)]
mod setup_tests {
    use super::*;

    /// AS-149: one number for the whole first download, and the word that
    /// it then works without internet.
    #[test]
    fn the_offer_says_the_whole_download_and_that_it_works_offline() {
        let alone = offer(false, &ASSISTANT_2B, 0);
        assert!(alone.contains("about 1.6 GB."), "{alone}");
        assert!(
            alone.contains("without internet once it is here"),
            "{alone}"
        );
        assert!(!alone.contains("find things"), "{alone}");
        let both = offer(false, &ASSISTANT_2B, 1000);
        assert!(both.contains("about 2.6 GB in all"), "{both}");
        assert!(
            both.contains("the models that find things in a picture"),
            "{both}"
        );
        assert!(both.contains("without internet once it is here"), "{both}");
        let bytes = download_bytes(&ASSISTANT_2B, 1000);
        assert!(bytes.abs_diff(2_640_000_000) < 1_000_000, "{bytes}");
    }

    /// AS-149: a disk without room is said before the download, not found
    /// out in the middle of it.
    #[test]
    fn a_full_disk_is_said_before_the_download() {
        let need = 2_640_000_000;
        let said = no_room(false, need, Some(1_900_000_000)).expect("no room");
        assert!(said.contains("about 2.6 GB"), "{said}");
        assert!(said.contains("1.9 GB is free"), "{said}");
        // Just enough is not enough: a little is left over.
        assert!(no_room(false, need, Some(need + 100_000_000)).is_some());
        assert!(no_room(false, need, Some(need + 400_000_000)).is_none());
        // Where the system does not say, the download is not held back.
        assert!(no_room(false, need, None).is_none());
    }

    #[test]
    fn the_disk_says_what_is_free() {
        let free = free_space_of(&std::env::temp_dir()).expect("free space");
        assert!(free > 0);
    }
}

#[cfg(test)]
static DATA_ENV: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod manager_tests {
    use super::*;
    use crate::resources::{self, MARGIN_MIB, Manager};

    /// OM-33: a server that ended (it crashed) is forgotten and taken off
    /// the manager's list; one still running is kept.
    #[cfg(unix)]
    #[test]
    fn a_crashed_server_is_taken_off_the_card() {
        let ended = Command::new("true").spawn().unwrap();
        let mut gone = Some(Server {
            child: ended,
            port: 9,
            model: "m.gguf",
            prepared: None,
        });
        std::thread::sleep(std::time::Duration::from_millis(200));
        crate::resources::shared()
            .lock()
            .unwrap()
            .loaded_as(crate::resources::ASSISTANT, 5800);
        assert_eq!(running_port(&mut gone), None);
        assert!(gone.is_none());
        assert!(
            !crate::resources::shared()
                .lock()
                .unwrap()
                .loaded()
                .contains(&"assistant")
        );
        let mut up = Some(Server {
            child: Command::new("sleep").arg("30").spawn().unwrap(),
            port: 9,
            model: "m.gguf",
            prepared: None,
        });
        assert_eq!(running_port(&mut up), Some(9));
    }

    /// OM-27: the assistant asking for the card while the picture model holds
    /// it unloads the picture model once, through the callback that does not
    /// take the manager's lock (calling `generator::stop` there waited for it
    /// for ever: found on 2026-11-11 by running the two models on one card).
    #[test]
    fn the_assistant_makes_room_without_waiting_on_its_own_lock() {
        let mut m = Manager::new(8 * 1024, MARGIN_MIB);
        m.loaded_as(resources::GENERATOR, 3300);
        let mut stopped = 0;
        // 8 GB card, the generator holds 3.3: 4.7 free: not room for 5.8.
        let extra = plan_assistant(&mut m, Some(4700), &mut || stopped += 1);
        assert_eq!(stopped, 1, "the picture model went");
        assert_eq!(extra, 0);
        assert_eq!(m.loaded(), ["assistant"]);
        // Nothing to unload when the card is free enough: not touched.
        let mut m2 = Manager::new(24 * 1024, MARGIN_MIB);
        let mut s2 = 0;
        plan_assistant(&mut m2, Some(20 * 1024), &mut || s2 += 1);
        assert_eq!(s2, 0);
        // A squeeze holds nothing more back than llama.cpp's own margin.
        let mut m3 = Manager::new(6 * 1024, MARGIN_MIB);
        assert_eq!(plan_assistant(&mut m3, Some(4336), &mut || s2 += 1), 0);
        assert_eq!(m3.loaded(), ["assistant"]);
        // No reading of the card: nothing decided.
        assert_eq!(plan_assistant(&mut m2, None, &mut || s2 += 1), 0);
    }
}

#[cfg(test)]
mod removal_tests {
    use super::*;

    /// AS-128: the start reads the prompt only when the last reading was
    /// made for another prompt or model, or is gone.
    #[test]
    fn the_start_reads_a_new_prompt_only() {
        // The model that runs is looked up in the data folder, which another
        // test moves for a moment.
        let _env = DATA_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let stamp = prompt_stamp();
        assert_eq!(stamp, prompt_stamp(), "the same on every start");
        assert!(!prepared_for(dir.path(), &stamp), "nothing read yet");
        std::fs::write(dir.path().join("abc.bin"), b"reading").unwrap();
        std::fs::write(stamp_file(dir.path()), &stamp).unwrap();
        assert!(prepared_for(dir.path(), &stamp));
        assert!(!prepared_for(dir.path(), "another prompt"));
        super::super::prefix::remove_all(dir.path(), None);
        assert!(!prepared_for(dir.path(), &stamp), "the reading was removed");
    }

    /// OM-30: removing deletes the files of a model only, and says how many
    /// bytes were freed.
    #[test]
    fn removing_a_models_files_frees_their_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let files = &ASSISTANT_4B.files;
        let (a, b) = (files[0], files[1]);
        std::fs::write(dir.path().join(a.name), vec![0u8; 1000]).unwrap();
        std::fs::write(dir.path().join(b.name), vec![0u8; 234]).unwrap();
        std::fs::write(dir.path().join("another-model.bin"), b"keep").unwrap();
        let freed = remove_in(dir.path(), files.iter());
        assert_eq!(freed, 1234);
        assert!(!dir.path().join(a.name).exists());
        assert!(dir.path().join("another-model.bin").exists(), "others stay");
        assert_eq!(remove_in(dir.path(), files.iter()), 0, "nothing left");
    }
}

#[cfg(test)]
mod hardware_tests {
    /// AS-81: the advice appears below 11 GB, names the memory and the
    /// cores, and is silent when the memory is unknown or enough.
    #[test]
    fn hardware_advice_is_given_only_when_memory_is_short() {
        use super::hardware_advice;
        const GB: u64 = 1024 * 1024 * 1024;
        assert_eq!(hardware_advice(None, 2), None);
        assert_eq!(hardware_advice(Some(16 * GB), 2), None);
        assert_eq!(hardware_advice(Some(11 * GB), 8), None);
        // A computer sold with 12 GB reads as a little less.
        assert_eq!(hardware_advice(Some(11 * GB + GB / 2), 8), None);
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

    /// AS-96: every model file is fetched from a fixed revision and has
    /// its SHA-256.
    #[test]
    fn every_model_file_is_pinned_and_hashed() {
        let all = all_files().chain(crate::ai::ALL.iter().flat_map(|s| s.files.iter()));
        for f in all {
            assert!(!f.url.contains("/resolve/main/"), "{}", f.url);
            // The denoise model is served from the site (deploy/README.md); its
            // SHA-256 pins the content, and a changed file is refused.
            assert!(
                f.url.contains("/resolve/")
                    || f.url.contains("/releases/v")
                    // A release asset of a tagged version (BiRefNet-matting).
                    || f.url.contains("/releases/download/v")
                    || f.url.starts_with("https://pixtorium.com/downloads/models/"),
                "{}",
                f.url
            );
            assert_eq!(f.sha256.len(), 64, "{}", f.name);
            assert!(
                f.sha256
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            );
        }
    }

    /// AS-96: a download that is not the expected file is refused and not
    /// kept; the expected one is put in place.
    #[test]
    fn a_download_with_the_wrong_hash_is_not_kept() {
        use std::io::{BufRead, BufReader};
        let body = b"model bytes".to_vec();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let sent = body.clone();
        std::thread::spawn(move || {
            for s in listener.incoming().flatten() {
                let mut s = s;
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    sent.len()
                );
                if !head.starts_with("HEAD") {
                    let _ = s.write_all(&sent);
                }
            }
        });
        let url: &'static str =
            Box::leak(format!("http://127.0.0.1:{port}/m.onnx").into_boxed_str());
        let dir = tempfile::tempdir().unwrap();
        let bad = ModelFile {
            name: "m.onnx",
            url,
            sha256: "0000000000000000000000000000000000000000000000000000000000000000",
        };
        let e = download_into(dir.path(), &[bad], &Progress::default()).unwrap_err();
        assert!(e.contains("is not the file Pixtorium expects"), "{e}");
        assert!(!dir.path().join("m.onnx").exists());
        assert!(!dir.path().join("m.onnx.part").exists());
        let want = {
            use sha2::{Digest, Sha256};
            Sha256::digest(&body)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        let good = ModelFile {
            sha256: Box::leak(want.into_boxed_str()),
            ..bad
        };
        download_into(dir.path(), &[good], &Progress::default()).unwrap();
        assert_eq!(std::fs::read(dir.path().join("m.onnx")).unwrap(), body);
        // OM-1: into a folder of its own.
        let nested = ModelFile {
            name: "sam/m.onnx",
            ..good
        };
        download_into(dir.path(), &[nested], &Progress::default()).unwrap();
        assert_eq!(std::fs::read(dir.path().join("sam/m.onnx")).unwrap(), body);
        // A known value.
        std::fs::write(dir.path().join("abc"), "abc").unwrap();
        assert_eq!(
            sha256_of(&dir.path().join("abc")).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// AS-83: one conversation, a capped context, and room left on the GPU.
    #[test]
    fn the_server_is_started_small() {
        let a = server_args(8080, 0, None).join(" ");
        assert!(a.contains("--ctx-size 16384"), "{a}");
        assert!(a.contains("--parallel 1"), "{a}");
        assert!(a.contains("--fit-target 1536"), "{a}");
        // OM-27: a squeezed assistant leaves more of the card free.
        assert!(
            server_args(8080, 2000, None)
                .join(" ")
                .contains("--fit-target 3536")
        );
        assert!(a.contains("--host 127.0.0.1 --port 8080"), "{a}");
        assert!(!a.contains("--slot-save-path"), "{a}");
    }

    /// AS-109: the server keeps its readings of the prompt in the folder.
    #[test]
    fn the_server_saves_readings_in_the_prompt_cache() {
        let a = server_args(8080, 0, Some(Path::new("/data/prompt-cache"))).join(" ");
        assert!(a.ends_with("--slot-save-path /data/prompt-cache"), "{a}");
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
        untie(child.id());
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
    /// AS-141: the reading is made ahead where the built-in model will
    /// answer with the short prompt: chosen, or Automatic with no Ollama
    /// model (looked for only then); never for another provider, nor for an
    /// earlier model on the full prompt.
    #[test]
    fn the_reading_is_made_ahead_for_the_built_in_model() {
        let never = || -> bool { panic!("Ollama is not asked") };
        assert!(warms("local", false, true, never));
        assert!(warms("local", true, false, never));
        assert!(!warms("local", false, false, never));
        assert!(warms("auto", false, true, || false));
        assert!(!warms("auto", false, true, || true));
        assert!(!warms("auto", false, false, never));
        assert!(!warms("openai", true, true, never));
        assert!(!warms("ollama", true, true, never));
    }

    /// AS-141: the built-in models were tuned on the short prompt and are
    /// sent it whatever the setting; an earlier model is not; any other
    /// provider follows the setting.
    #[test]
    fn a_tuned_model_is_sent_the_short_prompt() {
        use crate::assistant::provider::{Auto, Builtin, Provider, sends_short};
        pretend_earlier_for_test(None);
        if !matches!(runs(), Some(Runs::Earlier(_))) {
            assert!(tuned());
            assert!(Builtin.short_prompt());
            assert!(sends_short(false, &Builtin));
        }
        // AS-147: an earlier version of a built-in model was tuned too.
        pretend_earlier_for_test(Some(0));
        assert!(tuned());
        pretend_earlier_for_test(Some(2));
        assert!(!tuned());
        assert!(!sends_short(false, &Builtin));
        assert!(sends_short(true, &Builtin));
        pretend_earlier_for_test(None);
        // Automatic: not known until the model is found.
        let auto = Auto::new("http://127.0.0.1:9");
        assert!(!auto.short_prompt());
        assert!(!sends_short(false, &auto));
        assert!(sends_short(true, &auto));
    }

    /// AS-140: what a person reads when the program that runs the model is
    /// missing names nothing they cannot know (the program, folders, the
    /// search path) and says what to do.
    #[test]
    fn a_missing_server_is_said_in_a_persons_words() {
        for word in ["llama", "server", "PATH", "folder", "development"] {
            assert!(!NO_SERVER.contains(word), "{word}");
        }
        assert!(NO_SERVER.contains("Install Pixtorium again"));
        assert!(!says_not_downloaded(NO_SERVER));
    }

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

    /// AS-103, AS-135: an earlier model runs only while no built-in one is
    /// here (the newer of two first), and both go once one is here.
    #[test]
    fn the_earlier_model_runs_until_the_new_one_is_here() {
        use crate::assistant::BuiltinChoice as C;
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let put = |files: &[ModelFile]| {
            for f in files {
                std::fs::write(d.join(f.name), b"x").unwrap();
            }
        };
        let name = |d: &Path| runs_with(C::Automatic, None, |f| files_in(d, f)).map(Runs::name);
        assert_eq!(name(d), None);
        put(&EARLIER[3].files);
        assert_eq!(name(d), Some("Gemma 4 E4B"));
        put(&EARLIER[2].files);
        assert_eq!(name(d), Some("Qwen3-VL 4B"), "the newer earlier model");
        remove_earlier_in(d);
        assert!(
            files_in(d, &EARLIER[2].files) && files_in(d, &EARLIER[3].files),
            "kept while the new one is missing"
        );
        put(&ASSISTANT_2B.files);
        assert_eq!(
            name(d),
            Some("Pixtorium Assistant 2B"),
            "either built-in one"
        );
        remove_earlier_in(d);
        assert!(
            EARLIER[2..]
                .iter()
                .all(|e| e.files.iter().all(|f| !d.join(f.name).exists()))
        );
        assert!(files_in(d, &ASSISTANT_2B.files));
    }

    /// AS-147: an earlier version of a built-in model runs until the new
    /// version is here, the version of the model wanted first; the new
    /// version's arrival removes the earlier one's own file and keeps the
    /// picture part they share.
    #[test]
    fn an_earlier_version_runs_until_the_new_one_is_here() {
        use crate::assistant::BuiltinChoice as C;
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let put = |files: &[ModelFile]| {
            for f in files {
                std::fs::write(d.join(f.name), b"x").unwrap();
            }
        };
        let runs = |c| runs_with(c, Some(32 * GB), |f| files_in(d, f));
        // The versions differ in the model's own file only.
        assert_eq!(EARLIER[0].name, ASSISTANT_4B.name);
        assert_eq!(EARLIER[1].name, ASSISTANT_2B.name);
        assert_ne!(EARLIER[0].files[0].name, ASSISTANT_4B.files[0].name);
        assert_eq!(EARLIER[0].files[1], ASSISTANT_4B.files[1]);
        assert_eq!(EARLIER[1].files[1], ASSISTANT_2B.files[1]);
        put(&EARLIER[0].files);
        put(&EARLIER[1].files);
        put(&EARLIER[2].files);
        assert_eq!(runs(C::Assistant4B), Some(Runs::Earlier(&EARLIER[0])));
        assert_eq!(
            runs(C::Assistant2B),
            Some(Runs::Earlier(&EARLIER[1])),
            "the wanted one's"
        );
        put(&ASSISTANT_4B.files);
        assert_eq!(runs(C::Assistant4B), Some(Runs::Builtin(&ASSISTANT_4B)));
        remove_earlier_in(d);
        assert!(
            files_in(d, &ASSISTANT_4B.files),
            "the shared picture part stays"
        );
        assert!(!d.join(EARLIER[0].files[0].name).exists());
        assert!(!d.join(EARLIER[1].files[0].name).exists());
        assert!(
            d.join(EARLIER[1].files[1].name).exists(),
            "the 2B's picture part too"
        );
        assert!(!files_in(d, &EARLIER[2].files));
    }

    const GB: u64 = 1024 * 1024 * 1024;

    /// AS-138: Automatic wants the 2B below 11 GB and the 4B from 11 GB or
    /// when the memory is unknown; a choice of one is that one anywhere.
    #[test]
    fn automatic_takes_the_2b_on_a_small_computer() {
        use crate::assistant::BuiltinChoice as C;
        assert_eq!(
            wanted(C::Automatic, Some(8 * GB)).name,
            "Pixtorium Assistant 2B"
        );
        assert_eq!(
            wanted(C::Automatic, Some(11 * GB - 1)).name,
            "Pixtorium Assistant 2B"
        );
        assert_eq!(
            wanted(C::Automatic, Some(11 * GB + GB / 2)).name,
            "Pixtorium Assistant 4B"
        );
        assert_eq!(
            wanted(C::Automatic, Some(32 * GB)).name,
            "Pixtorium Assistant 4B"
        );
        assert_eq!(wanted(C::Automatic, None).name, "Pixtorium Assistant 4B");
        for m in [Some(4 * GB), Some(64 * GB), None] {
            assert_eq!(wanted(C::Assistant4B, m).name, "Pixtorium Assistant 4B");
            assert_eq!(wanted(C::Assistant2B, m).name, "Pixtorium Assistant 2B");
        }
        assert_eq!(ASSISTANT_4B.download_gb, 3.0);
        assert_eq!(format!("{:.0}", ASSISTANT_2B.download_gb), "2");
    }

    /// AS-138: the chosen model runs when it is here; else the other
    /// built-in one that is, then an earlier one; nothing when none is.
    #[test]
    fn the_downloaded_built_in_model_runs_until_the_chosen_one_is_here() {
        use crate::assistant::BuiltinChoice as C;
        let has = |sets: &'static [&'static [ModelFile; 2]]| {
            move |f: &[ModelFile]| sets.iter().any(|s| s[..] == *f)
        };
        let small = Some(8 * GB);
        let big = Some(16 * GB);
        let b4 = Runs::Builtin(&ASSISTANT_4B);
        let b2 = Runs::Builtin(&ASSISTANT_2B);
        static BOTH: [&[ModelFile; 2]; 2] = [&ASSISTANT_4B.files, &ASSISTANT_2B.files];
        static ONLY4: [&[ModelFile; 2]; 1] = [&ASSISTANT_4B.files];
        static ONLY2: [&[ModelFile; 2]; 1] = [&ASSISTANT_2B.files];
        static OLD: [&[ModelFile; 2]; 1] = [&EARLIER[0].files];
        static NONE: [&[ModelFile; 2]; 0] = [];
        // Both here: the wanted one.
        assert_eq!(runs_with(C::Automatic, small, has(&BOTH)), Some(b2));
        assert_eq!(runs_with(C::Automatic, big, has(&BOTH)), Some(b4));
        assert_eq!(runs_with(C::Automatic, None, has(&BOTH)), Some(b4));
        assert_eq!(runs_with(C::Assistant2B, big, has(&BOTH)), Some(b2));
        assert_eq!(runs_with(C::Assistant4B, small, has(&BOTH)), Some(b4));
        // The wanted one missing: the other one runs.
        assert_eq!(runs_with(C::Automatic, small, has(&ONLY4)), Some(b4));
        assert_eq!(runs_with(C::Assistant2B, big, has(&ONLY4)), Some(b4));
        assert_eq!(runs_with(C::Automatic, big, has(&ONLY2)), Some(b2));
        assert_eq!(runs_with(C::Assistant4B, small, has(&ONLY2)), Some(b2));
        // Neither: an earlier one, else nothing.
        assert_eq!(
            runs_with(C::Assistant2B, small, has(&OLD)),
            Some(Runs::Earlier(&EARLIER[0]))
        );
        assert_eq!(runs_with(C::Automatic, small, has(&NONE)), None);
    }

    /// AS-81, AS-138: the memory advice is about the 4B: it applies when
    /// the 4B is wanted, so on a small computer only when chosen.
    #[test]
    fn the_memory_advice_is_for_a_chosen_4b() {
        use crate::assistant::BuiltinChoice as C;
        assert!(!advice_applies(C::Automatic, Some(8 * GB)));
        assert!(advice_applies(C::Assistant4B, Some(8 * GB)));
        assert!(!advice_applies(C::Assistant2B, Some(8 * GB)));
        // Where it applies on a big or unknown computer, the advice itself
        // says nothing.
        assert!(advice_applies(C::Automatic, Some(16 * GB)));
        assert_eq!(hardware_advice(Some(16 * GB), 8), None);
        assert_eq!(hardware_advice(None, 8), None);
        let a = hardware_advice(Some(8 * GB), 8).unwrap();
        assert!(a.contains("Pixtorium Assistant 4B"), "{a}");
    }

    /// AS-138: removing the built-in assistant removes both built-in models
    /// and the earlier ones, and nothing else; a download of one leaves
    /// the other.
    #[test]
    fn removing_removes_every_built_in_model() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        for f in all_files() {
            std::fs::write(d.join(f.name), b"xx").unwrap();
        }
        std::fs::write(d.join("another-model.bin"), b"keep").unwrap();
        // The versions of a built-in model share their picture part.
        let mut names: Vec<&str> = all_files().map(|f| f.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 10);
        assert_eq!(bytes_here_in(d), 20);
        assert_eq!(remove_in(d, all_files()), 20);
        assert!(all_files().all(|f| !d.join(f.name).exists()));
        assert!(d.join("another-model.bin").exists());
        // A built-in model's arrival takes the earlier ones only.
        for f in builtin_files().chain(earlier_files()) {
            std::fs::write(d.join(f.name), b"x").unwrap();
        }
        remove_earlier_in(d);
        assert!(files_in(d, &ASSISTANT_4B.files) && files_in(d, &ASSISTANT_2B.files));
        assert!(
            earlier_files()
                .filter(|f| !builtin_files().any(|b| b == *f))
                .all(|f| !d.join(f.name).exists())
        );
    }

    /// AS-138: Automatic is the default, and each choice has its word.
    #[test]
    fn each_choice_has_its_word() {
        use crate::assistant::BuiltinChoice as C;
        assert_eq!(C::default(), C::Automatic);
        for c in C::ALL {
            assert_eq!(C::from_id(c.id()), Some(c));
        }
        assert_eq!(C::from_id("7b"), None);
    }

    #[test]
    fn folders_follow_the_platform_and_the_override() {
        let _env = DATA_ENV.lock().unwrap_or_else(|e| e.into_inner());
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

    /// Both servers are ended by a signal to Pixtorium: starting the second
    /// does not forget the first, and a server that ended is forgotten.
    #[cfg(unix)]
    #[test]
    fn both_servers_are_tied_to_the_signal_handler() {
        let a = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let b = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let (pa, pb) = (a.id() as i32, b.id() as i32);
        tie_to_this_process(&a);
        tie_to_this_process(&b);
        let held = || -> Vec<i32> { CHILDREN.iter().map(|c| c.load(Ordering::Relaxed)).collect() };
        assert!(held().contains(&pa) && held().contains(&pb));
        untie(a.id());
        assert!(!held().contains(&pa) && held().contains(&pb));
        untie(b.id());
        for mut c in [a, b] {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
