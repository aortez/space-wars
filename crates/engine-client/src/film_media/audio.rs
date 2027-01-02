//! Offline narration & character dialogue synthesis (`piper` neural ONNX TTS
//! with automatic fallback to `espeak-ng`), strict bounded RIFF/WAVE parsing
//! and resampling to 22,050 Hz mono PCM16, and unified subtitle/audio timeline
//! scheduling.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

pub const SAMPLE_RATE: u32 = 22_050;
pub const SIM_HZ: u64 = 60;
const CHANNELS: u16 = 1;
const BITS_PER_SAMPLE: u16 = 16;
const BLOCK_ALIGN: u16 = CHANNELS * (BITS_PER_SAMPLE / 8);
const MIN_INPUT_SAMPLE_RATE: u32 = 8_000;
const MAX_INPUT_SAMPLE_RATE: u32 = 48_000;
/// Maximum synthesized WAV file bytes read into memory for a single clip (16 MiB).
const MAX_WAV_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum output samples at 22,050 Hz for a single clip (180 seconds, matching
/// the stage-play film duration cap).
const MAX_CLIP_SAMPLES: usize = SAMPLE_RATE as usize * 180;
const ESPEAK_TIMEOUT: Duration = Duration::from_secs(15);
const PIPER_TIMEOUT: Duration = Duration::from_secs(30);
const PIPE_JOIN_GRACE: Duration = Duration::from_millis(150);
const PIPER_BASELINE_WPM: f32 = 165.0;
const MAX_STDERR_BYTES: usize = 16 * 1024;
const MAX_VOICE_FILES_PER_DIR: usize = 128;
const MAX_VOICE_STEM_LEN: usize = 58;

pub const PIPER_BIN_ENV: &str = "SPACEWARS_PIPER_BIN";
pub const PIPER_MODEL_ENV: &str = "SPACEWARS_PIPER_MODEL";
pub const PIPER_VOICE_DIR_ENV: &str = "SPACEWARS_PIPER_VOICE_DIR";

/// Selected offline TTS engine mode for `engine-client --film`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilmTtsBackend {
    /// Prefer Piper neural TTS when a matching `.onnx` voice model is found,
    /// falling back transparently to `espeak-ng` for unmatched/legacy voices.
    #[default]
    Auto,
    /// Require Piper neural TTS (fail if no Piper binary or matching `.onnx` voice is available).
    Piper,
    /// Always use `espeak-ng`.
    Espeak,
}

/// Configuration for discovering and invoking offline TTS backends.
#[derive(Debug, Clone, Default)]
pub struct TtsConfig {
    pub backend: FilmTtsBackend,
    pub piper_bin: Option<PathBuf>,
    pub piper_model: Option<PathBuf>,
    pub piper_voice_dirs: Vec<PathBuf>,
}

impl TtsConfig {
    /// Builds TTS configuration from explicit CLI flags plus environment overrides.
    pub fn from_env_and_args(
        backend: FilmTtsBackend,
        piper_bin: Option<PathBuf>,
        piper_model: Option<PathBuf>,
    ) -> Self {
        let piper_bin = piper_bin.or_else(|| env::var_os(PIPER_BIN_ENV).map(PathBuf::from));
        let piper_model = piper_model.or_else(|| env::var_os(PIPER_MODEL_ENV).map(PathBuf::from));
        let mut piper_voice_dirs = Vec::new();
        if let Some(raw_dirs) = env::var_os(PIPER_VOICE_DIR_ENV) {
            piper_voice_dirs
                .extend(env::split_paths(&raw_dirs).filter(|p| !p.as_os_str().is_empty()));
        }
        Self {
            backend,
            piper_bin,
            piper_model,
            piper_voice_dirs,
        }
    }
}

/// One discovered local Piper ONNX voice model with verified `.onnx.json` sidecar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiperVoiceModel {
    pub name: String,
    pub path: PathBuf,
}

/// Summary of discovered offline TTS capabilities for `--film-schema` and runtime routing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TtsAvailability {
    pub default_backend: &'static str,
    pub piper_binary: Option<PathBuf>,
    pub piper_voices: Vec<PiperVoiceModel>,
    pub explicit_piper_model: Option<PiperVoiceModel>,
}

/// Discovers locally available Piper binary and usable `.onnx` + `.onnx.json`
/// voice models without executing external processes.
pub fn discover_tts(config: &TtsConfig) -> TtsAvailability {
    if config.backend == FilmTtsBackend::Espeak {
        return TtsAvailability {
            default_backend: "espeak-ng",
            piper_binary: None,
            piper_voices: Vec::new(),
            explicit_piper_model: None,
        };
    }

    let piper_binary = resolve_piper_binary(config.piper_bin.as_deref());
    let explicit_piper_model = config
        .piper_model
        .as_deref()
        .and_then(voice_model_from_onnx_path);

    let mut models: Vec<PiperVoiceModel> = Vec::new();
    let mut seen_names: BTreeSet<String> = BTreeSet::new();
    if let Some(explicit) = &explicit_piper_model
        && seen_names.insert(explicit.name.to_ascii_lowercase())
    {
        models.push(explicit.clone());
    }

    let mut dirs = config.piper_voice_dirs.clone();
    dirs.extend(default_piper_voice_dirs());
    for dir in dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .take(MAX_VOICE_FILES_PER_DIR)
            .map(|entry| entry.path())
            .collect();
        paths.sort();
        for path in paths {
            if let Some(model) = voice_model_from_onnx_path(&path)
                && seen_names.insert(model.name.to_ascii_lowercase())
            {
                models.push(model);
            }
        }
    }
    models.sort_by(|a, b| a.name.cmp(&b.name));

    let piper_ready = piper_binary.is_some() && !models.is_empty();
    let default_backend = match config.backend {
        FilmTtsBackend::Piper => "piper",
        FilmTtsBackend::Espeak => "espeak-ng",
        FilmTtsBackend::Auto => {
            if piper_ready {
                "piper"
            } else {
                "espeak-ng"
            }
        }
    };

    TtsAvailability {
        default_backend,
        piper_binary,
        piper_voices: models,
        explicit_piper_model,
    }
}

fn resolve_piper_binary(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return is_executable_file(path).then(|| path.to_path_buf());
    }
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join("piper");
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        for rel in [
            ".local/bin/piper",
            ".local/share/greenhouse-notifier/venv/bin/piper",
        ] {
            let candidate = home.join(rel);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn default_piper_voice_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        dirs.push(home.join(".local/share/piper-voices"));
        dirs.push(home.join(".local/share/greenhouse-notifier/voices"));
    }
    dirs.push(PathBuf::from("/usr/local/share/piper-voices"));
    dirs.push(PathBuf::from("/usr/share/piper-voices"));
    dirs
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn is_valid_script_voice_stem(stem: &str) -> bool {
    !stem.is_empty()
        && stem.len() <= MAX_VOICE_STEM_LEN
        && !stem.starts_with('-')
        && !stem.contains("..")
        && stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'+' | b'.'))
}

fn piper_sidecar_path(onnx_path: &Path) -> PathBuf {
    let mut sidecar = onnx_path.as_os_str().to_os_string();
    sidecar.push(".json");
    PathBuf::from(sidecar)
}

fn voice_model_from_onnx_path(path: &Path) -> Option<PiperVoiceModel> {
    if !path.is_file() {
        return None;
    }
    let ext = path.extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("onnx") {
        return None;
    }
    // Piper requires a `<model>.onnx.json` sidecar next to the `.onnx` model.
    if !piper_sidecar_path(path).is_file() {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    if !is_valid_script_voice_stem(stem) {
        return None;
    }
    Some(PiperVoiceModel {
        name: stem.to_owned(),
        path: path.to_path_buf(),
    })
}

/// Integer absolute-time conversion from 60 Hz video timeline ticks to 22,050 Hz
/// PCM sample index (`22_050 / 60 = 367.5`, so absolute conversion avoids drift).
pub(crate) const fn tick_to_sample(video_tick: u64) -> usize {
    ((video_tick as u128 * SAMPLE_RATE as u128) / SIM_HZ as u128) as usize
}

/// Minimum whole 60 Hz ticks needed to cover `sample_count` 22,050 Hz samples.
pub(crate) const fn samples_to_sim_ticks_ceil(sample_count: usize) -> u64 {
    ((sample_count as u128 * SIM_HZ as u128).div_ceil(SAMPLE_RATE as u128)) as u64
}

/// Rounded exact 22,050 Hz PCM sample count matching `total_frames` at `fps`.
pub const fn samples_for_video_frames(total_frames: u64, fps: u32) -> usize {
    if fps == 0 {
        return 0;
    }
    ((total_frames as u128 * SAMPLE_RATE as u128 + (fps as u128) / 2) / fps as u128) as usize
}

/// Converts a positive duration in seconds to whole 60 Hz simulation ticks.
pub fn seconds_to_sim_ticks(seconds: f32) -> u64 {
    if !seconds.is_finite() || seconds <= 0.0 {
        return 0;
    }
    (f64::from(seconds) * SIM_HZ as f64).round().max(1.0) as u64
}

/// Readable caption hold duration used when narration audio is disabled.
pub(crate) fn readable_caption_hold_seconds(text: &str) -> f32 {
    let words = text.split_whitespace().count().max(1) as f32;
    (words / 3.0).max(1.5)
}

/// Immutable synthesized audio clip pinned directly to a surviving stage
/// session timeline entry so deterministic rewinds and final renders never
/// suffer cache eviction or re-synthesis drift.
#[derive(Debug, Clone)]
pub struct PinnedClip {
    pub pcm: Arc<[i16]>,
    pub backend: Option<&'static str>,
}

/// Pluggable speech synthesizer so tests can exercise the full caption/audio
/// timeline deterministically without invoking external subprocesses.
pub trait Narrator {
    fn synthesize(
        &mut self,
        text: &str,
        voice: &str,
        rate_wpm: u16,
        clip_index: usize,
    ) -> Result<Vec<i16>, String>;

    /// Shared-buffer synthesis avoiding copies when backed by [`CachingNarrator`]
    /// or [`ReplayNarrator`].
    fn synthesize_shared(
        &mut self,
        text: &str,
        voice: &str,
        rate_wpm: u16,
        clip_index: usize,
    ) -> Result<Arc<[i16]>, String> {
        self.synthesize(text, voice, rate_wpm, clip_index)
            .map(Arc::from)
    }

    /// Human-readable label of the TTS backend(s) actually used (e.g. `"piper"`,
    /// `"espeak-ng"`, or `"piper+espeak-ng"`).
    fn backend_label(&self) -> Option<String> {
        None
    }

    /// Backend identifier (`"piper"` or `"espeak-ng"`) used by the most recent
    /// non-empty [`Self::synthesize`] call, if known.
    fn last_clip_backend(&self) -> Option<&'static str> {
        None
    }

    /// Resets per-pass backend usage counters (used before replaying a rewound
    /// or final-render pass so discarded takes never pollute `narration_backend`).
    fn reset_usage_tracking(&mut self) {}
}

impl Narrator for Box<dyn Narrator> {
    fn synthesize(
        &mut self,
        text: &str,
        voice: &str,
        rate_wpm: u16,
        clip_index: usize,
    ) -> Result<Vec<i16>, String> {
        (**self).synthesize(text, voice, rate_wpm, clip_index)
    }

    fn synthesize_shared(
        &mut self,
        text: &str,
        voice: &str,
        rate_wpm: u16,
        clip_index: usize,
    ) -> Result<Arc<[i16]>, String> {
        (**self).synthesize_shared(text, voice, rate_wpm, clip_index)
    }

    fn backend_label(&self) -> Option<String> {
        (**self).backend_label()
    }

    fn last_clip_backend(&self) -> Option<&'static str> {
        (**self).last_clip_backend()
    }

    fn reset_usage_tracking(&mut self) {
        (**self).reset_usage_tracking()
    }
}

/// Captures every synthesized clip produced during a single `Cue` beat so the
/// resulting [`PinnedClip`] buffers can be stored directly on the recorded
/// timeline entry.
pub struct RecordingNarrator<'a, N: Narrator + ?Sized> {
    inner: &'a mut N,
    captured: Vec<PinnedClip>,
}

impl<'a, N: Narrator + ?Sized> RecordingNarrator<'a, N> {
    pub fn new(inner: &'a mut N) -> Self {
        Self {
            inner,
            captured: Vec::new(),
        }
    }

    pub fn into_captured(self) -> Vec<PinnedClip> {
        self.captured
    }
}

