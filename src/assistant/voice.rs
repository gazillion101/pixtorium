//! AS-112: speaking to the assistant. The microphone's sound is turned into
//! words on the computer by Whisper (whisper.cpp through whisper-rs, MIT; the
//! weights MIT), and the words go into the input box to be read before they
//! are sent. The audio never leaves the computer and is not kept.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use super::local::{self, ModelFile};

/// Whisper small, 5-bit (190 MB): fast enough on the processor with its
/// window cut to the recording (about 0.4 s for a 3-second command,
/// measured 2026-11-18 on four threads).
pub const FILES: [ModelFile; 1] = [ModelFile {
    name: "ggml-small-q5_1.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin",
    sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
}];

/// The speech model's download, in megabytes.
pub const DOWNLOAD_MB: u32 = 190;

/// Whisper hears 16,000 samples a second.
pub const RATE: u32 = 16_000;

/// The longest recording, seconds: Whisper's own window.
pub const MAX_SECONDS: f32 = 30.0;

/// The speech model's files still to download.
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

/// Is the speech model here?
pub fn ready() -> bool {
    missing_files().is_empty()
}

/// Whisper's code for the app's language.
pub fn whisper_language(lang: crate::i18n::Lang) -> &'static str {
    use crate::i18n::Lang;
    match lang {
        Lang::ZhHans => "zh",
        Lang::Pseudo => "en",
        l => l.tag(),
    }
}

/// `samples` (mono) at `from` samples a second, at Whisper's 16,000: linear
/// interpolation, enough for speech.
pub fn resample(samples: &[f32], from: u32) -> Vec<f32> {
    if from == RATE || samples.is_empty() {
        return samples.to_vec();
    }
    let step = from as f64 / RATE as f64;
    let n = ((samples.len() as f64) / step).floor() as usize;
    (0..n)
        .map(|i| {
            let x = i as f64 * step;
            let k = x.floor() as usize;
            let t = (x - k as f64) as f32;
            let a = samples[k.min(samples.len() - 1)];
            let b = samples[(k + 1).min(samples.len() - 1)];
            a + (b - a) * t
        })
        .collect()
}

/// When to stop listening: once speech was heard, a pause this long ends
/// it; with no speech at all, this long ends it.
pub const PAUSE_SECONDS: f32 = 1.0;
pub const NOTHING_SAID_SECONDS: f32 = 6.0;

/// Has the speaker finished? `samples` at 16,000 a second. Speech is a
/// 30 ms stretch louder than `floor` (the quietest stretch heard so far,
/// times four, and at least a small absolute level).
pub fn finished(samples: &[f32]) -> bool {
    let win = (RATE as usize * 30) / 1000;
    if samples.len() < win {
        return false;
    }
    let levels: Vec<f32> = samples
        .chunks(win)
        .map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let quiet = levels.iter().copied().fold(f32::MAX, f32::min);
    let floor = (quiet * 4.0).max(0.01);
    let spoken = levels.iter().rposition(|&l| l > floor);
    let per_sec = 1000.0 / 30.0;
    match spoken {
        None => levels.len() as f32 / per_sec >= NOTHING_SAID_SECONDS,
        Some(last) => (levels.len() - 1 - last) as f32 / per_sec >= PAUSE_SECONDS,
    }
}

/// The encoder's window for a recording of `seconds`: its length and two
/// seconds more, in Whisper's 20 ms steps (1500 is the full 30 seconds).
pub fn window_for(seconds: f32) -> i32 {
    (((seconds + 2.0) * 50.0).ceil() as i32 + 1).min(1500)
}

/// Words said twice in a row in a short output: the cut window's failure
/// (a phrase repeated); the full window is tried then.
pub fn repeats(text: &str) -> bool {
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect();
    let chars: Vec<char> = text.chars().filter(|c| c.is_alphanumeric()).collect();
    // Languages written without spaces: six characters said twice.
    let (toks, k): (Vec<String>, usize) = if words.len() <= 2 && chars.len() > 12 {
        (chars.iter().map(|c| c.to_string()).collect(), 6)
    } else {
        (words, 3)
    };
    let mut seen = std::collections::HashSet::new();
    toks.windows(k).any(|g| !seen.insert(g.to_vec()))
}

/// AS-112: whether this build turns speech into words (whisper.cpp does
/// not build with MSVC for ARM, so Windows on ARM has no speech input).
pub const AVAILABLE: bool = cfg!(not(all(windows, target_arch = "aarch64")));

