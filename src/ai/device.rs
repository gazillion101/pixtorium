//! OM-19: where the models run. On the processor unless the person asks for
//! the graphics card and this build has a way to use one (CUDA with the
//! `gpu-cuda` feature, DirectML with `gpu-directml`, CoreML with
//! `gpu-coreml`); a provider that cannot start leaves the model on the
//! processor, never an error.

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
pub fn compiled() -> Vec<Provider> {
    #[allow(unused_mut)]
    let mut all = Vec::new();
    #[cfg(feature = "gpu-coreml")]
    all.push(Provider::CoreMl);
    #[cfg(feature = "gpu-directml")]
    all.push(Provider::DirectMl);
    #[cfg(feature = "gpu-cuda")]
    all.push(Provider::Cuda);
    all
}

static WANTED: AtomicBool = AtomicBool::new(false);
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
    Processor,
}

pub fn status() -> Status {
    match active() {
        Some(p) => Status::Card(p),
        None if wanted() && offered() => Status::CardFailed,
        None => Status::Processor,
    }
}

/// The providers to try now: none unless the card is asked for.
pub fn plan(wanted: bool, compiled: &[Provider]) -> Vec<Provider> {
    if wanted {
        compiled.to_vec()
    } else {
        Vec::new()
    }
}

#[cfg(any(feature = "gpu-cuda", feature = "gpu-directml", feature = "gpu-coreml"))]
fn on_card(p: Provider, path: &std::path::Path) -> Result<Session, String> {
    use ort::ep::ExecutionProvider;
    let builder = Session::builder().map_err(|e| e.to_string())?;
    let dispatch = match p {
        #[cfg(feature = "gpu-cuda")]
        Provider::Cuda => {
            let ep = ort::ep::CUDA::default();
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
        #[cfg(feature = "gpu-coreml")]
        Provider::CoreMl => {
            let ep = ort::ep::CoreML::default();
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
    builder.commit_from_file(path).map_err(|e| e.to_string())
}

#[cfg(not(any(feature = "gpu-cuda", feature = "gpu-directml", feature = "gpu-coreml")))]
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
    // OM-27: a card that the assistant or the picture model fills, or other
    // programs, keeps the model on the processor.
    let room = !wanted() || crate::resources::model_fits_on_card(crate::hardware::best_free_mib());
    let providers = if room {
        plan(wanted(), &compiled())
    } else {
        Vec::new()
    };
    for p in providers {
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
    use super::*;

    /// OM-19: nothing is tried unless the card is asked for.
    #[test]
    fn the_processor_unless_the_card_is_asked_for() {
        let all = [Provider::CoreMl, Provider::Cuda];
        assert!(plan(false, &all).is_empty());
        assert_eq!(plan(true, &all), all);
        assert!(plan(true, &[]).is_empty());
    }

    #[test]
    fn the_default_build_offers_no_choice() {
        if compiled().is_empty() {
            assert!(!offered());
            assert_eq!(status(), Status::Processor);
        }
    }
}