impl<N: Narrator + ?Sized> Narrator for RecordingNarrator<'_, N> {
    fn synthesize(
        &mut self,
        text: &str,
        voice: &str,
        rate_wpm: u16,
        clip_index: usize,
    ) -> Result<Vec<i16>, String> {
        let shared = self.synthesize_shared(text, voice, rate_wpm, clip_index)?;
        Ok(shared.to_vec())
    }

    fn synthesize_shared(
        &mut self,
        text: &str,
        voice: &str,
        rate_wpm: u16,
        clip_index: usize,
    ) -> Result<Arc<[i16]>, String> {
        let pcm = self
            .inner
            .synthesize_shared(text, voice, rate_wpm, clip_index)?;
        let backend = if pcm.is_empty() {
            None
        } else {
            self.inner.last_clip_backend()
        };
        self.captured.push(PinnedClip {
            pcm: Arc::clone(&pcm),
            backend,
        });
        Ok(pcm)
    }

    fn backend_label(&self) -> Option<String> {
        self.inner.backend_label()
    }

    fn last_clip_backend(&self) -> Option<&'static str> {
        self.inner.last_clip_backend()
    }
}

/// Zero-latency replay narrator serving [`PinnedClip`] buffers previously
/// captured for surviving timeline entries, accurately tracking per-pass
/// `backend_label` without invoking external TTS or risking cache eviction.
#[derive(Default)]
pub struct ReplayNarrator {
    clips: VecDeque<PinnedClip>,
    used_piper: bool,
    used_espeak: bool,
    last_backend: Option<&'static str>,
}

impl ReplayNarrator {
    pub fn load_clips(&mut self, clips: &[PinnedClip]) {
        self.clips.clear();
        self.clips.extend(clips.iter().cloned());
    }

    pub fn remaining(&self) -> usize {
        self.clips.len()
    }
}

impl Narrator for ReplayNarrator {
    fn synthesize(
        &mut self,
        text: &str,
        voice: &str,
        rate_wpm: u16,
        clip_index: usize,
    ) -> Result<Vec<i16>, String> {
        self.synthesize_shared(text, voice, rate_wpm, clip_index)
            .map(|arc| arc.to_vec())
    }

    fn synthesize_shared(
        &mut self,
        _text: &str,
        _voice: &str,
        _rate_wpm: u16,
        clip_index: usize,
    ) -> Result<Arc<[i16]>, String> {
        let clip = self
            .clips
            .pop_front()
            .ok_or_else(|| format!("replay divergence: missing pinned audio clip #{clip_index}"))?;
        self.last_backend = if clip.pcm.is_empty() {
            None
        } else {
            clip.backend
        };
        if !clip.pcm.is_empty() {
            match clip.backend {
                Some("piper") => self.used_piper = true,
                Some("espeak-ng") => self.used_espeak = true,
                _ => {}
            }
        }
        Ok(clip.pcm)
    }

    fn backend_label(&self) -> Option<String> {
        match (self.used_piper, self.used_espeak) {
            (true, true) => Some("piper+espeak-ng".into()),
            (true, false) => Some("piper".into()),
            (false, true) => Some("espeak-ng".into()),
            (false, false) => None,
        }
    }

    fn last_clip_backend(&self) -> Option<&'static str> {
        self.last_backend
    }

    fn reset_usage_tracking(&mut self) {
        self.used_piper = false;
        self.used_espeak = false;
        self.last_backend = None;
    }
}

const MAX_CACHED_CLIPS: usize = 256;
const MAX_CACHED_PCM_BYTES: usize = 128 * 1024 * 1024;

type ClipCacheKey = (String, String, u16);

/// Bounded FIFO caching wrapper around any [`Narrator`] so interactive
/// retakes reusing identical lines skip redundant TTS synthesis while sharing
/// immutable [`Arc<[i16]>`] buffers with zero copy overhead.
pub struct CachingNarrator<N> {
    inner: N,
    entries: HashMap<ClipCacheKey, PinnedClip>,
    order: VecDeque<ClipCacheKey>,
    cached_bytes: usize,
    used_piper: bool,
    used_espeak: bool,
    last_backend: Option<&'static str>,
}

impl<N: Narrator> CachingNarrator<N> {
    pub fn new(inner: N) -> Self {
        Self {
            inner,
            entries: HashMap::new(),
            order: VecDeque::new(),
            cached_bytes: 0,
            used_piper: false,
            used_espeak: false,
            last_backend: None,
        }
    }

    fn note_backend(&mut self, backend: Option<&'static str>, non_empty: bool) {
        self.last_backend = if non_empty { backend } else { None };
        if non_empty {
            match backend {
                Some("piper") => self.used_piper = true,
                Some("espeak-ng") => self.used_espeak = true,
                _ => {}
            }
        }
    }

    fn insert_cache(&mut self, key: ClipCacheKey, clip: PinnedClip) {
        let clip_bytes = clip.pcm.len().saturating_mul(std::mem::size_of::<i16>());
        if clip_bytes > MAX_CACHED_PCM_BYTES {
            return;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.cached_bytes = self
                .cached_bytes
                .saturating_sub(old.pcm.len().saturating_mul(std::mem::size_of::<i16>()));
            self.order.retain(|k| k != &key);
        }
        while self.entries.len() >= MAX_CACHED_CLIPS
            || self.cached_bytes.saturating_add(clip_bytes) > MAX_CACHED_PCM_BYTES
        {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest) {
                self.cached_bytes = self
                    .cached_bytes
                    .saturating_sub(removed.pcm.len().saturating_mul(std::mem::size_of::<i16>()));
            }
        }
        self.cached_bytes = self.cached_bytes.saturating_add(clip_bytes);
        self.order.push_back(key.clone());
        self.entries.insert(key, clip);
    }
}

impl<N: Narrator> Narrator for CachingNarrator<N> {
    fn synthesize(
        &mut self,
        text: &str,
        voice: &str,
        rate_wpm: u16,
        clip_index: usize,
    ) -> Result<Vec<i16>, String> {
        self.synthesize_shared(text, voice, rate_wpm, clip_index)
            .map(|arc| arc.to_vec())
    }

    fn synthesize_shared(
        &mut self,
        text: &str,
        voice: &str,
        rate_wpm: u16,
        clip_index: usize,
    ) -> Result<Arc<[i16]>, String> {
        let key = (text.trim().to_owned(), voice.trim().to_owned(), rate_wpm);
        if let Some(hit) = self.entries.get(&key).cloned() {
            self.note_backend(hit.backend, !hit.pcm.is_empty());
            return Ok(hit.pcm);
        }
        let pcm = self
            .inner
            .synthesize_shared(text, voice, rate_wpm, clip_index)?;
        let backend = if pcm.is_empty() {
            None
        } else {
            self.inner.last_clip_backend()
        };
        self.note_backend(backend, !pcm.is_empty());
        self.insert_cache(
            key,
            PinnedClip {
                pcm: Arc::clone(&pcm),
                backend,
            },
        );
        Ok(pcm)
    }

    fn backend_label(&self) -> Option<String> {
        match (self.used_piper, self.used_espeak) {
            (true, true) => Some("piper+espeak-ng".into()),
            (true, false) => Some("piper".into()),
            (false, true) => Some("espeak-ng".into()),
            (false, false) => None,
        }
    }

    fn last_clip_backend(&self) -> Option<&'static str> {
        self.last_backend
    }

    fn reset_usage_tracking(&mut self) {
        self.used_piper = false;
        self.used_espeak = false;
        self.last_backend = None;
        self.inner.reset_usage_tracking();
    }
}

/// Production narrator routing between locally installed Piper neural TTS and
/// `espeak-ng` inside a scoped temporary directory.
pub struct SystemNarrator {
    temp_dir: PathBuf,
    backend: FilmTtsBackend,
    availability: TtsAvailability,
    used_piper: bool,
    used_espeak: bool,
    last_backend: Option<&'static str>,
    timeout_override: Option<Duration>,
    cancel_check: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
}

impl SystemNarrator {
    pub fn new(temp_dir: impl AsRef<Path>, config: TtsConfig) -> Result<Self, String> {
        if config.backend != FilmTtsBackend::Espeak {
            if let Some(bin) = &config.piper_bin
                && !is_executable_file(bin)
            {
                return Err(format!(
                    "configured Piper executable {} does not exist or is not executable",
                    bin.display()
                ));
            }
            if let Some(model) = &config.piper_model
                && voice_model_from_onnx_path(model).is_none()
            {
                return Err(format!(
                    "configured Piper model {} must be a valid .onnx file with a matching .onnx.json sidecar and ASCII voice stem",
                    model.display()
                ));
            }
        }
        let availability = discover_tts(&config);
        if config.backend == FilmTtsBackend::Piper {
            if availability.piper_binary.is_none() {
                return Err(
                    "Piper TTS requested (--film-tts piper) but no `piper` binary was found; pass --film-piper-bin or set SPACEWARS_PIPER_BIN"
                        .into(),
                );
            }
            if availability.piper_voices.is_empty() {
                return Err(
                    "Piper TTS requested (--film-tts piper) but no usable `.onnx` + `.onnx.json` voice models were found; pass --film-piper-model or set SPACEWARS_PIPER_VOICE_DIR"
                        .into(),
                );
            }
        }
        Ok(Self {
            temp_dir: temp_dir.as_ref().to_path_buf(),
            backend: config.backend,
            availability,
            used_piper: false,
            used_espeak: false,
            last_backend: None,
            timeout_override: None,
            cancel_check: None,
        })
    }

    /// Attaches a cooperative cancellation predicate checked while waiting for
    /// external TTS subprocesses so interrupted live lines terminate and reap
    /// their child process group promptly.
    pub fn with_cancel_check(mut self, check: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        self.cancel_check = Some(check);
        self
    }

    #[cfg(test)]
    fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout_override = Some(timeout);
        self
    }

    fn resolve_route<'b>(&'b self, voice: &str) -> Result<VoiceRoute<'b>, String> {
        let (explicit_engine, raw_voice) = match voice.trim().split_once(':') {
            Some(("piper", rest)) => (Some(FilmTtsBackend::Piper), rest),
            Some(("espeak", rest)) => (Some(FilmTtsBackend::Espeak), rest),
            _ => (None, voice.trim()),
        };

        match (self.backend, explicit_engine) {
            (FilmTtsBackend::Piper, Some(FilmTtsBackend::Espeak)) => Err(format!(
                "voice {voice:?} requests espeak-ng, but --film-tts piper is active"
            )),
            (FilmTtsBackend::Espeak, Some(FilmTtsBackend::Piper)) => Err(format!(
                "voice {voice:?} requests Piper, but --film-tts espeak-ng is active"
            )),
            (FilmTtsBackend::Espeak, _) | (FilmTtsBackend::Auto, Some(FilmTtsBackend::Espeak)) => {
                Ok(VoiceRoute::Espeak(normalize_espeak_voice(raw_voice)))
            }
            (FilmTtsBackend::Piper, _) | (FilmTtsBackend::Auto, Some(FilmTtsBackend::Piper)) => {
                let binary = self.availability.piper_binary.as_deref().ok_or_else(|| {
                    format!(
                        "voice {voice:?} requires Piper, but no `piper` binary was found (pass --film-piper-bin or set SPACEWARS_PIPER_BIN)"
                    )
                })?;
                let model = resolve_piper_model(
                    raw_voice,
                    &self.availability.piper_voices,
                    self.availability.explicit_piper_model.as_ref(),
                )
                .ok_or_else(|| {
                    let available: Vec<&str> = self
                        .availability
                        .piper_voices
                        .iter()
                        .map(|m| m.name.as_str())
                        .collect();
                    format!(
                        "no installed Piper voice matches {voice:?}; available Piper models: [{}]",
                        available.join(", ")
                    )
                })?;
                Ok(VoiceRoute::Piper { binary, model })
            }
            (FilmTtsBackend::Auto, None) | (FilmTtsBackend::Auto, Some(FilmTtsBackend::Auto)) => {
                // Legacy espeak-ng variant syntax (e.g. `en-us+f3`) stays on espeak-ng
                // so character/variant voices are never silently flattened into Piper.
                if !raw_voice.contains('+')
                    && let Some(binary) = self.availability.piper_binary.as_deref()
                    && let Some(model) = resolve_piper_model(
                        raw_voice,
                        &self.availability.piper_voices,
                        self.availability.explicit_piper_model.as_ref(),
                    )
                {
                    return Ok(VoiceRoute::Piper { binary, model });
                }
                Ok(VoiceRoute::Espeak(normalize_espeak_voice(raw_voice)))
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum VoiceRoute<'a> {
    Piper {
        binary: &'a Path,
        model: &'a PiperVoiceModel,
    },
    Espeak(String),
}

impl Narrator for SystemNarrator {
    fn synthesize(
        &mut self,
        text: &str,
        voice: &str,
        rate_wpm: u16,
        clip_index: usize,
    ) -> Result<Vec<i16>, String> {
        let route = self.resolve_route(voice)?;
        let cancel = self.cancel_check.as_deref();
        match route {
            VoiceRoute::Piper { binary, model } => {
                let pcm = synthesize_piper_pcm16(
                    binary,
                    &model.path,
                    text,
                    rate_wpm,
                    &self.temp_dir,
                    clip_index,
                    self.timeout_override.unwrap_or(PIPER_TIMEOUT),
                    cancel,
                )?;
                if !pcm.is_empty() {
                    self.used_piper = true;
                    self.last_backend = Some("piper");
                } else {
                    self.last_backend = None;
                }
                Ok(pcm)
            }
            VoiceRoute::Espeak(espeak_voice) => {
                let pcm = synthesize_espeak_pcm16(
                    text,
                    &espeak_voice,
                    rate_wpm,
                    &self.temp_dir,
                    clip_index,
                    self.timeout_override.unwrap_or(ESPEAK_TIMEOUT),
                    cancel,
                )?;
                if !pcm.is_empty() {
                    self.used_espeak = true;
                    self.last_backend = Some("espeak-ng");
                } else {
                    self.last_backend = None;
                }
                Ok(pcm)
            }
        }
    }

    fn backend_label(&self) -> Option<String> {
        match (self.used_piper, self.used_espeak) {
            (true, true) => Some("piper+espeak-ng".into()),
            (true, false) => Some("piper".into()),
            (false, true) => Some("espeak-ng".into()),
            (false, false) => None,
        }
    }

    fn last_clip_backend(&self) -> Option<&'static str> {
        self.last_backend
    }

    fn reset_usage_tracking(&mut self) {
        self.used_piper = false;
        self.used_espeak = false;
        self.last_backend = None;
    }
}

