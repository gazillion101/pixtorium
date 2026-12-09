//! OM-19: where the models run. On the processor unless the person asks for
//! the graphics card and this build has a way to use one (CUDA with the
//! `gpu-cuda` feature, DirectML with `gpu-directml`, CoreML with
//! `gpu-coreml`, which every Apple-silicon Mac build has, OM-35); a provider
//! that cannot start leaves the model on the processor, never an error.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use ort::session::Session;

/// A way to run a model on a graphics card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Cuda,
    DirectMl,
    CoreMl,
}

impl Provider {
    /// What the person is told (names of technologies, not translated).
    pub fn name(self) -> &'static str {
        match self {
            Provider::Cuda => "NVIDIA CUDA",
            Provider::DirectMl => "DirectML",
            Provider::CoreMl => "Apple CoreML",
        }
    }
}

/// The providers this build contains, in the order they are tried.
#[allow(clippy::vec_init_then_push)]
pub fn compiled() -> Vec<Provider> {
    // One push per provider the build has (a vec! would need every mix of
    // features spelled out).
    #[allow(unused_mut)]
    let mut all = Vec::new();
    #[cfg(coreml)]
    all.push(Provider::CoreMl);
    #[cfg(feature = "gpu-directml")]
    all.push(Provider::DirectMl);
    #[cfg(feature = "gpu-cuda")]
    all.push(Provider::Cuda);
    all
}

/// OM-35: the card is asked for from the start on an Apple-silicon Mac,
/// where only the models measured faster on it go there; elsewhere it is
/// the person's to turn on.
pub const WANTED_AT_FIRST: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));

static WANTED: AtomicBool = AtomicBool::new(WANTED_AT_FIRST);
static ACTIVE: Mutex<Option<Provider>> = Mutex::new(None);
static FAILED: Mutex<Option<String>> = Mutex::new(None);

/// `PIXTORIUM_AI_DEVICE=cpu` or `gpu` decides over the setting (for tests
/// and for finding out which one is at fault).
fn forced() -> Option<bool> {
    match std::env::var("PIXTORIUM_AI_DEVICE")
        .ok()?
        .to_ascii_lowercase()
        .as_str()
    {
        "cpu" => Some(false),
        "gpu" => Some(true),
        _ => None,
    }
}

/// Whether the graphics card is asked for.
pub fn wanted() -> bool {
    forced().unwrap_or_else(|| WANTED.load(Ordering::Relaxed))
}

static PRETEND: AtomicBool = AtomicBool::new(false);

/// For tests of the panel: act as a build that has a provider.
#[doc(hidden)]
pub fn pretend_offered(on: bool) {
    PRETEND.store(on, Ordering::Relaxed);
}

/// Whether this build can offer the choice at all.
pub fn offered() -> bool {
    PRETEND.load(Ordering::Relaxed) || !compiled().is_empty()
}

/// The person's choice. Models already loaded keep the device they have;
/// the cache is emptied so the next use loads them again on the new one.
pub fn set_wanted(on: bool) {
    if WANTED.swap(on, Ordering::Relaxed) != on {
        super::forget_sessions();
    }
}

/// The person's choice, as set.
pub fn chosen() -> bool {
    WANTED.load(Ordering::Relaxed)
}