#[cfg(not(all(windows, target_arch = "aarch64")))]
fn context() -> Result<&'static Mutex<whisper_rs::WhisperContext>, String> {
    static CTX: OnceLock<Result<Mutex<whisper_rs::WhisperContext>, String>> = OnceLock::new();
    CTX.get_or_init(|| {
        let path = local::models_dir()
            .map(|d| d.join(FILES[0].name))
            .filter(|p| p.is_file())
            .ok_or("the speech model is not downloaded")?;
        quiet_logs();
        whisper_rs::WhisperContext::new_with_params(
            &path,
            whisper_rs::WhisperContextParameters::default(),
        )
        .map(Mutex::new)
        .map_err(|e| format!("the speech model would not load: {e}"))
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// whisper.cpp writes its progress to the terminal; the app keeps it quiet.
#[cfg(not(all(windows, target_arch = "aarch64")))]
fn quiet_logs() {
    // The level's C type differs by platform (unsigned on Linux and macOS,
    // signed on Windows): taken from the callback type it is given to.
    unsafe extern "C" fn none<Level>(
        _level: Level,
        _text: *const std::os::raw::c_char,
        _user: *mut std::os::raw::c_void,
    ) {
    }
    // SAFETY: a callback that does nothing, for the life of the process.
    unsafe {
        let quiet: whisper_rs::WhisperLogCallback = Some(none);
        whisper_rs::set_log_callback(quiet, std::ptr::null_mut());
    }
}

#[cfg(not(all(windows, target_arch = "aarch64")))]
fn run(
    ctx: &whisper_rs::WhisperContext,
    samples: &[f32],
    lang: &str,
    window: i32,
) -> Result<String, String> {
    let mut state = ctx.create_state().map_err(|e| e.to_string())?;
    let mut p = whisper_rs::FullParams::new(whisper_rs::SamplingStrategy::Greedy { best_of: 1 });
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 4);
    p.set_n_threads(threads as i32);
    p.set_language(Some(lang));
    p.set_audio_ctx(window);
    p.set_no_timestamps(true);
    p.set_no_context(true);
    p.set_single_segment(true);
    p.set_print_progress(false);
    p.set_print_realtime(false);
    p.set_print_special(false);
    p.set_print_timestamps(false);
    // Whisper reads at least a second.
    let mut padded = samples.to_vec();
    if padded.len() < RATE as usize + RATE as usize / 10 {
        padded.resize(RATE as usize + RATE as usize / 10, 0.0);
    }
    state.full(p, &padded).map_err(|e| e.to_string())?;
    let mut out = String::new();
    for seg in state.as_iter() {
        out.push_str(&seg.to_str_lossy().map_err(|e| e.to_string())?);
    }
    Ok(out.trim().to_string())
}

/// The words in `samples` (mono, 16,000 a second) in `lang` (Whisper's
/// code): the window cut to the recording; when that comes out repeated,
/// again with the full window.
#[cfg(all(windows, target_arch = "aarch64"))]
pub fn transcribe(_samples: &[f32], _lang: &str) -> Result<String, String> {
    Err("speech input is not in this build".into())
}

#[cfg(not(all(windows, target_arch = "aarch64")))]
pub fn transcribe(samples: &[f32], lang: &str) -> Result<String, String> {
    let ctx = context()?
        .lock()
        .map_err(|_| "the speech model failed before")?;
    let seconds = samples.len() as f32 / RATE as f32;
    let text = run(&ctx, samples, lang, window_for(seconds))?;
    if repeats(&text) {
        return run(&ctx, samples, lang, 0);
    }
    Ok(text)
}

/// A recording from the default microphone, mono at 16,000 a second, while
/// it runs; `stop` (or a pause after speech, or 30 seconds) ends it.
pub struct Recording {
    pub samples: Arc<Mutex<Vec<f32>>>,
    pub stop: Arc<AtomicBool>,
    pub done: Arc<AtomicBool>,
    /// The latest loudness, 0..1000, for the button's meter.
    pub level: Arc<AtomicU32>,
    pub error: Arc<Mutex<Option<String>>>,
}

impl Recording {
    /// Opens the default microphone in a thread of its own; the stream is
    /// closed when the recording ends.
    pub fn start() -> Recording {
        let r = Recording {
            samples: Arc::default(),
            stop: Arc::default(),
            done: Arc::default(),
            level: Arc::default(),
            error: Arc::default(),
        };
        let (samples, stop, done, level, error) = (
            r.samples.clone(),
            r.stop.clone(),
            r.done.clone(),
            r.level.clone(),
            r.error.clone(),
        );
        std::thread::spawn(move || {
            if let Err(e) = listen(&samples, &stop, &level) {
                *error.lock().unwrap_or_else(|p| p.into_inner()) = Some(e);
            }
            done.store(true, Ordering::Relaxed);
        });
        r
    }

    /// The recording so far, at 16,000 a second.
    pub fn take(&self) -> Vec<f32> {
        std::mem::take(&mut *self.samples.lock().unwrap_or_else(|p| p.into_inner()))
    }
}

fn listen(
    out: &Arc<Mutex<Vec<f32>>>,
    stop: &Arc<AtomicBool>,
    level: &Arc<AtomicU32>,
) -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or("no microphone was found")?;
    let config = device
        .default_input_config()
        .map_err(|e| format!("the microphone would not open: {e}"))?;
    let rate = config.sample_rate();
    let channels = config.channels() as usize;
    let raw: Arc<Mutex<Vec<f32>>> = Arc::default();
    let sink = raw.clone();
    let meter = level.clone();
    let push = move |data: &[f32]| {
        let mono: Vec<f32> = data
            .chunks(channels.max(1))
            .map(|f| f.iter().sum::<f32>() / f.len() as f32)
            .collect();
        let rms = (mono.iter().map(|v| v * v).sum::<f32>() / mono.len().max(1) as f32).sqrt();
        meter.store((rms * 4000.0).min(1000.0) as u32, Ordering::Relaxed);
        sink.lock().unwrap_or_else(|p| p.into_inner()).extend(mono);
    };
    let err = |e| eprintln!("microphone: {e}");
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => {
            device.build_input_stream(config.into(), move |d: &[f32], _| push(d), err, None)
        }
        cpal::SampleFormat::I16 => device.build_input_stream(
            config.into(),
            move |d: &[i16], _| push(&d.iter().map(|&v| v as f32 / 32768.0).collect::<Vec<_>>()),
            err,
            None,
        ),
        cpal::SampleFormat::U16 => device.build_input_stream(
            config.into(),
            move |d: &[u16], _| {
                push(
                    &d.iter()
                        .map(|&v| (v as f32 - 32768.0) / 32768.0)
                        .collect::<Vec<_>>(),
                )
            },
            err,
            None,
        ),
        f => return Err(format!("the microphone gives {f:?} samples")),
    }
    .map_err(|e| format!("the microphone would not open: {e}"))?;
    stream
        .play()
        .map_err(|e| format!("the microphone would not start: {e}"))?;
    let start = std::time::Instant::now();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let at16 = resample(&raw.lock().unwrap_or_else(|p| p.into_inner()), rate);
        let secs = at16.len() as f32 / RATE as f32;
        let end = stop.load(Ordering::Relaxed)
            || finished(&at16)
            || secs >= MAX_SECONDS
            || start.elapsed().as_secs_f32() > MAX_SECONDS + 2.0;
        *out.lock().unwrap_or_else(|p| p.into_inner()) = at16;
        if end {
            break;
        }
    }
    drop(stream);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f32, amp: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize)
            .map(|i| amp * (i as f32 * 0.07).sin())
            .collect()
    }

    #[test]
    fn a_recording_is_brought_to_sixteen_thousand_a_second() {
        let s: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.001).sin()).collect();
        let r = resample(&s, 48_000);
        assert_eq!(r.len(), 16_000);
        assert!((r[100] - s[300]).abs() < 1e-4);
        assert_eq!(resample(&s[..10], RATE), s[..10].to_vec());
        assert!(resample(&[], 44_100).is_empty());
    }

    #[test]
    fn listening_ends_at_a_pause_after_speech() {
        let mut s = tone(0.3, 0.0005);
        s.extend(tone(1.0, 0.3));
        assert!(!finished(&s), "still speaking");
        s.extend(tone(0.5, 0.0005));
        assert!(!finished(&s), "a short pause");
        s.extend(tone(0.6, 0.0005));
        assert!(finished(&s), "a second's pause");
        // Nothing said: six seconds of quiet end it.
        assert!(!finished(&tone(3.0, 0.0005)));
        assert!(finished(&tone(6.1, 0.0005)));
    }

    #[test]
    fn the_window_is_the_recording_and_two_seconds() {
        assert_eq!(window_for(3.0), 251);
        assert_eq!(window_for(0.0), 101);
        assert_eq!(window_for(40.0), 1500);
    }

    #[test]
    fn a_phrase_said_twice_is_a_repeat() {
        assert!(repeats(
            "The U.N. also hopes to finalize the U.N. also hopes"
        ));
        assert!(!repeats("make it warmer"));
        assert!(!repeats("no, a bit less warm than that"));
        assert!(repeats("今日はいい天気です今日はいい天気です"));
        assert!(!repeats("もう少し明るくしてください"));
    }

    #[test]
    fn the_app_language_is_whisper_language() {
        use crate::i18n::Lang;
        assert_eq!(whisper_language(Lang::ZhHans), "zh");
        assert_eq!(whisper_language(Lang::Ru), "ru");
        assert_eq!(whisper_language(Lang::En), "en");
    }

    /// With the model downloaded: a spoken sentence comes back as its
    /// words (three seconds of a FLEURS recording, CC BY 4.0).
    #[test]
    fn a_recording_comes_back_as_words() {
        if !ready() {
            assert!(std::env::var_os("PIXTORIUM_REQUIRE_MODELS").is_none());
            eprintln!("skipped: the speech model is not downloaded");
            return;
        }
        let wav = include_bytes!("../../tests/data/speech-en.wav");
        let pcm: Vec<f32> = wav[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| i16::from_le_bytes(b) as f32 / 32768.0)
            .collect();
        let text = transcribe(&pcm, "en").unwrap().to_lowercase();
        assert!(text.contains("call someone"), "{text}");
    }
}