/// Resolves a requested voice name against installed Piper models WITHOUT
/// silently substituting an unrelated language or mistyped model name.
fn resolve_piper_model<'a>(
    requested_voice: &str,
    models: &'a [PiperVoiceModel],
    explicit_override: Option<&'a PiperVoiceModel>,
) -> Option<&'a PiperVoiceModel> {
    if models.is_empty() {
        return None;
    }
    let req_lower = requested_voice.trim().to_ascii_lowercase();
    let req_norm = req_lower.replace('-', "_");

    // 1. Exact model stem match (case-insensitive).
    if let Some(found) = models
        .iter()
        .find(|m| m.name.to_ascii_lowercase() == req_lower)
    {
        return Some(found);
    }

    // 2. Documented generic aliases (`auto`, `default`, `en`, `en-gb`, `en-us`).
    if matches!(req_norm.as_str(), "auto" | "default") {
        return explicit_override.or_else(|| models.first());
    }
    if matches!(req_norm.as_str(), "en" | "en_gb" | "en_uk" | "en_us") {
        if let Some(explicit) = explicit_override {
            return Some(explicit);
        }
        let prefix = match req_norm.as_str() {
            "en_gb" | "en_uk" => "en_gb",
            "en_us" => "en_us",
            _ => "en_",
        };
        if let Some(found) = models.iter().find(|m| {
            m.name
                .to_ascii_lowercase()
                .replace('-', "_")
                .starts_with(prefix)
        }) {
            return Some(found);
        }
        // If user asked for `en-gb` and only `en_US-*` is installed (still English),
        // fall back to any English Piper model rather than silently picking non-English.
        return models.iter().find(|m| {
            m.name
                .to_ascii_lowercase()
                .replace('-', "_")
                .starts_with("en_")
        });
    }

    // 3. Explicit token/substring match for named Piper voices (e.g. `lessac`
    //    or `northern_english_male`). Require >=3 chars so short locale codes
    //    like `fr` or `de` never spuriously match inside English model names.
    if req_norm.len() >= 3
        && let Some(found) = models.iter().find(|m| {
            let norm = m.name.to_ascii_lowercase().replace('-', "_");
            norm.split('_').any(|tok| tok == req_norm) || norm.contains(&format!("_{req_norm}"))
        })
    {
        return Some(found);
    }

    // 4. Non-English locale code (e.g. `fr`, `de`, `es`) ONLY matches a model
    //    starting with `<lang>_`. Unmatched locales return None so Auto mode
    //    preserves espeak-ng language support and explicit `piper:` fails cleanly.
    if req_norm.len() == 2 && req_norm.bytes().all(|b| b.is_ascii_alphabetic()) {
        let prefix = format!("{req_norm}_");
        return models.iter().find(|m| {
            m.name
                .to_ascii_lowercase()
                .replace('-', "_")
                .starts_with(&prefix)
        });
    }

    None
}

fn normalize_espeak_voice(raw_voice: &str) -> String {
    let lower = raw_voice.to_ascii_lowercase();
    if lower.starts_with("en_gb") {
        "en-gb".into()
    } else if lower.starts_with("en_us") {
        "en-us".into()
    } else if lower == "auto" || lower == "default" {
        "en-gb".into()
    } else {
        raw_voice.to_owned()
    }
}

fn configure_isolated_process_group(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(not(unix))]
    {
        let _ = cmd;
    }
}

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinuxChildState {
    Live,
    ExitedZombie,
    Lost,
}

#[cfg(target_os = "linux")]
const PIDFD_SIGNAL_PROCESS_GROUP: u32 = 1 << 2;

#[cfg(target_os = "linux")]
fn check_sigchld_action(sa_sigaction: usize, sa_flags: nix::libc::c_int) -> Result<(), String> {
    use nix::libc;
    if sa_sigaction == libc::SIG_IGN {
        return Err("SIGCHLD is ignored (SIG_IGN); cannot guarantee safe TTS child reaping".into());
    }
    if (sa_flags & libc::SA_NOCLDWAIT) != 0 {
        return Err(
            "SIGCHLD has SA_NOCLDWAIT set; automatic reaping breaks TTS child ownership".into(),
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn preflight_linux_child_supervision() -> Result<(), String> {
    use nix::libc;
    use std::os::fd::{AsRawFd, FromRawFd};

    let mut act: libc::sigaction = unsafe { std::mem::zeroed() };
    let sa_ret = unsafe { libc::sigaction(libc::SIGCHLD, std::ptr::null(), &mut act) };
    if sa_ret != 0 {
        return Err(format!(
            "sigaction(SIGCHLD) query failed: {}",
            io::Error::last_os_error()
        ));
    }
    check_sigchld_action(act.sa_sigaction, act.sa_flags)?;

    let me = unsafe { libc::getpid() };
    let raw_fd = unsafe { libc::syscall(libc::SYS_pidfd_open, me, 0u32) };
    if raw_fd < 0 {
        let err = io::Error::last_os_error();
        return Err(format!("pidfd_open unsupported: {err}"));
    }
    let self_fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(raw_fd as i32) };
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let ret = unsafe {
            libc::waitid(
                libc::P_PIDFD,
                self_fd.as_raw_fd() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if ret == 0 {
            return Err("unexpected waitid(P_PIDFD) success on self".into());
        }
        let errno = io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if errno == libc::EINTR {
            if Instant::now() >= deadline {
                return Err("waitid(P_PIDFD) preflight repeatedly interrupted (EINTR)".into());
            }
            continue;
        }
        if errno == libc::ECHILD {
            return Ok(());
        }
        return Err(format!(
            "waitid(P_PIDFD) unsupported: {}",
            io::Error::from_raw_os_error(errno)
        ));
    }
}

#[cfg(target_os = "linux")]
fn query_linux_pidfd_state(fd: &std::os::fd::OwnedFd, deadline: Instant) -> LinuxChildState {
    use nix::libc;
    use std::os::fd::AsRawFd;

    loop {
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let ret = unsafe {
            libc::waitid(
                libc::P_PIDFD,
                fd.as_raw_fd() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if ret == 0 {
            let si_pid = unsafe { info.si_pid() };
            return if si_pid == 0 {
                LinuxChildState::Live
            } else {
                LinuxChildState::ExitedZombie
            };
        }
        let errno = io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if errno == libc::EINTR {
            if Instant::now() >= deadline {
                return LinuxChildState::Lost;
            }
            continue;
        }
        return LinuxChildState::Lost;
    }
}

#[cfg(target_os = "linux")]
fn open_verified_linux_pidfd(child: &Child) -> Result<std::os::fd::OwnedFd, String> {
    use nix::libc;
    use std::os::fd::FromRawFd;

    let raw_pid = i32::try_from(child.id()).map_err(|_| "child PID out of i32 range".to_owned())?;
    if raw_pid <= 0 {
        return Err(format!("invalid child PID {raw_pid}"));
    }
    let raw_fd = unsafe { libc::syscall(libc::SYS_pidfd_open, raw_pid, 0u32) };
    if raw_fd < 0 {
        return Err(format!(
            "pidfd_open({raw_pid}) failed: {}",
            io::Error::last_os_error()
        ));
    }
    let fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(raw_fd as i32) };
    let deadline = Instant::now() + Duration::from_secs(1);
    match query_linux_pidfd_state(&fd, deadline) {
        LinuxChildState::Live | LinuxChildState::ExitedZombie => Ok(fd),
        LinuxChildState::Lost => Err(format!(
            "waitid(P_PIDFD) did not verify direct-child ownership for PID {raw_pid}"
        )),
    }
}

/// Sends `sig` to the child's isolated process group on Linux. Prefers kernel
/// `pidfd_send_signal(..., PIDFD_SIGNAL_PROCESS_GROUP)` (Linux 6.9+, completely
/// immune to numeric PGID races even for an unreaped zombie leader), falling
/// back to verified `kill(-pid, sig)` only if the running kernel returns
/// `ENOSYS`/`EINVAL` for `PIDFD_SIGNAL_PROCESS_GROUP`.
#[cfg(target_os = "linux")]
fn signal_linux_child_group(fd: &std::os::fd::OwnedFd, pid: i32, sig: i32) {
    use nix::libc;
    use std::os::fd::AsRawFd;

    let ret = unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            fd.as_raw_fd(),
            sig,
            std::ptr::null::<libc::siginfo_t>(),
            PIDFD_SIGNAL_PROCESS_GROUP,
        )
    };
    if ret == 0 {
        return;
    }
    let errno = io::Error::last_os_error().raw_os_error().unwrap_or(0);
    if errno == libc::EINVAL || errno == libc::ENOSYS {
        // Older Linux kernel (< 6.9): `query_linux_pidfd_state(fd)` just verified
        // via `waitid(P_PIDFD, WNOWAIT)` that our direct child is STILL unreaped
        // (and preflight verified `SIGCHLD` has neither `SIG_IGN` nor `SA_NOCLDWAIT`),
        // so its PID/PGID is kernel-pinned.
        unsafe {
            libc::kill(-pid, sig);
        }
    }
}

/// Core signal-and-reap state machine shared by production Linux cleanup and
/// deterministic unit tests. Guarantees:
/// - Zero signals if child ownership is already lost (`Lost`).
/// - Leader remains UNREAPED (`WNOWAIT`) across `SIGTERM` -> grace -> `SIGKILL`
///   so PGID `-pid` stays kernel-pinned and cannot be reused before `SIGKILL`.
/// - `reap()` runs ONCE strictly after all signaling is finished.
#[cfg(target_os = "linux")]
fn terminate_linux_tree_with_ops<Q, S, R>(
    mut query_state: Q,
    mut signal_group: S,
    mut reap: R,
    grace: Duration,
    poll_interval: Duration,
) where
    Q: FnMut() -> LinuxChildState,
    S: FnMut(i32),
    R: FnMut(),
{
    use nix::libc;

    match query_state() {
        LinuxChildState::Live => {
            signal_group(libc::SIGTERM);
        }
        LinuxChildState::ExitedZombie => {
            // Leader already exited but remains our unreaped zombie, so its
            // PGID is still pinned to any lingering group descendants.
            signal_group(libc::SIGKILL);
            reap();
            return;
        }
        LinuxChildState::Lost => return,
    }

    let grace_deadline = Instant::now() + grace;
    while Instant::now() < grace_deadline {
        match query_state() {
            LinuxChildState::Live => {
                let rem = grace_deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    break;
                }
                thread::sleep(poll_interval.min(rem));
            }
            LinuxChildState::ExitedZombie => break,
            LinuxChildState::Lost => return,
        }
    }

    // Re-verify ownership right before SIGKILL (still unreaped via WNOWAIT!).
    match query_state() {
        LinuxChildState::Live | LinuxChildState::ExitedZombie => {
            signal_group(libc::SIGKILL);
            reap();
        }
        LinuxChildState::Lost => {}
    }
}

struct TtsChild {
    child: Child,
    #[cfg(target_os = "linux")]
    pidfd: std::os::fd::OwnedFd,
}

impl TtsChild {
    fn spawn(cmd: &mut Command, label: &str) -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        preflight_linux_child_supervision()
            .map_err(|e| format!("{label} process-supervision preflight failed: {e}"))?;
        configure_isolated_process_group(cmd);
        let mut child = cmd.spawn().map_err(|error| {
            if label == "espeak-ng" && error.kind() == io::ErrorKind::NotFound {
                "espeak-ng not found on PATH; install espeak-ng/piper or pass --film-no-narration"
                    .into()
            } else {
                format!("failed to spawn {label}: {error}")
            }
        })?;
        #[cfg(target_os = "linux")]
        let pidfd = match open_verified_linux_pidfd(&child) {
            Ok(fd) => fd,
            Err(err) => {
                // B3: Refuse to run unsupervised! Close stdin/stdout/stderr pipes so
                // Piper/espeak-ng observes EOF cleanly without unchecked numeric signals,
                // reap boundedly, and fail closed with the acquisition error.
                drop(child.stdin.take());
                drop(child.stdout.take());
                drop(child.stderr.take());
                reap_child_bounded(&mut child, Duration::from_millis(500));
                return Err(format!(
                    "{label} child supervision verification failed: {err}"
                ));
            }
        };
        Ok(Self {
            child,
            #[cfg(target_os = "linux")]
            pidfd,
        })
    }
}