/// Which provider the last model was loaded with (`None`: the processor).
pub fn active() -> Option<Provider> {
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Why the last provider that was tried could not be used (for the log and
/// the tests; the person is told only that the processor is used).
pub fn last_failure() -> Option<String> {
    FAILED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// What the Assistant panel says about it.
#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    Card(Provider),
    /// The card was asked for and nothing could use it.
    CardFailed,
    /// OM-32: the NVIDIA driver is older than CUDA 12 (its CUDA version).
    OldDriver(String),
    /// OM-32: the graphics card pack is not here.
    NoPack,
    /// OM-32: the pack came after ONNX Runtime was loaded: from the next start.
    PackNextStart,
    Processor,
}

/// OM-32: why the card could not be used, when the person can act on it.
static PROBLEM: Mutex<Option<Status>> = Mutex::new(None);

pub fn status() -> Status {
    match active() {
        Some(p) => Status::Card(p),
        // The card failed only where a model was tried on it and could
        // not start: a model that is not given to the card (OM-35), or
        // none loaded yet, is no failure.
        None if wanted() && offered() => problem()
            .or_else(|| last_failure().map(|_| Status::CardFailed))
            .unwrap_or(Status::Processor),
        None => Status::Processor,
    }
}

fn problem() -> Option<Status> {
    match &*PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) {
        Some(Status::OldDriver(v)) => Some(Status::OldDriver(v.clone())),
        Some(Status::NoPack) => Some(Status::NoPack),
        Some(Status::PackNextStart) => Some(Status::PackNextStart),
        _ => None,
    }
}

#[cfg_attr(not(feature = "gpu-cuda"), allow(dead_code))]
fn set_problem(s: Option<Status>) {
    *PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = s;
}

/// OM-32: the graphics card pack's folder, beside the models.
pub fn pack_dir() -> Option<std::path::PathBuf> {
    let d = crate::assistant::local::models_dir()?.join("gpu-cuda12");
    d.join("libonnxruntime_providers_cuda.so")
        .is_file()
        .then_some(d)
}

/// OM-32: the CUDA version the NVIDIA driver supports (12, 8), read from
/// the driver itself; `None` without an NVIDIA driver.
#[cfg(feature = "gpu-cuda")]
pub fn driver_cuda() -> Option<(i32, i32)> {
    // SAFETY: cuDriverGetVersion only writes the int it is given.
    unsafe {
        let lib = libloading::Library::new("libcuda.so.1").ok()?;
        let f: libloading::Symbol<unsafe extern "C" fn(*mut i32) -> i32> =
            lib.get(b"cuDriverGetVersion\0").ok()?;
        let mut v = 0;
        (f(&mut v) == 0 && v > 0).then_some((v / 1000, (v % 1000) / 10))
    }
}

/// OM-32: ONNX Runtime, loaded once per run: from the graphics card pack
/// when it is there (its CUDA module must sit beside it), else the copy next
/// to the program, else where `ORT_DYLIB_PATH` says. Whether it came from
/// the pack.
#[cfg(feature = "gpu-cuda")]
pub fn init_runtime() -> Result<bool, String> {
    static DONE: std::sync::OnceLock<Result<bool, String>> = std::sync::OnceLock::new();
    DONE.get_or_init(|| {
        let pack = pack_dir().map(|d| d.join("libonnxruntime.so"));
        let beside = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("libonnxruntime.so")))
            .filter(|p| p.is_file());
        let from_pack = pack.is_some();
        let path = pack
            .or(beside)
            .or_else(|| std::env::var_os("ORT_DYLIB_PATH").map(Into::into))
            .ok_or("ONNX Runtime is not next to the program")?;
        ort::init_from(&path)
            .map_err(|e| format!("cannot load {}: {e}", path.display()))?
            .commit();
        Ok(from_pack)
    })
    .clone()
}

/// OM-35: where the models CoreML compiled are kept, in the models folder.
#[cfg(coreml)]
const COREML_FOLDER: &str = "coreml";

/// OM-35: the models CoreML is given, each with the sizes its graph leaves
/// open, set to those of the tiles it is always fed. CoreML takes a whole
/// model only when every size in it is known; these are the ones measured
/// faster there than on the processor, the others stay on the processor.
pub fn coreml_sizes(path: &std::path::Path) -> Option<&'static [(&'static str, i64)]> {
    const DENOISE: i64 = super::DENOISE_TILE as i64;
    const TWICE: i64 = super::UPSCALE_2X_TILE as i64;
    match path.file_name()?.to_str()? {
        "nafnet-sidd-width32.onnx" => Some(&[("height", DENOISE), ("width", DENOISE)]),
        "real_esrgan_x2plus.onnx" => {
            Some(&[("batch_size", 1), ("height", TWICE), ("width", TWICE)])
        }
        "real_esrgan_general_x4v3.onnx" | "fbcnn-color-512.onnx" => Some(&[]),
        _ => None,
    }
}

/// Whether `p` is tried for the model at `path`.
fn suits(p: Provider, path: &std::path::Path) -> bool {
    p != Provider::CoreMl || coreml_sizes(path).is_some()
}

/// The providers to try now: none unless the card is asked for.
pub fn plan(wanted: bool, compiled: &[Provider]) -> Vec<Provider> {
    if wanted {
        compiled.to_vec()
    } else {
        Vec::new()
    }
}

#[cfg(any(feature = "gpu-cuda", feature = "gpu-directml", coreml))]
fn on_card(p: Provider, path: &std::path::Path) -> Result<Session, String> {
    use ort::ep::ExecutionProvider;
    let builder = Session::builder().map_err(|e| e.to_string())?;
    let dispatch = match p {
        #[cfg(feature = "gpu-cuda")]
        Provider::Cuda => {
            // OM-32: a driver for CUDA 12, the pack, and ONNX Runtime from it.
            let (major, minor) = driver_cuda().ok_or("no NVIDIA driver")?;
            if major < 12 {
                set_problem(Some(Status::OldDriver(format!("{major}.{minor}"))));
                return Err(format!(
                    "the driver supports CUDA {major}.{minor}, 12 is needed"
                ));
            }
            let Some(pack) = pack_dir() else {
                set_problem(Some(Status::NoPack));
                return Err("the graphics card pack is not here".into());
            };
            if !init_runtime()? {
                set_problem(Some(Status::PackNextStart));
                return Err("the graphics card pack came after ONNX Runtime was loaded".into());
            }
            ort::ep::cuda::preload_dylibs(Some(&pack), Some(&pack)).map_err(|e| e.to_string())?;
            set_problem(None);
            // OM-32: cuDNN picks its convolution method by heuristic; its
            // default first tries every method on the card.
            let ep = ort::ep::CUDA::default()
                .with_conv_algorithm_search(ort::ep::cuda::ConvAlgorithmSearch::Heuristic);
            if !ep.is_available().unwrap_or(false) {
                return Err("CUDA is not available".into());
            }
            ep.build().error_on_failure()
        }
        #[cfg(feature = "gpu-directml")]
        Provider::DirectMl => {
            let ep = ort::ep::DirectML::default();
            if !ep.is_available().unwrap_or(false) {
                return Err("DirectML is not available".into());
            }
            ep.build().error_on_failure()
        }
        #[cfg(coreml)]
        Provider::CoreMl => {
            // OM-35: CoreML's own model format, which wants every size
            // known; the compiled model is kept beside the models.
            let mut ep = ort::ep::CoreML::default()
                .with_model_format(ort::ep::coreml::ModelFormat::MLProgram)
                .with_static_input_shapes(true);
            if let Some(dir) = super::path(COREML_FOLDER) {
                ep = ep.with_model_cache_dir(dir.display());
            }
            if !ep.is_available().unwrap_or(false) {
                return Err("CoreML is not available".into());
            }
            ep.build().error_on_failure()
        }
        #[allow(unreachable_patterns)]
        _ => return Err("not in this build".into()),
    };
    let mut builder = builder
        .with_execution_providers([dispatch])
        .map_err(|e| e.to_string())?;
    if p == Provider::CoreMl {
        for (name, size) in coreml_sizes(path).unwrap_or_default() {
            builder = builder
                .with_dimension_override(name, *size)
                .map_err(|e| e.to_string())?;
        }
    }
    builder.commit_from_file(path).map_err(|e| e.to_string())
}

#[cfg(not(any(feature = "gpu-cuda", feature = "gpu-directml", coreml)))]
fn on_card(_: Provider, _: &std::path::Path) -> Result<Session, String> {
    Err("not in this build".into())
}

/// The model on the processor. Its memory arena only grows (a model that ran
/// once on a large picture kept its largest buffers for good); without it
/// the buffers go back when a run ends.
fn on_processor(path: &std::path::Path) -> Result<Session, String> {
    let mut b = Session::builder().map_err(|e| e.to_string())?;
    b = b.with_memory_pattern(false).map_err(|x| x.to_string())?;
    let cpu = ort::ep::CPU::default().with_arena_allocator(false).build();
    b = b
        .with_execution_providers([cpu])
        .map_err(|x| x.to_string())?;
    b.commit_from_file(path).map_err(|x| x.to_string())
}