fn reap_child_bounded(child: &mut Child, max_wait: Duration) {
    let deadline = Instant::now() + max_wait;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => {
                let rem = deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    return;
                }
                thread::sleep(Duration::from_millis(10).min(rem));
            }
            // N1: Enforce absolute deadline even across repeated EINTR interruptions.
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {
                if Instant::now() >= deadline {
                    return;
                }
                continue;
            }
            Err(_) => return,
        }
    }
}

fn terminate_process_tree(tts: &mut TtsChild) {
    #[cfg(target_os = "linux")]
    {
        let pid = tts.child.id();
        if pid == 0 || pid > i32::MAX as u32 {
            reap_child_bounded(&mut tts.child, Duration::from_millis(200));
            return;
        }
        let raw_pid = pid as i32;
        let query_deadline = Instant::now() + Duration::from_secs(1);
        terminate_linux_tree_with_ops(
            || query_linux_pidfd_state(&tts.pidfd, query_deadline),
            |sig| signal_linux_child_group(&tts.pidfd, raw_pid, sig),
            || reap_child_bounded(&mut tts.child, Duration::from_secs(2)),
            Duration::from_millis(120),
            Duration::from_millis(10),
        );
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        unsafe extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        const SIGTERM: i32 = 15;
        const SIGKILL: i32 = 9;
        // Verify child has not already been reaped or lost before signaling.
        let check_deadline = Instant::now() + Duration::from_millis(200);
        loop {
            match tts.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => break,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {
                    if Instant::now() >= check_deadline {
                        return;
                    }
                    continue;
                }
                Err(_) => return,
            }
        }
        let pid = tts.child.id();
        if pid > 0 && pid <= i32::MAX as u32 {
            let pgid = -(pid as i32);
            // B2: Keep the leader UNREAPED across SIGTERM -> grace -> SIGKILL so
            // PGID `-pid` stays kernel-pinned and TERM-resistant grandchildren
            // still receive SIGKILL before the single bounded reap below.
            unsafe {
                kill(pgid, SIGTERM);
            }
            thread::sleep(Duration::from_millis(120));
            unsafe {
                kill(pgid, SIGKILL);
            }
            reap_child_bounded(&mut tts.child, Duration::from_secs(2));
        } else {
            let _ = tts.child.kill();
            reap_child_bounded(&mut tts.child, Duration::from_secs(2));
        }
    }
    #[cfg(not(unix))]
    {
        if matches!(tts.child.try_wait(), Ok(None)) {
            let _ = tts.child.kill();
            reap_child_bounded(&mut tts.child, Duration::from_secs(2));
        }
    }
}

fn spawn_draining_stderr(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe
            .by_ref()
            .take(MAX_STDERR_BYTES as u64)
            .read_to_end(&mut buf);
        // Drain any remaining bytes past our capture cap so verbose TTS tools
        // never terminate on SIGPIPE.
        let _ = io::copy(&mut pipe, &mut io::sink());
        let _ = tx.send(String::from_utf8_lossy(&buf).trim().to_owned());
    });
    rx
}

fn wait_child_with_timeout(
    tts: &mut TtsChild,
    timeout: Duration,
    label: &str,
    clip_index: usize,
    cancel: Option<&(dyn Fn() -> bool + Send + Sync)>,
) -> Result<ExitStatus, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if cancel.is_some_and(|is_canceled| is_canceled()) {
            terminate_process_tree(tts);
            return Err(format!("{label} synthesis canceled for clip {clip_index}"));
        }
        match tts.child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                let rem = deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    terminate_process_tree(tts);
                    return Err(format!(
                        "{label} timed out after {:.1}s while synthesizing clip {clip_index}",
                        timeout.as_secs_f32()
                    ));
                }
                thread::sleep(Duration::from_millis(10).min(rem));
            }
            // N1: Enforce absolute timeout even across repeated EINTR interruptions.
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                if cancel.is_some_and(|is_canceled| is_canceled()) {
                    terminate_process_tree(tts);
                    return Err(format!("{label} synthesis canceled for clip {clip_index}"));
                }
                if Instant::now() >= deadline {
                    terminate_process_tree(tts);
                    return Err(format!(
                        "{label} timed out after {:.1}s while synthesizing clip {clip_index}",
                        timeout.as_secs_f32()
                    ));
                }
                continue;
            }
            Err(error) => {
                // Non-retryable wait error (e.g. ECHILD): ownership is uncertain,
                // so never signal a numeric PID/PGID.
                return Err(format!("failed waiting on {label}: {error}"));
            }
        }
    }
}

fn read_bounded_wav_bytes(wav_path: &Path, label: &str) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(wav_path).map_err(|error| {
        format!(
            "failed inspecting {label} output WAV {}: {error}",
            wav_path.display()
        )
    })?;
    if meta.len() > MAX_WAV_BYTES {
        return Err(format!(
            "{label} output WAV {} exceeds maximum allowed size ({} bytes > {MAX_WAV_BYTES} bytes)",
            wav_path.display(),
            meta.len()
        ));
    }
    let file = fs::File::open(wav_path).map_err(|error| {
        format!(
            "failed opening {label} output WAV {}: {error}",
            wav_path.display()
        )
    })?;
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_WAV_BYTES) as usize);
    file.take(MAX_WAV_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            format!(
                "failed reading {label} output WAV {}: {error}",
                wav_path.display()
            )
        })?;
    if bytes.len() as u64 > MAX_WAV_BYTES {
        return Err(format!(
            "{label} output WAV {} exceeded {MAX_WAV_BYTES}-byte limit while reading",
            wav_path.display()
        ));
    }
    Ok(bytes)
}

/// Synthesizes one line through Piper neural TTS into a temporary WAV file
/// using deterministic inference settings (`--noise-scale 0 --noise-w-scale 0`),
/// piping text safely on stdin, enforcing a bounded process-group timeout,
/// validating/resampling the WAV payload to 22,050 Hz mono PCM16, and removing
/// the temporary file.
#[allow(clippy::too_many_arguments)]
fn synthesize_piper_pcm16(
    piper_bin: &Path,
    model_path: &Path,
    text: &str,
    rate_wpm: u16,
    temp_dir: &Path,
    clip_index: usize,
    timeout: Duration,
    cancel: Option<&(dyn Fn() -> bool + Send + Sync)>,
) -> Result<Vec<i16>, String> {
    let wav_path = temp_dir.join(format!("piper-clip-{clip_index:04}.wav"));
    let length_scale = (PIPER_BASELINE_WPM / f32::from(rate_wpm.max(1))).clamp(0.55, 1.85);
    let mut cmd = Command::new(piper_bin);
    cmd.arg("-m")
        .arg(model_path)
        .arg("-f")
        .arg(&wav_path)
        .arg("--length-scale")
        .arg(format!("{length_scale:.3}"))
        .arg("--noise-scale")
        .arg("0")
        .arg("--noise-w-scale")
        .arg("0")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut tts = TtsChild::spawn(&mut cmd, &format!("Piper ({})", piper_bin.display()))?;

    let payload = format!("{}\n", text.trim());
    let stdin_rx = tts.child.stdin.take().map(|mut pipe| {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let res = pipe
                .write_all(payload.as_bytes())
                .and_then(|()| pipe.flush());
            drop(pipe);
            let _ = tx.send(res);
        });
        rx
    });
    let stderr_rx = tts.child.stderr.take().map(spawn_draining_stderr);

    let status = match wait_child_with_timeout(&mut tts, timeout, "Piper", clip_index, cancel) {
        Ok(status) => status,
        Err(message) => {
            let _ = fs::remove_file(&wav_path);
            if let Some(rx) = stdin_rx {
                let _ = rx.recv_timeout(PIPE_JOIN_GRACE);
            }
            if let Some(rx) = stderr_rx {
                let _ = rx.recv_timeout(PIPE_JOIN_GRACE);
            }
            return Err(message);
        }
    };

    let stdin_err = stdin_rx
        .and_then(|rx| rx.recv_timeout(PIPE_JOIN_GRACE).ok())
        .and_then(Result::err);
    let stderr_text = stderr_rx
        .and_then(|rx| rx.recv_timeout(PIPE_JOIN_GRACE).ok())
        .unwrap_or_default();

    if !status.success() {
        let _ = fs::remove_file(&wav_path);
        let mut detail = if stderr_text.is_empty() {
            format!("exit status {status}")
        } else {
            format!("exit status {status}: {stderr_text}")
        };
        if let Some(err) = stdin_err {
            detail.push_str(&format!(" (stdin write error: {err})"));
        }
        return Err(format!(
            "Piper failed for model {} ({detail})",
            model_path.display()
        ));
    }

    let bytes = read_bounded_wav_bytes(&wav_path, "Piper").inspect_err(|_| {
        let _ = fs::remove_file(&wav_path);
    })?;
    let _ = fs::remove_file(&wav_path);
    parse_pcm16_mono_wav_resampled(&bytes)
}

/// Synthesizes one line through `espeak-ng` into a temporary WAV file,
/// enforcing a bounded process-group timeout and bounded WAV ingestion.
fn synthesize_espeak_pcm16(
    text: &str,
    voice: &str,
    rate_wpm: u16,
    temp_dir: &Path,
    clip_index: usize,
    timeout: Duration,
    cancel: Option<&(dyn Fn() -> bool + Send + Sync)>,
) -> Result<Vec<i16>, String> {
    let wav_path = temp_dir.join(format!("narration-clip-{clip_index:04}.wav"));
    let mut cmd = Command::new("espeak-ng");
    cmd.arg("-v")
        .arg(voice)
        .arg("-s")
        .arg(rate_wpm.to_string())
        .arg("-w")
        .arg(&wav_path)
        .arg("--")
        .arg(text)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut tts = TtsChild::spawn(&mut cmd, "espeak-ng")?;

    let stderr_rx = tts.child.stderr.take().map(spawn_draining_stderr);

    let status = match wait_child_with_timeout(&mut tts, timeout, "espeak-ng", clip_index, cancel) {
        Ok(status) => status,
        Err(message) => {
            let _ = fs::remove_file(&wav_path);
            if let Some(rx) = stderr_rx {
                let _ = rx.recv_timeout(PIPE_JOIN_GRACE);
            }
            return Err(message);
        }
    };

    let stderr_text = stderr_rx
        .and_then(|rx| rx.recv_timeout(PIPE_JOIN_GRACE).ok())
        .unwrap_or_default();

    if !status.success() {
        let _ = fs::remove_file(&wav_path);
        let detail = if stderr_text.is_empty() {
            format!("exit status {status}")
        } else {
            format!("exit status {status}: {stderr_text}")
        };
        return Err(format!("espeak-ng failed for voice {voice:?} ({detail})"));
    }

    let bytes = read_bounded_wav_bytes(&wav_path, "espeak-ng").inspect_err(|_| {
        let _ = fs::remove_file(&wav_path);
    })?;
    let _ = fs::remove_file(&wav_path);
    parse_pcm16_mono_22050_wav(&bytes)
}