/// Loads the model at `path` on the first provider that starts, else on the
/// processor; records which one it was.
pub fn load(path: &std::path::Path) -> Result<Session, String> {
    #[cfg(feature = "gpu-cuda")]
    init_runtime()?;
    // OM-27: a card that the assistant or the picture model fills, or other
    // programs, keeps the model on the processor.
    let room = !wanted() || crate::resources::model_fits_on_card(crate::hardware::best_free_mib());
    let providers = if room {
        plan(wanted(), &compiled())
    } else {
        Vec::new()
    };
    for p in providers.into_iter().filter(|p| suits(*p, path)) {
        match on_card(p, path) {
            Ok(s) => {
                *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
                *FAILED.lock().unwrap_or_else(|e| e.into_inner()) = None;
                return Ok(s);
            }
            Err(e) => *FAILED.lock().unwrap_or_else(|e| e.into_inner()) = Some(e),
        }
    }
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    on_processor(path).map_err(|e| format!("cannot load {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    /// The tests that change the process-wide choice take turns.
    static GLOBALS: Mutex<()> = Mutex::new(());

    /// OM-32: the reason the person can act on is what the panel says.
    #[test]
    fn the_panel_says_what_stops_the_card() {
        let _one = GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        pretend_offered(true);
        WANTED.store(true, Ordering::Relaxed);
        set_problem(Some(Status::OldDriver("11.4".into())));
        assert_eq!(status(), Status::OldDriver("11.4".into()));
        set_problem(Some(Status::NoPack));
        assert_eq!(status(), Status::NoPack);
        set_problem(None);
        // Asked for, and nothing tried on it yet (or a model the card is
        // not given): the processor, with no failure said.
        *FAILED.lock().unwrap() = None;
        assert_eq!(status(), Status::Processor);
        *FAILED.lock().unwrap() = Some("CoreML is not available".into());
        assert_eq!(status(), Status::CardFailed);
        *FAILED.lock().unwrap() = None;
        WANTED.store(false, Ordering::Relaxed);
        pretend_offered(false);
    }
    use super::*;

    /// OM-19: nothing is tried unless the card is asked for.
    #[test]
    fn the_processor_unless_the_card_is_asked_for() {
        let all = [Provider::CoreMl, Provider::Cuda];
        assert!(plan(false, &all).is_empty());
        assert_eq!(plan(true, &all), all);
        assert!(plan(true, &[]).is_empty());
    }

    /// OM-35: CoreML is given the four models measured faster there, the
    /// open sizes of two set to their tiles; any other stays on the
    /// processor, and the other providers take every model.
    #[test]
    fn coreml_takes_only_the_models_it_runs_whole() {
        let at = |f: &str| std::path::PathBuf::from("models").join(f);
        let tile = crate::ai::DENOISE_TILE as i64;
        assert_eq!(
            coreml_sizes(&at("nafnet-sidd-width32.onnx")),
            Some(&[("height", tile), ("width", tile)][..])
        );
        let sizes = coreml_sizes(&at("real_esrgan_x2plus.onnx")).unwrap();
        assert!(sizes.contains(&("width", crate::ai::UPSCALE_2X_TILE as i64)));
        assert!(sizes.contains(&("batch_size", 1)));
        for whole in ["fbcnn-color-512.onnx", "real_esrgan_general_x4v3.onnx"] {
            assert_eq!(coreml_sizes(&at(whole)), Some(&[][..]), "{whole}");
        }
        assert_eq!(coreml_sizes(&at("lama.onnx")), None);
        assert!(suits(Provider::CoreMl, &at("fbcnn-color-512.onnx")));
        assert!(!suits(Provider::CoreMl, &at("lama.onnx")));
        assert!(suits(Provider::Cuda, &at("lama.onnx")));
        assert!(suits(Provider::DirectMl, &at("lama.onnx")));
    }

    /// OM-35: an Apple-silicon Mac build has CoreML and asks for it from
    /// the start; no other build asks for the card until the person does.
    #[test]
    fn an_apple_silicon_mac_starts_on_coreml() {
        let mac = cfg!(all(target_os = "macos", target_arch = "aarch64"));
        assert_eq!(WANTED_AT_FIRST, mac);
        if mac {
            assert!(compiled().contains(&Provider::CoreMl));
        }
    }

    #[test]
    fn the_default_build_offers_no_choice() {
        let _one = GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        if compiled().is_empty() {
            assert!(!offered());
            assert_eq!(status(), Status::Processor);
        }
    }
}