/// Strictly parses a RIFF/WAVE PCM16 mono 22,050 Hz file.
fn parse_pcm16_mono_22050_wav(bytes: &[u8]) -> Result<Vec<i16>, String> {
    let (sample_rate, samples) = parse_pcm16_mono_wav(bytes)?;
    if sample_rate != SAMPLE_RATE {
        return Err(format!(
            "unsupported WAV sample rate {sample_rate} Hz (expected {SAMPLE_RATE} Hz)"
        ));
    }
    Ok(samples)
}

/// Strictly parses a RIFF/WAVE PCM16 mono file (8–48 kHz) and linearly resamples
/// to [`SAMPLE_RATE`] (22,050 Hz) when needed (exact zero-copy passthrough at 22,050 Hz).
fn parse_pcm16_mono_wav_resampled(bytes: &[u8]) -> Result<Vec<i16>, String> {
    let (sample_rate, samples) = parse_pcm16_mono_wav(bytes)?;
    if sample_rate == SAMPLE_RATE {
        return Ok(samples);
    }
    resample_linear_pcm16(&samples, sample_rate, SAMPLE_RATE)
}

fn resample_linear_pcm16(input: &[i16], src_rate: u32, dst_rate: u32) -> Result<Vec<i16>, String> {
    if input.is_empty() || src_rate == 0 || dst_rate == 0 {
        return Ok(Vec::new());
    }
    if src_rate == dst_rate {
        if input.len() > MAX_CLIP_SAMPLES {
            return Err(format!(
                "synthesized clip exceeds maximum duration ({} samples > {MAX_CLIP_SAMPLES})",
                input.len()
            ));
        }
        return Ok(input.to_vec());
    }
    let out_len_u128 = ((input.len() as u128)
        .saturating_mul(dst_rate as u128)
        .saturating_add((src_rate as u128) / 2))
        / src_rate as u128;
    if out_len_u128 > MAX_CLIP_SAMPLES as u128 {
        return Err(format!(
            "resampled clip exceeds maximum duration ({out_len_u128} samples > {MAX_CLIP_SAMPLES})"
        ));
    }
    let out_len = (out_len_u128 as usize).max(1);
    let mut out = Vec::with_capacity(out_len);
    let ratio = f64::from(src_rate) / f64::from(dst_rate);
    let last_idx = input.len() - 1;
    for i in 0..out_len {
        let src_pos = (i as f64) * ratio;
        let idx = (src_pos.floor() as usize).min(last_idx);
        let next_idx = (idx + 1).min(last_idx);
        let frac = src_pos - (idx as f64);
        let sample = f64::from(input[idx]) * (1.0 - frac) + f64::from(input[next_idx]) * frac;
        out.push(
            sample
                .round()
                .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16,
        );
    }
    Ok(out)
}

/// Strictly parses a RIFF/WAVE PCM16 mono file, verifying RIFF framing, `fmt `
/// parameters, chunk bounds, sample count budget, and `data` sample alignment.
fn parse_pcm16_mono_wav(bytes: &[u8]) -> Result<(u32, Vec<i16>), String> {
    if bytes.len() as u64 > MAX_WAV_BYTES {
        return Err(format!(
            "WAV payload exceeds maximum allowed size ({} bytes > {MAX_WAV_BYTES} bytes)",
            bytes.len()
        ));
    }
    if bytes.len() < 12 {
        return Err("WAV payload too short for RIFF header".into());
    }
    if &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("WAV payload missing RIFF/WAVE signature".into());
    }
    let riff_declared = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let riff_end = riff_declared
        .checked_add(8)
        .ok_or_else(|| "WAV RIFF size overflow".to_owned())?;
    if riff_end > bytes.len() {
        return Err(format!(
            "WAV RIFF chunk truncated (declared {riff_end} bytes, file has {} bytes)",
            bytes.len()
        ));
    }

    let mut cursor = 12usize;
    let mut fmt_sample_rate: Option<u32> = None;
    let mut pcm_slice: Option<&[u8]> = None;

    while cursor < riff_end {
        if cursor + 8 > riff_end {
            return Err("WAV chunk header truncated".into());
        }
        let chunk_id = &bytes[cursor..cursor + 4];
        let chunk_len = u32::from_le_bytes([
            bytes[cursor + 4],
            bytes[cursor + 5],
            bytes[cursor + 6],
            bytes[cursor + 7],
        ]) as usize;
        let data_start = cursor + 8;
        let data_end = data_start
            .checked_add(chunk_len)
            .ok_or_else(|| "WAV chunk length overflow".to_owned())?;
        if data_end > riff_end {
            return Err(format!(
                "WAV chunk {:?} truncated (declared {} bytes, only {} bytes available)",
                String::from_utf8_lossy(chunk_id),
                chunk_len,
                riff_end.saturating_sub(data_start)
            ));
        }

        let chunk_data = &bytes[data_start..data_end];
        if chunk_id == b"fmt " {
            if chunk_data.len() < 16 {
                return Err("WAV fmt chunk shorter than 16 bytes".into());
            }
            let audio_format = u16::from_le_bytes([chunk_data[0], chunk_data[1]]);
            let channels = u16::from_le_bytes([chunk_data[2], chunk_data[3]]);
            let sample_rate =
                u32::from_le_bytes([chunk_data[4], chunk_data[5], chunk_data[6], chunk_data[7]]);
            let byte_rate =
                u32::from_le_bytes([chunk_data[8], chunk_data[9], chunk_data[10], chunk_data[11]]);
            let block_align = u16::from_le_bytes([chunk_data[12], chunk_data[13]]);
            let bits_per_sample = u16::from_le_bytes([chunk_data[14], chunk_data[15]]);
            if audio_format != 1 {
                return Err(format!(
                    "unsupported WAV audio format {audio_format} (expected PCM=1)"
                ));
            }
            if channels != CHANNELS {
                return Err(format!(
                    "unsupported WAV channel count {channels} (expected mono=1)"
                ));
            }
            if !(MIN_INPUT_SAMPLE_RATE..=MAX_INPUT_SAMPLE_RATE).contains(&sample_rate) {
                return Err(format!(
                    "unsupported WAV sample rate {sample_rate} Hz (expected {MIN_INPUT_SAMPLE_RATE}..={MAX_INPUT_SAMPLE_RATE} Hz)"
                ));
            }
            if bits_per_sample != BITS_PER_SAMPLE {
                return Err(format!(
                    "unsupported WAV bit depth {bits_per_sample} (expected 16-bit PCM)"
                ));
            }
            let expected_byte_rate = sample_rate * u32::from(BLOCK_ALIGN);
            if block_align != BLOCK_ALIGN || byte_rate != expected_byte_rate {
                return Err(format!(
                    "inconsistent WAV fmt parameters (block_align={block_align}, byte_rate={byte_rate}, expected_byte_rate={expected_byte_rate})"
                ));
            }
            fmt_sample_rate = Some(sample_rate);
        } else if chunk_id == b"data" {
            if fmt_sample_rate.is_none() {
                return Err("WAV data chunk appeared before fmt chunk".into());
            }
            if !chunk_data.len().is_multiple_of(usize::from(BLOCK_ALIGN)) {
                return Err(format!(
                    "WAV data chunk length {} is not aligned to {BLOCK_ALIGN}-byte PCM16 samples",
                    chunk_data.len()
                ));
            }
            pcm_slice = Some(chunk_data);
            break;
        }

        // RIFF chunks are word-aligned (pad byte when length is odd).
        cursor = data_end + (chunk_len & 1);
    }

    let Some(sample_rate) = fmt_sample_rate else {
        return Err("WAV file missing fmt chunk".into());
    };
    let Some(data) = pcm_slice else {
        return Err("WAV file missing data chunk".into());
    };

    let sample_count = data.len() / 2;
    let max_input_samples = ((MAX_CLIP_SAMPLES as u128) * u128::from(sample_rate))
        .div_ceil(u128::from(SAMPLE_RATE)) as usize;
    if sample_count > max_input_samples {
        return Err(format!(
            "WAV clip duration exceeds 180s cap ({sample_count} samples at {sample_rate} Hz)"
        ));
    }

    let mut samples = Vec::with_capacity(sample_count);
    for &pair in data.as_chunks::<2>().0 {
        samples.push(i16::from_le_bytes(pair));
    }
    Ok((sample_rate, samples))
}

/// Writes a valid 22,050 Hz mono PCM16 RIFF/WAVE file.
fn write_pcm16_mono_22050_wav(path: &Path, samples: &[i16]) -> Result<(), String> {
    write_pcm16_mono_wav_at_rate(path, samples, SAMPLE_RATE)
}

fn write_pcm16_mono_wav_at_rate(
    path: &Path,
    samples: &[i16],
    sample_rate: u32,
) -> Result<(), String> {
    let data_bytes = samples
        .len()
        .checked_mul(2)
        .and_then(|len| u32::try_from(len).ok())
        .ok_or_else(|| "mixed narration WAV exceeds 4 GiB RIFF limit".to_owned())?;
    let riff_size = data_bytes
        .checked_add(36)
        .ok_or_else(|| "mixed narration WAV exceeds 4 GiB RIFF limit".to_owned())?;
    let byte_rate = sample_rate * u32::from(BLOCK_ALIGN);

    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&CHANNELS.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&BLOCK_ALIGN.to_le_bytes());
    out.extend_from_slice(&BITS_PER_SAMPLE.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    fs::write(path, &out)
        .map_err(|error| format!("failed writing mixed WAV {}: {error}", path.display()))
}

#[derive(Debug, Clone)]
struct CaptionEvent {
    subtitle: Option<String>,
    kind: &'static str,
    label: String,
    start_video_tick: u64,
    audio_end_video_tick: u64,
    subtitle_end_video_tick: u64,
    pcm: Option<Arc<[i16]>>,
    is_speech: bool,
}

/// Transparent soft-knee limiter for mixed PCM16 sums: exact 1:1 passthrough
/// up to ±28,000, smoothly saturating asymptotically into ±32,767 when
/// overlapping SFX and speech combine past headroom so mixes never harsh-clip.
pub(crate) fn soft_limit_i16(sum: i32) -> i16 {
    const KNEE: i32 = 28_000;
    const HEADROOM: f64 = 4_767.0; // 32_767 - 28_000
    let abs = sum.unsigned_abs();
    if abs <= KNEE as u32 {
        return sum as i16;
    }
    let excess = f64::from(abs - KNEE as u32);
    let compressed = (KNEE as f64) + HEADROOM * (excess / (excess + HEADROOM));
    let mag = compressed.round().min(32_767.0) as i32;
    if sum < 0 { -mag as i16 } else { mag as i16 }
}

/// Unified subtitle + narration/dialogue + overlay SFX audio scheduler
/// operating in 60 Hz video timeline ticks (`video_tick = title_card_ticks + sim_tick`).
#[derive(Debug, Default)]
pub struct CaptionTimeline {
    events: Vec<CaptionEvent>,
    /// Monotonic speech serialization clock (captions + voiced character `say`).
    next_free_tick: u64,
    /// Latest ending tick across any scheduled overlay SFX clip.
    sfx_end_tick: u64,
}

impl CaptionTimeline {
    pub fn clip_count(&self) -> usize {
        self.events.len()
    }

    /// Returns `true` when any audio (spoken TTS or procedural SFX) was scheduled.
    pub fn has_audio(&self) -> bool {
        self.events
            .iter()
            .any(|event| event.pcm.as_ref().is_some_and(|p| !p.is_empty()))
    }

    /// Returns `true` when any spoken narration or voiced dialogue clip was scheduled.
    pub fn has_speech_audio(&self) -> bool {
        self.events
            .iter()
            .any(|event| event.is_speech && event.pcm.as_ref().is_some_and(|p| !p.is_empty()))
    }

    /// Monotonic 60 Hz video tick by which all scheduled spoken captions and
    /// character dialogue clips have finished (used to serialize blocking speech
    /// without stalling on trailing overlay SFX).
    pub fn speech_drain_tick(&self) -> u64 {
        self.next_free_tick
    }

    /// Monotonic 60 Hz video tick by which all scheduled captions, speech clips,
    /// and overlay SFX have finished playing (including trailing pad).
    pub fn drain_until_tick(&self) -> u64 {
        self.next_free_tick.max(self.sfx_end_tick)
    }

    /// Computes the end tick that an overlay SFX beat with `sample_count`
    /// samples would reach when triggered at `now_video_tick`.
    pub fn project_sfx_end(&self, now_video_tick: u64, sample_count: usize) -> u64 {
        let clip_ticks = samples_to_sim_ticks_ceil(sample_count).max(1);
        now_video_tick.saturating_add(clip_ticks)
    }

    /// Schedules a deterministic procedural SFX clip directly at `now_video_tick`
    /// (overlaying speech and parallel action without pushing the speech clock),
    /// returning the 60 Hz video tick when the SFX clip finishes.
    pub fn schedule_sfx_shared(&mut self, now_video_tick: u64, pcm: Arc<[i16]>) -> u64 {
        self.schedule_sfx_labeled_shared(now_video_tick, "sfx", pcm)
    }

    /// Schedules a labeled deterministic procedural SFX clip at `now_video_tick`.
    pub fn schedule_sfx_labeled_shared(
        &mut self,
        now_video_tick: u64,
        label: &str,
        pcm: Arc<[i16]>,
    ) -> u64 {
        let end_tick = self.project_sfx_end(now_video_tick, pcm.len());
        if !pcm.is_empty() {
            self.events.push(CaptionEvent {
                subtitle: None,
                kind: "sfx",
                label: label.to_owned(),
                start_video_tick: now_video_tick,
                audio_end_video_tick: end_tick,
                subtitle_end_video_tick: now_video_tick,
                pcm: Some(pcm),
                is_speech: false,
            });
            self.sfx_end_tick = self.sfx_end_tick.max(end_tick);
        }
        end_tick
    }

    /// Returns currently sounding or queued-ahead audio clips extending past
    /// `now_video_tick` (capped to 8 entries for compact session telemetry).
    /// Currently sounding clips (`start_video_tick <= now_video_tick`) are
    /// prioritized ahead of queued upcoming clips so a long speech queue never
    /// hides an immediately playing SFX.
    pub fn active_audio(
        &self,
        now_video_tick: u64,
    ) -> Vec<spacewars_control::StageSessionActiveAudio> {
        let mut active: Vec<&CaptionEvent> = self
            .events
            .iter()
            .filter(|event| {
                event.pcm.as_ref().is_some_and(|p| !p.is_empty())
                    && event.audio_end_video_tick > now_video_tick
            })
            .collect();
        active.sort_by_key(|event| {
            let queued = event.start_video_tick > now_video_tick;
            (queued, event.start_video_tick, event.audio_end_video_tick)
        });
        active
            .into_iter()
            .take(8)
            .map(|event| {
                let rem_ticks = event.audio_end_video_tick.saturating_sub(now_video_tick);
                let remaining_seconds =
                    ((rem_ticks as f64 / SIM_HZ as f64) * 100.0).round() / 100.0;
                spacewars_control::StageSessionActiveAudio {
                    kind: event.kind.to_owned(),
                    label: event.label.clone(),
                    remaining_seconds,
                }
            })
            .collect()
    }

    /// Computes the `(start_tick, end_tick)` that [`Self::schedule_shared`]
    /// would occupy without mutating the timeline (used to enforce film
    /// duration budgets upfront before committing non-blocking captions).
    pub fn project_caption_end(
        &self,
        now_video_tick: u64,
        text: &str,
        sample_count: Option<usize>,
        pad_seconds: f32,
        explicit_hold_seconds: Option<f32>,
    ) -> u64 {
        let start_tick = now_video_tick.max(self.next_free_tick);
        let pad_ticks = seconds_to_sim_ticks(pad_seconds);
        let hold_ticks = explicit_hold_seconds.map(seconds_to_sim_ticks);
        let total = if let Some(samples) = sample_count.filter(|&n| n > 0) {
            let clip_ticks = samples_to_sim_ticks_ceil(samples).max(1);
            let narrated_total = clip_ticks.saturating_add(pad_ticks);
            hold_ticks.map_or(narrated_total, |min_hold| narrated_total.max(min_hold))
        } else {
            let readable = seconds_to_sim_ticks(readable_caption_hold_seconds(text)).max(1);
            hold_ticks.unwrap_or(readable)
        };
        start_tick.saturating_add(total)
    }

    /// Computes the `(start_tick, end_tick)` that [`Self::schedule_dialogue_shared`]
    /// would occupy without mutating the timeline.
    pub fn project_dialogue_interval(
        &self,
        now_video_tick: u64,
        sample_count: usize,
        pad_seconds: f32,
        explicit_hold_seconds: Option<f32>,
    ) -> (u64, u64) {
        let start_tick = now_video_tick.max(self.next_free_tick);
        let pad_ticks = seconds_to_sim_ticks(pad_seconds);
        let clip_ticks = samples_to_sim_ticks_ceil(sample_count).max(1);
        let narrated_total = clip_ticks.saturating_add(pad_ticks);
        let total = explicit_hold_seconds
            .map(seconds_to_sim_ticks)
            .map_or(narrated_total, |min_hold| narrated_total.max(min_hold));
        (start_tick, start_tick.saturating_add(total))
    }

    /// Schedules a narrated or silent narrator caption starting at
    /// `now_video_tick` (or immediately after any still-playing prior clip so
    /// lines never collide), returning the 60 Hz video tick when this caption's
    /// wait window ends. Empty synthesized PCM falls back cleanly to a readable
    /// silent hold without reporting spoken audio.
    pub fn schedule(
        &mut self,
        now_video_tick: u64,
        text: String,
        pcm: Option<Vec<i16>>,
        pad_seconds: f32,
        explicit_hold_seconds: Option<f32>,
    ) -> u64 {
        self.schedule_shared(
            now_video_tick,
            text,
            pcm.map(Arc::from),
            pad_seconds,
            explicit_hold_seconds,
        )
    }

    pub fn schedule_shared(
        &mut self,
        now_video_tick: u64,
        text: String,
        pcm: Option<Arc<[i16]>>,
        pad_seconds: f32,
        explicit_hold_seconds: Option<f32>,
    ) -> u64 {
        let pcm = pcm.filter(|samples| !samples.is_empty());
        let start_tick = now_video_tick.max(self.next_free_tick);
        let pad_ticks = seconds_to_sim_ticks(pad_seconds);
        let hold_ticks = explicit_hold_seconds.map(seconds_to_sim_ticks);

        let (speech_ticks, end_tick) = if let Some(ref samples) = pcm {
            let clip_ticks = samples_to_sim_ticks_ceil(samples.len()).max(1);
            let narrated_total = clip_ticks.saturating_add(pad_ticks);
            let total = hold_ticks.map_or(narrated_total, |min_hold| narrated_total.max(min_hold));
            (
                clip_ticks.max(hold_ticks.unwrap_or(0)),
                start_tick.saturating_add(total),
            )
        } else {
            let readable = seconds_to_sim_ticks(readable_caption_hold_seconds(&text)).max(1);
            let duration = hold_ticks.unwrap_or(readable);
            (duration, start_tick.saturating_add(duration))
        };

        // Keep the subtitle visible through the speech + small grace tail,
        // clearing cleanly by `end_tick`.
        let subtitle_end = start_tick
            .saturating_add(speech_ticks)
            .saturating_add(pad_ticks / 2)
            .min(end_tick);

        let audio_end = pcm.as_ref().map_or(start_tick, |samples| {
            start_tick.saturating_add(samples_to_sim_ticks_ceil(samples.len()).max(1))
        });
        let label: String = text.trim().chars().take(28).collect();
        self.events.push(CaptionEvent {
            subtitle: Some(text),
            kind: "caption",
            label,
            start_video_tick: start_tick,
            audio_end_video_tick: audio_end,
            subtitle_end_video_tick: subtitle_end,
            pcm,
            is_speech: true,
        });
        self.next_free_tick = end_tick;
        end_tick
    }

    /// Schedules audio-only spoken character dialogue (paired with an in-world
    /// speech bubble rather than the bottom narrator subtitle bar) on the same
    /// non-overlapping audio clock, returning `(start_video_tick, end_video_tick)`.
    pub fn schedule_dialogue(
        &mut self,
        now_video_tick: u64,
        pcm: Vec<i16>,
        pad_seconds: f32,
        explicit_hold_seconds: Option<f32>,
    ) -> (u64, u64) {
        self.schedule_dialogue_shared(
            now_video_tick,
            Arc::from(pcm),
            pad_seconds,
            explicit_hold_seconds,
        )
    }

    pub fn schedule_dialogue_shared(
        &mut self,
        now_video_tick: u64,
        pcm: Arc<[i16]>,
        pad_seconds: f32,
        explicit_hold_seconds: Option<f32>,
    ) -> (u64, u64) {
        self.schedule_dialogue_labeled_shared(
            now_video_tick,
            "dialogue",
            pcm,
            pad_seconds,
            explicit_hold_seconds,
        )
    }

    pub fn schedule_dialogue_labeled_shared(
        &mut self,
        now_video_tick: u64,
        label: &str,
        pcm: Arc<[i16]>,
        pad_seconds: f32,
        explicit_hold_seconds: Option<f32>,
    ) -> (u64, u64) {
        let (start_tick, end_tick) = self.project_dialogue_interval(
            now_video_tick,
            pcm.len(),
            pad_seconds,
            explicit_hold_seconds,
        );
        let audio_end = if pcm.is_empty() {
            start_tick
        } else {
            start_tick.saturating_add(samples_to_sim_ticks_ceil(pcm.len()).max(1))
        };

        self.events.push(CaptionEvent {
            subtitle: None,
            kind: "say",
            label: label.to_owned(),
            start_video_tick: start_tick,
            audio_end_video_tick: audio_end,
            subtitle_end_video_tick: start_tick,
            pcm: (!pcm.is_empty()).then_some(pcm),
            is_speech: true,
        });
        self.next_free_tick = end_tick;
        (start_tick, end_tick)
    }

    /// Returns the caption text active on the bottom subtitle bar at `video_tick`.
    pub fn active_subtitle(&self, video_tick: u64) -> Option<&str> {
        self.events
            .iter()
            .rev()
            .find(|event| {
                event.subtitle.is_some()
                    && video_tick >= event.start_video_tick
                    && video_tick < event.subtitle_end_video_tick
            })
            .and_then(|event| event.subtitle.as_deref())
    }

    /// Mixes all scheduled PCM clips onto an exact-length 22,050 Hz mono PCM16
    /// buffer matching `total_frames` at `fps` (padding with silence or trimming
    /// cleanly to the exact rounded video duration) and writes the WAV file.
    pub fn write_mixed_wav(
        &self,
        path: &Path,
        total_frames: u64,
        fps: u32,
    ) -> Result<usize, String> {
        let exact_samples = samples_for_video_frames(total_frames, fps);
        let mut accum = vec![0i32; exact_samples];
        let mut active_tracks = vec![0u8; exact_samples];
        for event in &self.events {
            let Some(ref pcm) = event.pcm else {
                continue;
            };
            let start = tick_to_sample(event.start_video_tick);
            if start >= exact_samples {
                continue;
            }
            let writable = pcm.len().min(exact_samples - start);
            for ((dst, count), &src) in accum[start..start + writable]
                .iter_mut()
                .zip(active_tracks[start..start + writable].iter_mut())
                .zip(pcm[..writable].iter())
            {
                *dst = dst.saturating_add(i32::from(src));
                *count = count.saturating_add(1);
            }
        }
        // Apply soft-knee limiting only where multiple tracks overlap so
        // isolated speech or isolated SFX preserve exact PCM16 peaks.
        let mixed: Vec<i16> = accum
            .into_iter()
            .zip(active_tracks)
            .map(|(sample, tracks)| {
                if tracks > 1 {
                    soft_limit_i16(sample)
                } else {
                    sample.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
                }
            })
            .collect();
        write_pcm16_mono_22050_wav(path, &mixed)?;
        Ok(exact_samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_writer_and_strict_parser_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tone.wav");
        let input = vec![0i16, 1200, -1200, i16::MAX, i16::MIN, 42];
        write_pcm16_mono_22050_wav(&path, &input).unwrap();
        let bytes = fs::read(&path).unwrap();
        let parsed = parse_pcm16_mono_22050_wav(&bytes).unwrap();
        assert_eq!(parsed, input);
    }

    #[test]
    fn wav_parser_rejects_truncated_wrong_rate_oversize_and_non_pcm() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("valid.wav");
        write_pcm16_mono_22050_wav(&path, &[10, 20, 30, 40]).unwrap();
        let valid = fs::read(&path).unwrap();

        // Truncated data payload.
        assert!(parse_pcm16_mono_22050_wav(&valid[..valid.len() - 2]).is_err());

        // Wrong sample rate (44,100 Hz) fails strict 22,050 check and mismatched byte_rate.
        let mut wrong_rate = valid.clone();
        wrong_rate[24..28].copy_from_slice(&44_100u32.to_le_bytes());
        assert!(parse_pcm16_mono_22050_wav(&wrong_rate).is_err());
        assert!(parse_pcm16_mono_wav_resampled(&wrong_rate).is_err());

        // Stereo instead of mono.
        let mut stereo = valid.clone();
        stereo[22..24].copy_from_slice(&2u16.to_le_bytes());
        assert!(parse_pcm16_mono_22050_wav(&stereo).is_err());

        // Non-PCM format (IEEE float = 3).
        let mut float_fmt = valid;
        float_fmt[20..22].copy_from_slice(&3u16.to_le_bytes());
        assert!(parse_pcm16_mono_22050_wav(&float_fmt).is_err());

        // Duration exceeding 180s at 8 kHz (185 s = 1,480,000 samples = 2.96 MiB < 16 MiB
        // file cap, yet exceeds resampled 180s sample budget).
        let oversize_path = dir.path().join("long8k.wav");
        let long_samples = vec![1i16; 1_480_000];
        write_pcm16_mono_wav_at_rate(&oversize_path, &long_samples, 8_000).unwrap();
        let err = parse_pcm16_mono_wav_resampled(&fs::read(&oversize_path).unwrap()).unwrap_err();
        assert!(err.contains("180s"), "unexpected error: {err}");
    }

    #[test]
    fn wav_resampler_converts_16khz_piper_output_to_22050hz() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("piper16k.wav");
        // 0.25 s at 16,000 Hz = 4,000 samples -> ~5,513 samples at 22,050 Hz.
        let input = vec![1500i16; 4_000];
        write_pcm16_mono_wav_at_rate(&path, &input, 16_000).unwrap();
        let resampled = parse_pcm16_mono_wav_resampled(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(resampled.len(), 5_513);
        assert!(resampled.iter().all(|&s| (s - 1500).abs() <= 1));
    }

    #[test]
    fn voice_routing_never_silently_substitutes_unrelated_voices() {
        let dir = tempfile::tempdir().unwrap();
        let fake_bin = dir.path().join("piper");
        fs::write(&fake_bin, b"#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&fake_bin, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let gb_path = dir.path().join("en_GB-northern_english_male-medium.onnx");
        let us_path = dir.path().join("en_US-lessac-medium.onnx");
        for p in [&gb_path, &us_path] {
            fs::write(p, b"onnx").unwrap();
            fs::write(piper_sidecar_path(p), b"{}").unwrap();
        }
        // Unusable models (missing sidecar, spaces, leading hyphen) must be ignored.
        fs::write(dir.path().join("no_sidecar.onnx"), b"onnx").unwrap();
        fs::write(dir.path().join("bad name.onnx"), b"onnx").unwrap();
        fs::write(dir.path().join("bad name.onnx.json"), b"{}").unwrap();
        fs::write(dir.path().join("-badflag.onnx"), b"onnx").unwrap();
        fs::write(dir.path().join("-badflag.onnx.json"), b"{}").unwrap();

        let cfg = TtsConfig {
            backend: FilmTtsBackend::Auto,
            piper_bin: Some(fake_bin.clone()),
            piper_model: None,
            piper_voice_dirs: vec![dir.path().to_path_buf()],
        };
        let avail = discover_tts(&cfg);
        assert_eq!(avail.piper_voices.len(), 2);

        let narrator = SystemNarrator::new(dir.path(), cfg).unwrap();
        // Generic English locales + named stems resolve to matching Piper models.
        assert!(matches!(
            narrator.resolve_route("en-gb"),
            Ok(VoiceRoute::Piper { model, .. }) if model.name == "en_GB-northern_english_male-medium"
        ));
        assert!(matches!(
            narrator.resolve_route("en-us"),
            Ok(VoiceRoute::Piper { model, .. }) if model.name == "en_US-lessac-medium"
        ));
        assert!(matches!(
            narrator.resolve_route("lessac"),
            Ok(VoiceRoute::Piper { model, .. }) if model.name == "en_US-lessac-medium"
        ));
        // Unmatched non-English locale and espeak variants preserve espeak-ng in Auto mode.
        assert_eq!(
            narrator.resolve_route("fr").unwrap(),
            VoiceRoute::Espeak("fr".into())
        );
        assert_eq!(
            narrator.resolve_route("en-us+f3").unwrap(),
            VoiceRoute::Espeak("en-us+f3".into())
        );
        // Explicit unavailable Piper voice errors instead of substituting an unrelated model.
        assert!(narrator.resolve_route("piper:no_such_model").is_err());

        // Forced espeak-ng ignores stale Piper env/config paths completely.
        let espeak_cfg = TtsConfig {
            backend: FilmTtsBackend::Espeak,
            piper_bin: Some(dir.path().join("nonexistent-piper")),
            piper_model: Some(dir.path().join("nonexistent.onnx")),
            piper_voice_dirs: Vec::new(),
        };
        let espeak_narrator = SystemNarrator::new(dir.path(), espeak_cfg).unwrap();
        assert_eq!(
            espeak_narrator.resolve_route("en-gb").unwrap(),
            VoiceRoute::Espeak("en-gb".into())
        );
    }

    #[test]
    fn caption_timeline_prevents_overlap_handles_empty_pcm_and_mixes_exact_duration() {
        let mut timeline = CaptionTimeline::default();
        // Empty PCM (e.g. punctuation-only synthesis) falls back to silent hold without has_audio.
        let silent_end = timeline.schedule(0, "...".into(), Some(Vec::new()), 0.25, None);
        assert!(silent_end >= 90);
        assert!(!timeline.has_audio());

        let mut timeline = CaptionTimeline::default();
        // 0.5 s clip at 22,050 Hz = 11,025 samples = 30 ticks at 60 Hz.
        let clip_a = vec![1000i16; 11_025];
        let clip_b = vec![2000i16; 11_025];

        let end_a = timeline.schedule(60, "Line one".into(), Some(clip_a), 0.25, None);
        assert_eq!(end_a, 60 + 30 + 15);
        assert_eq!(timeline.active_subtitle(60), Some("Line one"));
        assert_eq!(timeline.active_subtitle(90), Some("Line one"));

        // Second non-blocking caption queued at tick 70 must wait until `end_a` (105).
        let end_b = timeline.schedule(70, "Line two".into(), Some(clip_b), 0.25, None);
        assert_eq!(end_b, 105 + 30 + 15);
        assert_eq!(timeline.drain_until_tick(), 150);
        assert_eq!(timeline.active_subtitle(105), Some("Line two"));
        assert_eq!(timeline.active_subtitle(150), None);

        // Dialogue clip queued at tick 120 must wait until `end_b` (150) and
        // must NOT show on the bottom narrator subtitle bar.
        let clip_c = vec![-1500i16; 11_025];
        let (start_c, end_c) = timeline.schedule_dialogue(120, clip_c, 0.25, None);
        assert_eq!(start_c, 150);
        assert_eq!(end_c, 195);
        assert_eq!(timeline.active_subtitle(150), None);
        assert_eq!(timeline.active_subtitle(165), None);

        // Mix for 120 frames at 30 fps (= 4.0 s = 88,200 samples exactly).
        let dir = tempfile::tempdir().unwrap();
        let mixed_path = dir.path().join("mix.wav");
        let written = timeline.write_mixed_wav(&mixed_path, 120, 30).unwrap();
        assert_eq!(written, 88_200);
        let parsed = parse_pcm16_mono_22050_wav(&fs::read(&mixed_path).unwrap()).unwrap();
        assert_eq!(parsed.len(), 88_200);
        assert_eq!(parsed[0], 0);
        assert_eq!(parsed[tick_to_sample(60)], 1000);
        assert_eq!(parsed[tick_to_sample(105)], 2000);
        assert_eq!(parsed[tick_to_sample(150)], -1500);
        assert_eq!(parsed[88_199], 0);
    }

    #[cfg(unix)]
    #[test]
    fn system_narrator_piper_is_deterministic_handles_large_stderr_and_kills_descendants_on_timeout()
     {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let voice_path = dir.path().join("en_US-lessac-medium.onnx");
        fs::write(&voice_path, b"fake-onnx").unwrap();
        fs::write(piper_sidecar_path(&voice_path), b"{}").unwrap();

        let template_wav = dir.path().join("template.wav");
        write_pcm16_mono_22050_wav(&template_wav, &[500, -500, 1000, -1000]).unwrap();

        // 1. Deterministic flags + >64 KiB stderr drain without SIGPIPE.
        let fake_piper = dir.path().join("fake-piper");
        let args_log = dir.path().join("args.txt");
        let stdin_log = dir.path().join("stdin.txt");
        fs::write(
            &fake_piper,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"{}\"\ncat > \"{}\"\nhead -c 65536 /dev/zero | tr '\\0' 'x' >&2\nout=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"-f\" ]; then out=\"$2\"; shift 2; else shift; fi\ndone\ncp \"{}\" \"$out\"\n",
                args_log.display(),
                stdin_log.display(),
                template_wav.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&fake_piper, fs::Permissions::from_mode(0o755)).unwrap();

        let config = TtsConfig {
            backend: FilmTtsBackend::Piper,
            piper_bin: Some(fake_piper),
            piper_model: Some(voice_path.clone()),
            piper_voice_dirs: Vec::new(),
        };
        let mut narrator = SystemNarrator::new(dir.path(), config).unwrap();
        let pcm = narrator
            .synthesize("Hello clock!", "en-us", 165, 0)
            .unwrap();
        assert_eq!(pcm, vec![500, -500, 1000, -1000]);
        assert_eq!(narrator.backend_label().as_deref(), Some("piper"));
        assert_eq!(
            fs::read_to_string(&stdin_log).unwrap().trim(),
            "Hello clock!"
        );
        let logged_args = fs::read_to_string(&args_log).unwrap();
        assert!(logged_args.contains(&voice_path.display().to_string()));
        assert!(logged_args.contains("--noise-scale\n0\n"));
        assert!(logged_args.contains("--noise-w-scale\n0\n"));
        assert!(!dir.path().join("piper-clip-0000.wav").exists());

        // 2. Timeout kills descendant processes holding pipes open instead of blocking.
        let hanging_piper = dir.path().join("hanging-piper");
        fs::write(&hanging_piper, "#!/bin/sh\nsleep 30 &\nwait\n").unwrap();
        fs::set_permissions(&hanging_piper, fs::Permissions::from_mode(0o755)).unwrap();
        let hang_cfg = TtsConfig {
            backend: FilmTtsBackend::Piper,
            piper_bin: Some(hanging_piper),
            piper_model: Some(voice_path),
            piper_voice_dirs: Vec::new(),
        };
        let mut hang_narrator = SystemNarrator::new(dir.path(), hang_cfg)
            .unwrap()
            .with_timeout(Duration::from_millis(250));
        let started = Instant::now();
        let err = hang_narrator
            .synthesize("Timeout check", "en-us", 165, 1)
            .unwrap_err();
        assert!(err.contains("timed out"), "unexpected error: {err}");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "timeout blocked on descendant process ({:?})",
            started.elapsed()
        );
    }

    #[test]
    fn tick_to_sample_is_drift_free() {
        assert_eq!(tick_to_sample(60), 22_050);
        assert_eq!(tick_to_sample(120), 44_100);
        assert_eq!(samples_for_video_frames(30, 30), 22_050);
        assert_eq!(samples_for_video_frames(60, 60), 22_050);
        // Exact tick recovery for `Hold { seconds: t as f32 / 60.0 }` across 180s.
        for ticks in 1..=10_800u64 {
            assert_eq!(seconds_to_sim_ticks(ticks as f32 / 60.0), ticks);
        }
    }

    #[test]
    fn caching_narrator_reuses_pcm_and_tracks_backend_label_per_pass() {
        struct CountingNarrator {
            calls: usize,
            last: Option<&'static str>,
        }
        impl Narrator for CountingNarrator {
            fn synthesize(
                &mut self,
                _text: &str,
                voice: &str,
                _rate_wpm: u16,
                _clip_index: usize,
            ) -> Result<Vec<i16>, String> {
                self.calls += 1;
                self.last = if voice.starts_with("espeak:") {
                    Some("espeak-ng")
                } else {
                    Some("piper")
                };
                Ok(vec![42i16; 100])
            }
            fn last_clip_backend(&self) -> Option<&'static str> {
                self.last
            }
        }

        let mut cached = CachingNarrator::new(CountingNarrator {
            calls: 0,
            last: None,
        });
        // Take 1 uses both Piper and espeak-ng.
        let p1 = cached.synthesize("Hello", "en-gb", 175, 0).unwrap();
        let e1 = cached
            .synthesize("Quack", "espeak:en-us+f3", 175, 1)
            .unwrap();
        assert_eq!(p1.len(), 100);
        assert_eq!(e1.len(), 100);
        assert_eq!(cached.inner.calls, 2);
        assert_eq!(cached.backend_label().as_deref(), Some("piper+espeak-ng"));

        // Take 2 (after rewind dropping espeak line) hits cache and reports only "piper".
        cached.reset_usage_tracking();
        let p2 = cached.synthesize("Hello", "en-gb", 175, 0).unwrap();
        assert_eq!(p2, p1);
        assert_eq!(
            cached.inner.calls, 2,
            "expected zero re-synthesis on cache hit"
        );
        assert_eq!(cached.backend_label().as_deref(), Some("piper"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn terminate_linux_tree_never_signals_after_lost_ownership_and_reaps_only_after_signaling() {
        use nix::libc;
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

        // 1. SIGCHLD sigaction validator rejects BOTH SIG_IGN and SA_NOCLDWAIT (B1).
        assert!(check_sigchld_action(libc::SIG_DFL, 0).is_ok());
        assert!(check_sigchld_action(libc::SIG_IGN, 0).is_err());
        assert!(check_sigchld_action(libc::SIG_DFL, libc::SA_NOCLDWAIT).is_err());

        // 2. Lost ownership (e.g. already reaped / ECHILD): ZERO signals and ZERO reap.
        let mut signals = Vec::new();
        let mut reaped = 0usize;
        terminate_linux_tree_with_ops(
            || LinuxChildState::Lost,
            |sig| signals.push(sig),
            || reaped += 1,
            Duration::from_millis(50),
            Duration::from_millis(5),
        );
        assert!(
            signals.is_empty(),
            "must never signal after Lost: {signals:?}"
        );
        assert_eq!(reaped, 0);

        // 3. Initially exited zombie: skips SIGTERM, sends SIGKILL while PGID pinned, then REAP (Q1).
        let init_zombie: std::cell::RefCell<Vec<&'static str>> =
            std::cell::RefCell::new(Vec::new());
        terminate_linux_tree_with_ops(
            || LinuxChildState::ExitedZombie,
            |sig| {
                init_zombie.borrow_mut().push(if sig == libc::SIGKILL {
                    "SIGKILL"
                } else {
                    "OTHER"
                });
            },
            || init_zombie.borrow_mut().push("REAP"),
            Duration::from_millis(50),
            Duration::from_millis(5),
        );
        assert_eq!(*init_zombie.borrow(), vec!["SIGKILL", "REAP"]);

        // 4. Leader exits to zombie during SIGTERM grace: SIGTERM, then SIGKILL while
        //    leader is STILL unreaped (WNOWAIT), then exactly ONE reap after SIGKILL!
        let events: std::cell::RefCell<Vec<&'static str>> = std::cell::RefCell::new(Vec::new());
        let mut polls = 0usize;
        terminate_linux_tree_with_ops(
            || {
                polls += 1;
                if polls == 1 {
                    LinuxChildState::Live
                } else {
                    LinuxChildState::ExitedZombie
                }
            },
            |sig| {
                events.borrow_mut().push(if sig == libc::SIGTERM {
                    "SIGTERM"
                } else if sig == libc::SIGKILL {
                    "SIGKILL"
                } else {
                    "OTHER"
                });
            },
            || events.borrow_mut().push("REAP"),
            Duration::from_millis(50),
            Duration::from_millis(5),
        );
        assert_eq!(*events.borrow(), vec!["SIGTERM", "SIGKILL", "REAP"]);

        // 5. Ownership lost immediately before SIGKILL escalation: stops with ZERO SIGKILL (Q1).
        let events2: std::cell::RefCell<Vec<&'static str>> = std::cell::RefCell::new(Vec::new());
        let mut polls2 = 0usize;
        terminate_linux_tree_with_ops(
            || {
                polls2 += 1;
                match polls2 {
                    1 => LinuxChildState::Live,
                    2 => LinuxChildState::ExitedZombie,
                    _ => LinuxChildState::Lost,
                }
            },
            |sig| {
                events2.borrow_mut().push(if sig == libc::SIGTERM {
                    "SIGTERM"
                } else {
                    "SIGKILL"
                });
            },
            || events2.borrow_mut().push("REAP"),
            Duration::from_millis(50),
            Duration::from_millis(5),
        );
        assert_eq!(*events2.borrow(), vec!["SIGTERM"]);

        // 6. Grace expiry with live leader throughout: SIGTERM -> SIGKILL -> REAP (Q1).
        let live_all: std::cell::RefCell<Vec<&'static str>> = std::cell::RefCell::new(Vec::new());
        terminate_linux_tree_with_ops(
            || LinuxChildState::Live,
            |sig| {
                live_all.borrow_mut().push(if sig == libc::SIGTERM {
                    "SIGTERM"
                } else {
                    "SIGKILL"
                });
            },
            || live_all.borrow_mut().push("REAP"),
            Duration::from_millis(25),
            Duration::from_millis(5),
        );
        assert_eq!(*live_all.borrow(), vec!["SIGTERM", "SIGKILL", "REAP"]);

        // 7. Real child whose leader exits quickly on SIGTERM while a grandchild in its
        //    process group installs SIG_IGN FIRST and ONLY THEN publishes its PID (N2).
        //    Observe grandchild termination via pidfd poll (immune to zombie-vs-reaped races!).
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("gc.pid");
        let script = dir.path().join("term-leaving-gc.py");
        let gc_code = r#"
import os, signal, time
signal.signal(signal.SIGTERM, signal.SIG_IGN)
tmp = __PID__ + ".tmp"
with open(tmp, "w") as f:
    f.write(f"{os.getpid()}\n")
os.replace(tmp, __PID__)
time.sleep(30)
"#
        .replace(
            "__PID__",
            &serde_json::to_string(&pid_file.to_string_lossy().as_ref()).unwrap(),
        );
        let script_src = r#"#!/usr/bin/env python3
import signal, subprocess, sys, time
subprocess.Popen([sys.executable, "-c", __GC_CODE__], stdin=subprocess.DEVNULL)
signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
time.sleep(30)
"#
        .replace("__GC_CODE__", &serde_json::to_string(&gc_code).unwrap());
        fs::write(&script, script_src).unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut cmd = Command::new(&script);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut tts = TtsChild::spawn(&mut cmd, "test-tts").unwrap();
        let wait_pid = Instant::now() + Duration::from_secs(3);
        while !pid_file.exists() && Instant::now() < wait_pid {
            thread::sleep(Duration::from_millis(15));
        }
        let gc_pid: i32 = fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let raw_gc_fd = unsafe { libc::syscall(libc::SYS_pidfd_open, gc_pid, 0u32) };
        assert!(
            raw_gc_fd >= 0,
            "failed opening pidfd for grandchild {gc_pid}"
        );
        let gc_fd = unsafe { OwnedFd::from_raw_fd(raw_gc_fd as i32) };

        terminate_process_tree(&mut tts);

        // `poll(gc_pidfd, POLLIN)` becomes readable the moment the grandchild exits,
        // even before init/subreaper collects the zombie (N2).
        let mut pfd = libc::pollfd {
            fd: gc_fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let poll_ret = unsafe { libc::poll(&mut pfd, 1, 2000) };
        assert!(
            poll_ret > 0 && (pfd.revents & libc::POLLIN) != 0,
            "grandchild {gc_pid} (with SIGTERM ignored before signal) survived terminate_process_tree"
        );
    }

    #[test]
    fn sfx_overlays_without_stalling_speech_clock_and_soft_limits_peaks() {
        let mut tl = CaptionTimeline::default();
        assert!(!tl.has_audio());
        assert!(!tl.has_speech_audio());

        // Schedule a 1.0s SFX at tick 60 (ends at tick 120).
        let sfx_end = tl.schedule_sfx_shared(60, Arc::from(vec![20_000i16; SAMPLE_RATE as usize]));
        assert_eq!(sfx_end, 120);
        assert!(tl.has_audio());
        assert!(!tl.has_speech_audio());
        assert_eq!(tl.speech_drain_tick(), 0);
        assert_eq!(tl.drain_until_tick(), 120);

        // Spoken dialogue scheduled at tick 60 starts immediately at tick 60 (overlapping SFX!).
        let (say_start, say_end) = tl.schedule_dialogue_shared(
            60,
            Arc::from(vec![20_000i16; SAMPLE_RATE as usize / 2]),
            0.0,
            None,
        );
        assert_eq!(say_start, 60);
        assert_eq!(say_end, 90);
        assert!(tl.has_speech_audio());
        assert_eq!(tl.speech_drain_tick(), 90);
        assert_eq!(tl.drain_until_tick(), 120);

        // Soft limiter passes <= 28_000 bit-for-bit and smoothly compresses 40_000 below 32_767.
        assert_eq!(soft_limit_i16(28_000), 28_000);
        assert_eq!(soft_limit_i16(-28_000), -28_000);
        let compressed = soft_limit_i16(40_000);
        assert!(compressed > 28_000 && compressed < 32_767);
        assert_eq!(soft_limit_i16(-40_000), -compressed);

        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("mix.wav");
        tl.write_mixed_wav(&wav, 60, 30).unwrap(); // 2.0s @ 30fps
        let parsed = parse_pcm16_mono_22050_wav(&fs::read(&wav).unwrap()).unwrap();
        // At 1.0s (tick 60), both 20_000 speech + 20_000 SFX overlap -> soft-limited cleanly!
        assert_eq!(parsed[tick_to_sample(60) + 10], compressed);
        // At 1.75s (tick 105), speech has finished, SFX continues alone -> exact 20_000!
        assert_eq!(parsed[tick_to_sample(105)], 20_000);

        // Single-track loud speech peaks (32_767) pass through untouched without attenuation.
        let mut solo = CaptionTimeline::default();
        solo.schedule_dialogue_labeled_shared(
            0,
            "clock.duck",
            Arc::from(vec![i16::MAX; SAMPLE_RATE as usize]),
            0.0,
            None,
        );
        solo.schedule_sfx_labeled_shared(
            30,
            "thunder",
            Arc::from(vec![10_000i16; SAMPLE_RATE as usize]),
        );
        let active_at_45 = solo.active_audio(45);
        assert_eq!(active_at_45.len(), 2);
        assert_eq!(active_at_45[0].kind, "say");
        assert_eq!(active_at_45[0].label, "clock.duck");
        assert_eq!(active_at_45[1].kind, "sfx");
        assert_eq!(active_at_45[1].label, "thunder");
        assert!(solo.active_audio(120).is_empty());

        // S1: Currently sounding SFX must appear ahead of queued upcoming
        // captions even when >= 8 non-blocking captions are already queued.
        let mut queued = CaptionTimeline::default();
        for idx in 0..9 {
            queued.schedule_shared(
                0,
                format!("Queued caption {idx}"),
                Some(Arc::from(vec![500i16; SAMPLE_RATE as usize])),
                0.0,
                None,
            );
        }
        queued.schedule_sfx_labeled_shared(
            0,
            "thunder",
            Arc::from(vec![10_000i16; SAMPLE_RATE as usize]),
        );
        let active_now = queued.active_audio(0);
        assert_eq!(active_now.len(), 8);
        assert!(
            active_now
                .iter()
                .take(2)
                .any(|item| item.kind == "sfx" && item.label == "thunder"),
            "immediately sounding thunder SFX must surface ahead of queued captions: {active_now:?}"
        );

        let mut solo_peak = CaptionTimeline::default();
        solo_peak.schedule_dialogue_shared(0, Arc::from(vec![i16::MAX; 1000]), 0.0, None);
        let solo_wav = dir.path().join("solo.wav");
        solo_peak.write_mixed_wav(&solo_wav, 30, 30).unwrap();
        let solo_parsed = parse_pcm16_mono_22050_wav(&fs::read(&solo_wav).unwrap()).unwrap();
        assert_eq!(solo_parsed[10], i16::MAX);
    }

    #[cfg(unix)]
    #[test]
    fn cancel_check_terminates_slow_tts_subprocess_promptly() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let canceled = Arc::new(AtomicBool::new(false));
        let trigger = Arc::clone(&canceled);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            trigger.store(true, Ordering::Release);
        });

        let mut cmd = Command::new("sleep");
        cmd.arg("10")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut tts = TtsChild::spawn(&mut cmd, "sleep-test").unwrap();
        let started = Instant::now();
        let check = move || canceled.load(Ordering::Acquire);
        let err = wait_child_with_timeout(
            &mut tts,
            Duration::from_secs(10),
            "sleep-test",
            0,
            Some(&check),
        )
        .unwrap_err();
        assert!(
            err.contains("canceled"),
            "expected cancellation error, got: {err}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "cancellation should abort promptly instead of waiting 10s (elapsed {:?})",
            started.elapsed()
        );
    }
}
