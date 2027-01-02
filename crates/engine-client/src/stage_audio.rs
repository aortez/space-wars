//! Live stage audio mixer (`cpal` SFX + background Piper/`espeak-ng` TTS
//! dialogue & narration) and bottom narrator caption bar controller.
//!
//! Designed to run cleanly across all three targets:
//! - Headless Xvfb & CI: fails soft when no audio output device exists (or when
//!   `SPACEWARS_STAGE_AUDIO=0`), driving the exact sequential speech queue,
//!   speech-bubble synchronization, and live caption bar on a deterministic
//!   virtual clock without running unnecessary DSP.
//! - Workstation desktop (PipeWire/PulseAudio/WASAPI): opens the default output
//!   device lazily on first sound, resamples 22,050 Hz clips off the audio
//!   thread, mixes up to 8 concurrent SFX clips over one sequential speech
//!   stream with soft-clipping and zero allocations/drops in the real-time
//!   callback, and respects `AudioSettings` volume/mute.
//! - Raspberry Pi kiosks (exclusive ALSA): closes the `cpal` stream after brief
//!   silence, recovers cleanly on `DeviceNotAvailable` / `-ENODEV`, and exposes
//!   `release_output_device()` so NES and scenario restarts never collide on
//!   ALSA hardware.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, Device, Error as CpalError, ErrorKind as CpalErrorKind, FromSample, SampleFormat,
    SizedSample, Stream, StreamConfig, SupportedStreamConfigRange,
};
use engine_common::AudioSettings;
use spacewars_control::{
    LIVE_CAPTION_MAX_DURATION_MS, LIVE_CAPTION_MIN_DURATION_MS, SPEECH_MAX_TTL_MS,
    SPEECH_MIN_TTL_MS, STAGE_NARRATION_DEFAULT_VOICE, STAGE_NARRATION_DEFAULT_WPM, SceneAudioState,
    SpeechBubbleStyle, StageSfxKind,
};

use engine_client::film_media::audio::{
    CachingNarrator, FilmTtsBackend, Narrator, SAMPLE_RATE as SOURCE_SAMPLE_RATE_HZ,
    SystemNarrator, TtsConfig, discover_tts,
};
use engine_client::film_media::sfx::synthesize_sfx_pcm16;

const MAX_PENDING_SPEECH: usize = 16;
const MAX_CONCURRENT_SFX: usize = 8;
const MAX_CACHED_SFX_CLIPS: usize = 32;
const SPEECH_BREATH_GAP_MS: f64 = 150.0;
const BUBBLE_HOLD_PADDING_MS: u32 = 300;
const BUBBLE_REFRESH_MARGIN_MS: f64 = 5_000.0;
const IDLE_DEVICE_RELEASE_SECS: u64 = 5;
const STAGE_AUDIO_ENV: &str = "SPACEWARS_STAGE_AUDIO";

const FATAL_STREAM_NONE: u8 = 0;
const FATAL_STREAM_DEVICE_NOT_AVAILABLE: u8 = 1;
const FATAL_STREAM_INVALIDATED: u8 = 2;
const FATAL_STREAM_HOST_UNAVAILABLE: u8 = 3;
const FATAL_STREAM_OTHER: u8 = 4;

fn is_fatal_stream_error(kind: CpalErrorKind) -> bool {
    !matches!(
        kind,
        CpalErrorKind::Xrun | CpalErrorKind::RealtimeDenied | CpalErrorKind::DeviceChanged
    )
}

fn encode_fatal_stream_error(kind: CpalErrorKind) -> u8 {
    match kind {
        CpalErrorKind::DeviceNotAvailable => FATAL_STREAM_DEVICE_NOT_AVAILABLE,
        CpalErrorKind::StreamInvalidated => FATAL_STREAM_INVALIDATED,
        CpalErrorKind::HostUnavailable => FATAL_STREAM_HOST_UNAVAILABLE,
        _ => FATAL_STREAM_OTHER,
    }
}

fn fatal_stream_error_label(code: u8) -> &'static str {
    match code {
        FATAL_STREAM_DEVICE_NOT_AVAILABLE => "device not available",
        FATAL_STREAM_INVALIDATED => "stream invalidated",
        FATAL_STREAM_HOST_UNAVAILABLE => "audio host unavailable",
        _ => "backend stream error",
    }
}

/// Notification emitted when a queued voiced `say` line begins playing (or is
/// refreshed past 25 s for long lines) so `HostedScenario` keeps the actor's
/// speech bubble synchronized with audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StartedSpeechBubble {
    pub actor: String,
    pub text: String,
    pub style: SpeechBubbleStyle,
    pub ttl_ms: u32,
}

/// Summary of state changes produced by [`StageAudioEngine::tick`].
#[derive(Debug, Default)]
pub(crate) struct StageAudioStep {
    pub started_bubbles: Vec<StartedSpeechBubble>,
    pub caption_changed: bool,
    pub speech_visual_changed: bool,
}

/// Live bottom narrator caption countdown state.
#[derive(Debug, Clone)]
pub(crate) struct LiveCaptionSnapshot {
    text: String,
    remaining_ms: f64,
    playback_owned: bool,
}

struct PlayingClip {
    samples: Arc<[f32]>,
    cursor: usize,
    clip_id: u64,
}

impl PlayingClip {
    fn is_finished(&self) -> bool {
        self.cursor >= self.samples.len()
    }

    fn remaining_ms(&self, out_rate: u32) -> f64 {
        if out_rate == 0 {
            return 0.0;
        }
        let rem = self.samples.len().saturating_sub(self.cursor);
        (rem as f64 * 1000.0) / f64::from(out_rate)
    }
}

struct MixerInner {
    out_rate: u32,
    muted: bool,
    volume: f32,
    paused: bool,
    speech: Option<PlayingClip>,
    sfx: [Option<PlayingClip>; MAX_CONCURRENT_SFX],
}

impl MixerInner {
    fn new(settings: AudioSettings) -> Self {
        let settings = settings.normalized();
        Self {
            out_rate: 48_000,
            muted: settings.muted,
            volume: settings.master_volume,
            paused: false,
            speech: None,
            sfx: std::array::from_fn(|_| None),
        }
    }

    fn take_speech(&mut self) -> Option<PlayingClip> {
        self.speech.take()
    }

    fn install_speech(&mut self, clip: PlayingClip) -> Option<PlayingClip> {
        self.speech.replace(clip)
    }

    fn take_all(
        &mut self,
    ) -> (
        Option<PlayingClip>,
        [Option<PlayingClip>; MAX_CONCURRENT_SFX],
    ) {
        let speech = self.speech.take();
        let sfx = std::array::from_fn(|i| self.sfx[i].take());
        (speech, sfx)
    }

    /// Reclaims finished clips on the host thread so the real-time audio
    /// callback never drops an `Arc<[f32]>` allocation.
    fn take_finished(&mut self) -> [Option<PlayingClip>; MAX_CONCURRENT_SFX + 1] {
        let mut reclaimed: [Option<PlayingClip>; MAX_CONCURRENT_SFX + 1] =
            std::array::from_fn(|_| None);
        if self.speech.as_ref().is_some_and(PlayingClip::is_finished) {
            reclaimed[0] = self.speech.take();
        }
        for (idx, slot) in self.sfx.iter_mut().enumerate() {
            if slot.as_ref().is_some_and(PlayingClip::is_finished) {
                reclaimed[idx + 1] = slot.take();
            }
        }
        reclaimed
    }

    /// Installs one SFX clip into an empty or finished slot, or evicts the
    /// oldest active clip, returning any replaced buffer for off-lock dropping.
    fn install_sfx(&mut self, clip: PlayingClip) -> Option<PlayingClip> {
        if let Some(slot) = self.sfx.iter_mut().find(|s| s.is_none()) {
            *slot = Some(clip);
            return None;
        }
        if let Some(slot) = self
            .sfx
            .iter_mut()
            .find(|s| s.as_ref().is_some_and(PlayingClip::is_finished))
        {
            return slot.replace(clip);
        }
        let oldest_idx = self
            .sfx
            .iter()
            .enumerate()
            .min_by_key(|(_, s)| s.as_ref().map_or(0, |c| c.clip_id))
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.sfx[oldest_idx].replace(clip)
    }

    fn active_sfx_count(&self) -> u32 {
        self.sfx
            .iter()
            .filter(|slot| slot.as_ref().is_some_and(|c| !c.is_finished()))
            .count() as u32
    }

    fn has_active_audio(&self) -> bool {
        self.speech.as_ref().is_some_and(|c| !c.is_finished()) || self.active_sfx_count() > 0
    }

    fn speech_remaining_ms(&self, clip_id: u64) -> Option<f64> {
        let clip = self.speech.as_ref()?;
        if clip.clip_id != clip_id || self.out_rate == 0 || clip.is_finished() {
            return None;
        }
        Some(clip.remaining_ms(self.out_rate))
    }

    /// Real-time audio callback mix loop. Never allocates or drops `Arc<[f32]>`
    /// buffers; finished clips stay parked in place until reclaimed by the host.
    fn mix_into<T: SizedSample + FromSample<f32>>(&mut self, output: &mut [T], channels: usize) {
        let channels = channels.max(1);
        if self.paused {
            for sample in output.iter_mut() {
                *sample = T::from_sample(0.0f32);
            }
            return;
        }
        let gain = if self.muted {
            0.0
        } else {
            self.volume.clamp(0.0, 1.0)
        };
        for frame in output.chunks_mut(channels) {
            let mut sum = 0.0f32;
            if let Some(speech) = self.speech.as_mut()
                && speech.cursor < speech.samples.len()
            {
                sum += speech.samples[speech.cursor];
                speech.cursor += 1;
            }
            for slot in &mut self.sfx {
                if let Some(sfx) = slot.as_mut()
                    && sfx.cursor < sfx.samples.len()
                {
                    sum += sfx.samples[sfx.cursor];
                    sfx.cursor += 1;
                }
            }
            let mixed = soft_clip(sum * gain);
            let encoded = T::from_sample(mixed);
            for slot in frame.iter_mut() {
                *slot = encoded;
            }
        }
    }
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    let abs = x.abs();
    if abs <= 0.85 {
        x
    } else {
        // Gentle asymptotic knee between 0.85 and 0.98 so layered SFX + speech never harsh-clip.
        let excess = abs - 0.85;
        let compressed = 0.85 + 0.13 * (excess / (excess + 0.13));
        compressed.copysign(x)
    }
}

/// Linearly resamples mono PCM16 at `src_rate` Hz into mono `f32` at `dst_rate` Hz.
pub(crate) fn resample_i16_to_f32(pcm: &[i16], src_rate: u32, dst_rate: u32) -> Arc<[f32]> {
    if pcm.is_empty() || src_rate == 0 || dst_rate == 0 {
        return Arc::from([]);
    }
    const INV_I16: f32 = 1.0 / 32_768.0;
    if src_rate == dst_rate {
        let out: Vec<f32> = pcm.iter().map(|&s| f32::from(s) * INV_I16).collect();
        return Arc::from(out);
    }
    let ratio = f64::from(src_rate) / f64::from(dst_rate);
    let out_len = (((pcm.len() as f64) * f64::from(dst_rate)) / f64::from(src_rate))
        .round()
        .max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    let last_idx = pcm.len() - 1;
    for i in 0..out_len {
        let src_pos = (i as f64) * ratio;
        let idx0 = (src_pos.floor() as usize).min(last_idx);
        let idx1 = (idx0 + 1).min(last_idx);
        let frac = (src_pos - idx0 as f64) as f32;
        let s0 = f32::from(pcm[idx0]) * INV_I16;
        let s1 = f32::from(pcm[idx1]) * INV_I16;
        out.push(s0 + (s1 - s0) * frac);
    }
    Arc::from(out)
}

struct CpalStageOutput {
    _stream: Option<Stream>,
    out_rate: u32,
    fatal_error: Arc<AtomicU8>,
}

impl CpalStageOutput {
    fn try_open(mixer: Arc<Mutex<MixerInner>>) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "no default audio output device available".to_owned())?;
        let (config, sample_format) = choose_stage_output_config(&device)?;
        let out_rate = config.sample_rate;
        let channels = usize::from(config.channels.max(1));
        if let Ok(mut guard) = mixer.lock() {
            guard.out_rate = out_rate;
        }
        let fatal_error = Arc::new(AtomicU8::new(FATAL_STREAM_NONE));
        let err_flag = Arc::clone(&fatal_error);
        // Real-time/backend error callback: zero allocation, zero locking, zero synchronous logging.
        let err_fn = move |err: CpalError| {
            let kind = err.kind();
            if is_fatal_stream_error(kind) {
                err_flag.store(encode_fatal_stream_error(kind), Ordering::Release);
            }
        };
        let stream = match sample_format {
            SampleFormat::F32 => {
                let mixer_cb = Arc::clone(&mixer);
                device
                    .build_output_stream(
                        config,
                        move |data: &mut [f32], _| write_callback(&mixer_cb, data, channels),
                        err_fn,
                        None,
                    )
                    .map_err(|e| format!("failed to build f32 stage audio stream: {e}"))?
            }
            SampleFormat::I16 => {
                let mixer_cb = Arc::clone(&mixer);
                device
                    .build_output_stream(
                        config,
                        move |data: &mut [i16], _| write_callback(&mixer_cb, data, channels),
                        err_fn,
                        None,
                    )
                    .map_err(|e| format!("failed to build i16 stage audio stream: {e}"))?
            }
            SampleFormat::U16 => {
                let mixer_cb = Arc::clone(&mixer);
                device
                    .build_output_stream(
                        config,
                        move |data: &mut [u16], _| write_callback(&mixer_cb, data, channels),
                        err_fn,
                        None,
                    )
                    .map_err(|e| format!("failed to build u16 stage audio stream: {e}"))?
            }
            other => {
                return Err(format!("unsupported stage audio sample format: {other:?}"));
            }
        };
        stream
            .play()
            .map_err(|e| format!("failed to start stage audio stream: {e}"))?;
        Ok(Self {
            _stream: Some(stream),
            out_rate,
            fatal_error,
        })
    }

    #[cfg(test)]
    fn mock_for_test(out_rate: u32, fatal_error: Arc<AtomicU8>) -> Self {
        Self {
            _stream: None,
            out_rate,
            fatal_error,
        }
    }

    fn fatal_code(&self) -> u8 {
        self.fatal_error.load(Ordering::Acquire)
    }
}

fn write_callback<T: SizedSample + FromSample<f32>>(
    mixer: &Mutex<MixerInner>,
    output: &mut [T],
    channels: usize,
) {
    if let Ok(mut guard) = mixer.try_lock() {
        guard.mix_into(output, channels);
    } else {
        for sample in output.iter_mut() {
            *sample = T::from_sample(0.0f32);
        }
    }
}

fn sample_format_rank(format: SampleFormat) -> Option<u8> {
    match format {
        SampleFormat::F32 => Some(0),
        SampleFormat::I16 => Some(1),
        SampleFormat::U16 => Some(2),
        _ => None,
    }
}

fn choose_stage_output_config(device: &Device) -> Result<(StreamConfig, SampleFormat), String> {
    let preferred_rates = [48_000u32, 44_100, SOURCE_SAMPLE_RATE_HZ];
    if let Ok(configs) = device.supported_output_configs() {
        let mut choices: Vec<SupportedStreamConfigRange> = configs
            .filter(|cfg| sample_format_rank(cfg.sample_format()).is_some())
            .collect();
        for rate in preferred_rates {
            let mut matching: Vec<&SupportedStreamConfigRange> = choices
                .iter()
                .filter(|cfg| cfg.min_sample_rate() <= rate && rate <= cfg.max_sample_rate())
                .collect();
            if !matching.is_empty() {
                matching.sort_by_key(|cfg| {
                    (
                        sample_format_rank(cfg.sample_format()).unwrap_or(u8::MAX),
                        cfg.channels().abs_diff(2),
                        cfg.channels(),
                    )
                });
                let chosen = matching[0];
                let mut config = chosen.with_sample_rate(rate).config();
                config.buffer_size = BufferSize::Default;
                return Ok((config, chosen.sample_format()));
            }
        }
        choices.sort_by_key(|cfg| {
            (
                sample_format_rank(cfg.sample_format()).unwrap_or(u8::MAX),
                cfg.channels().abs_diff(2),
            )
        });
        if let Some(chosen) = choices.first() {
            let mut config = chosen.with_max_sample_rate().config();
            config.buffer_size = BufferSize::Default;
            return Ok((config, chosen.sample_format()));
        }
    }
    let default_cfg = device
        .default_output_config()
        .map_err(|e| format!("could not query default output audio config: {e}"))?;
    let format = default_cfg.sample_format();
    if sample_format_rank(format).is_none() {
        return Err(format!(
            "default audio sample format {format:?} unsupported"
        ));
    }
    let mut config = default_cfg.config();
    config.buffer_size = BufferSize::Default;
    Ok((config, format))
}

struct TtsJob {
    job_id: u64,
    generation: u64,
    text: String,
    voice: String,
    rate_wpm: u16,
}

struct TtsResult {
    job_id: u64,
    generation: u64,
    pcm: Arc<[i16]>,
    backend_used: Option<String>,
    error: Option<String>,
}

struct TtsJobQueue {
    jobs: VecDeque<TtsJob>,
    closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TtsEnqueueError {
    QueueFull,
    Disconnected,
}

struct TtsWorker {
    queue: Arc<(Mutex<TtsJobQueue>, Condvar)>,
    rx: mpsc::Receiver<TtsResult>,
}

impl Drop for TtsWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.queue;
        if let Ok(mut guard) = lock.lock() {
            guard.closed = true;
            guard.jobs.clear();
            cvar.notify_all();
        }
    }
}

impl TtsWorker {
    fn spawn(active_generation: Arc<AtomicU64>) -> Result<Self, String> {
        // Validate temp dir and SystemNarrator synchronously BEFORE spawning so
        // misconfigured TTS (e.g. bad SPACEWARS_PIPER_BIN) fails fast rather
        // than accepting jobs on a thread that immediately exits (B1).
        let temp_dir = tempfile::tempdir()
            .map_err(|e| format!("live stage TTS failed to create temporary directory: {e}"))?;
        let config = TtsConfig::from_env_and_args(FilmTtsBackend::Auto, None, None);
        let current_job_generation = Arc::new(AtomicU64::new(0));
        let cancel_active = Arc::clone(&active_generation);
        let cancel_job = Arc::clone(&current_job_generation);
        let narrator =
            SystemNarrator::new(temp_dir.path(), config)?.with_cancel_check(Arc::new(move || {
                cancel_active.load(Ordering::Acquire) != cancel_job.load(Ordering::Acquire)
            }));

        let queue = Arc::new((
            Mutex::new(TtsJobQueue {
                jobs: VecDeque::new(),
                closed: false,
            }),
            Condvar::new(),
        ));
        let worker_queue = Arc::clone(&queue);
        let (res_tx, res_rx) = mpsc::channel::<TtsResult>();
        thread::Builder::new()
            .name("stage-tts".into())
            .spawn(move || {
                let _keep_temp_dir = temp_dir;
                let mut cached = CachingNarrator::new(narrator);
                let mut clip_index = 0usize;
                loop {
                    let job = {
                        let (lock, cvar) = &*worker_queue;
                        let Ok(mut guard) = lock.lock() else {
                            break;
                        };
                        loop {
                            if let Some(next) = guard.jobs.pop_front() {
                                break Some(next);
                            }
                            if guard.closed {
                                break None;
                            }
                            match cvar.wait(guard) {
                                Ok(g) => guard = g,
                                Err(_) => break None,
                            }
                        }
                    };
                    let Some(job) = job else {
                        break;
                    };
                    if active_generation.load(Ordering::Acquire) != job.generation {
                        continue;
                    }
                    current_job_generation.store(job.generation, Ordering::Release);
                    let outcome =
                        cached.synthesize_shared(&job.text, &job.voice, job.rate_wpm, clip_index);
                    clip_index = clip_index.wrapping_add(1);
                    if active_generation.load(Ordering::Acquire) != job.generation {
                        continue;
                    }
                    let reply = match outcome {
                        Ok(pcm) => TtsResult {
                            job_id: job.job_id,
                            generation: job.generation,
                            pcm,
                            backend_used: cached.backend_label(),
                            error: None,
                        },
                        Err(err) => TtsResult {
                            job_id: job.job_id,
                            generation: job.generation,
                            pcm: Arc::from([]),
                            backend_used: None,
                            error: Some(err),
                        },
                    };
                    if res_tx.send(reply).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| format!("failed to spawn stage TTS worker: {e}"))?;
        Ok(Self { queue, rx: res_rx })
    }

    fn purge_stale(&self, active_generation: u64) {
        let (lock, _) = &*self.queue;
        if let Ok(mut guard) = lock.lock() {
            guard.jobs.retain(|job| job.generation == active_generation);
        }
    }

    fn enqueue(&self, job: TtsJob, active_generation: u64) -> Result<(), TtsEnqueueError> {
        let (lock, cvar) = &*self.queue;
        let mut guard = lock.lock().map_err(|_| TtsEnqueueError::Disconnected)?;
        if guard.closed {
            return Err(TtsEnqueueError::Disconnected);
        }
        guard.jobs.retain(|j| j.generation == active_generation);
        if guard.jobs.len() >= MAX_PENDING_SPEECH * 2 {
            return Err(TtsEnqueueError::QueueFull);
        }
        guard.jobs.push_back(job);
        cvar.notify_one();
        Ok(())
    }

    #[cfg(test)]
    fn spawn_with_narrator<N>(active_generation: Arc<AtomicU64>, mut narrator: N) -> Self
    where
        N: Narrator + Send + 'static,
    {
        let queue = Arc::new((
            Mutex::new(TtsJobQueue {
                jobs: VecDeque::new(),
                closed: false,
            }),
            Condvar::new(),
        ));
        let worker_queue = Arc::clone(&queue);
        let (res_tx, res_rx) = mpsc::channel::<TtsResult>();
        thread::spawn(move || {
            let mut clip_index = 0usize;
            loop {
                let job = {
                    let (lock, cvar) = &*worker_queue;
                    let Ok(mut guard) = lock.lock() else {
                        break;
                    };
                    loop {
                        if let Some(next) = guard.jobs.pop_front() {
                            break Some(next);
                        }
                        if guard.closed {
                            break None;
                        }
                        match cvar.wait(guard) {
                            Ok(g) => guard = g,
                            Err(_) => break None,
                        }
                    }
                };
                let Some(job) = job else {
                    break;
                };
                if active_generation.load(Ordering::Acquire) != job.generation {
                    continue;
                }
                let outcome =
                    narrator.synthesize_shared(&job.text, &job.voice, job.rate_wpm, clip_index);
                clip_index = clip_index.wrapping_add(1);
                if active_generation.load(Ordering::Acquire) != job.generation {
                    continue;
                }
                let reply = match outcome {
                    Ok(pcm) => TtsResult {
                        job_id: job.job_id,
                        generation: job.generation,
                        pcm,
                        backend_used: narrator.backend_label(),
                        error: None,
                    },
                    Err(err) => TtsResult {
                        job_id: job.job_id,
                        generation: job.generation,
                        pcm: Arc::from([]),
                        backend_used: None,
                        error: Some(err),
                    },
                };
                if res_tx.send(reply).is_err() {
                    break;
                }
            }
        });
        Self { queue, rx: res_rx }
    }

    #[cfg(test)]
    fn spawn_exiting_after_first_job() -> Self {
        let queue = Arc::new((
            Mutex::new(TtsJobQueue {
                jobs: VecDeque::new(),
                closed: false,
            }),
            Condvar::new(),
        ));
        let worker_queue = Arc::clone(&queue);
        let (res_tx, res_rx) = mpsc::channel::<TtsResult>();
        thread::spawn(move || {
            let _keep_tx = res_tx;
            let (lock, cvar) = &*worker_queue;
            if let Ok(mut guard) = lock.lock() {
                while guard.jobs.is_empty() && !guard.closed {
                    match cvar.wait(guard) {
                        Ok(g) => guard = g,
                        Err(_) => return,
                    }
                }
                // Accept job then exit immediately without replying (simulating init/thread crash).
                let _ = guard.jobs.pop_front();
                guard.closed = true;
            }
        });
        Self { queue, rx: res_rx }
    }
}

enum SpeechItemKind {
    ActorSay {
        actor: String,
        text: String,
        style: SpeechBubbleStyle,
        min_ttl_ms: u32,
        explicit_hold_ms: Option<u32>,
        pad_ms: Option<u32>,
    },
    Caption {
        text: String,
        explicit_hold_ms: Option<u32>,
        fallback_duration_ms: u32,
        pad_ms: Option<u32>,
        hide_bar: bool,
    },
}

impl SpeechItemKind {
    fn fallback_duration_ms(&self) -> u32 {
        match self {
            Self::ActorSay {
                min_ttl_ms,
                explicit_hold_ms,
                ..
            } => explicit_hold_ms.unwrap_or(*min_ttl_ms),
            Self::Caption {
                explicit_hold_ms,
                fallback_duration_ms,
                ..
            } => explicit_hold_ms.unwrap_or(*fallback_duration_ms),
        }
    }
}

enum SpeechPrepStatus {
    Synthesizing,
    Ready { pcm: Arc<[i16]>, duration_ms: u32 },
}

struct QueuedSpeechItem {
    job_id: u64,
    kind: SpeechItemKind,
    status: SpeechPrepStatus,
}

struct ActiveBubbleRefresh {
    actor: String,
    text: String,
    style: SpeechBubbleStyle,
    until_refresh_ms: f64,
}

struct ActiveSpeechPlayback {
    speaker: String,
    clip_id: u64,
    on_mixer: bool,
    audio_remaining_ms: f64,
    post_gap_remaining_ms: f64,
    hold_remaining_ms: f64,
    owns_caption: bool,
    bubble_refresh: Option<ActiveBubbleRefresh>,
}

impl ActiveSpeechPlayback {
    fn effective_remaining_ms(&self, live_mixer_rem: Option<f64>) -> f64 {
        let audio = live_mixer_rem.unwrap_or(self.audio_remaining_ms).max(0.0);
        let with_gap = audio + self.post_gap_remaining_ms.max(0.0);
        with_gap.max(self.hold_remaining_ms.max(0.0))
    }
}

fn pcm_duration_ms(samples: usize) -> u32 {
    if samples == 0 {
        return 0;
    }
    ((samples as u64 * 1000).div_ceil(u64::from(SOURCE_SAMPLE_RATE_HZ))).min(u64::from(u32::MAX))
        as u32
}

pub(crate) fn readable_caption_duration_ms(text: &str) -> u32 {
    let words = text.split_whitespace().count().max(1) as f64;
    let ms = ((words / 3.0).max(1.5) * 1000.0).round() as u32;
    ms.clamp(LIVE_CAPTION_MIN_DURATION_MS, LIVE_CAPTION_MAX_DURATION_MS)
}

fn audio_device_enabled() -> bool {
    if cfg!(test) {
        return false;
    }
    std::env::var(STAGE_AUDIO_ENV).as_deref() != Ok("0")
}

type SfxCacheKey = (StageSfxKind, u16, u16, u32);

struct SfxCache {
    entries: HashMap<SfxCacheKey, (u32, Arc<[f32]>)>,
    order: VecDeque<SfxCacheKey>,
}

impl Default for SfxCache {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }
}

impl SfxCache {
    fn get_or_synthesize(
        &mut self,
        sound: StageSfxKind,
        volume: f32,
        pitch: f32,
        out_rate: u32,
    ) -> (u32, Arc<[f32]>) {
        let vol_key = (volume.clamp(0.0, 2.0) * 1000.0).round() as u16;
        let pitch_key = (pitch.clamp(0.0, 4.0) * 1000.0).round() as u16;
        let key = (sound, vol_key, pitch_key, out_rate);
        if let Some((dur, samples)) = self.entries.get(&key) {
            return (*dur, Arc::clone(samples));
        }
        let pcm = synthesize_sfx_pcm16(sound, volume, pitch);
        let duration_ms = pcm_duration_ms(pcm.len()).max(sound.duration_ms());
        let samples = resample_i16_to_f32(&pcm, SOURCE_SAMPLE_RATE_HZ, out_rate);
        while self.entries.len() >= MAX_CACHED_SFX_CLIPS {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
        self.order.push_back(key);
        self.entries
            .insert(key, (duration_ms, Arc::clone(&samples)));
        (duration_ms, samples)
    }
}

/// Host-owned live stage audio mixer, sequential TTS queue, and bottom
/// narrator caption bar state.
pub(crate) struct StageAudioEngine {
    mixer: Arc<Mutex<MixerInner>>,
    output: Option<CpalStageOutput>,
    output_failed_logged: bool,
    device_enabled: bool,
    idle_since: Option<Instant>,
    tts_worker: Option<TtsWorker>,
    tts_backend_label: String,
    generation: Arc<AtomicU64>,
    next_job_id: u64,
    next_clip_id: u64,
    pending_speech: VecDeque<QueuedSpeechItem>,
    active_speech: Option<ActiveSpeechPlayback>,
    virtual_sfx_ms: Vec<f64>,
    sfx_cache: SfxCache,
    caption: Option<LiveCaptionSnapshot>,
    paused: bool,
}

impl Default for StageAudioEngine {
    fn default() -> Self {
        Self::new(AudioSettings::default())
    }
}

impl StageAudioEngine {
    pub(crate) fn new(settings: AudioSettings) -> Self {
        let cfg = TtsConfig::from_env_and_args(FilmTtsBackend::Auto, None, None);
        let avail = discover_tts(&cfg);
        Self {
            mixer: Arc::new(Mutex::new(MixerInner::new(settings))),
            output: None,
            output_failed_logged: false,
            device_enabled: audio_device_enabled(),
            idle_since: None,
            tts_worker: None,
            tts_backend_label: avail.default_backend.to_owned(),
            generation: Arc::new(AtomicU64::new(1)),
            next_job_id: 1,
            next_clip_id: 1,
            pending_speech: VecDeque::new(),
            active_speech: None,
            virtual_sfx_ms: Vec::new(),
            sfx_cache: SfxCache::default(),
            caption: None,
            paused: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_test_narrator<N>(narrator: N) -> Self
    where
        N: Narrator + Send + 'static,
    {
        let generation = Arc::new(AtomicU64::new(1));
        let worker = TtsWorker::spawn_with_narrator(Arc::clone(&generation), narrator);
        Self {
            mixer: Arc::new(Mutex::new(MixerInner::new(AudioSettings::default()))),
            output: None,
            output_failed_logged: false,
            device_enabled: false,
            idle_since: None,
            tts_worker: Some(worker),
            tts_backend_label: "test-tts".into(),
            generation,
            next_job_id: 1,
            next_clip_id: 1,
            pending_speech: VecDeque::new(),
            active_speech: None,
            virtual_sfx_ms: Vec::new(),
            sfx_cache: SfxCache::default(),
            caption: None,
            paused: false,
        }
    }

    pub(crate) fn set_audio_settings(&mut self, settings: AudioSettings) {
        let settings = settings.normalized();
        if let Ok(mut guard) = self.mixer.lock() {
            guard.muted = settings.muted;
            guard.volume = settings.master_volume;
        }
    }

    pub(crate) fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if let Ok(mut guard) = self.mixer.lock() {
            guard.paused = paused;
        }
    }

    fn stream_healthy(&self) -> bool {
        self.output
            .as_ref()
            .is_some_and(|out| out.fatal_code() == FATAL_STREAM_NONE)
    }

    pub(crate) fn output_available(&self) -> bool {
        self.stream_healthy()
    }

    pub(crate) fn active_caption(&self) -> Option<&str> {
        self.caption.as_ref().map(|c| c.text.as_str())
    }

    /// Checks whether the `cpal` error callback reported a terminal device/stream
    /// failure, releasing the dead stream and migrating remaining playback to
    /// the virtual clock so queues and waits never stall (B2).
    fn poll_fatal_stream_error(&mut self) {
        let code = self
            .output
            .as_ref()
            .map_or(FATAL_STREAM_NONE, CpalStageOutput::fatal_code);
        if code != FATAL_STREAM_NONE {
            tracing::warn!(
                reason = fatal_stream_error_label(code),
                "live stage audio output stream lost; transferring remaining playback to virtual timing"
            );
            self.release_output_device();
        }
    }

    /// Reclaims finished PCM buffers from the mixer on the host thread outside
    /// the mutex lock so the real-time audio callback never deallocates (B4).
    fn reclaim_finished_clips(&self) {
        let reclaimed = self.mixer.lock().ok().map(|mut g| g.take_finished());
        drop(reclaimed);
    }

    /// Releases any open `cpal` output stream immediately so exclusive ALSA
    /// consumers (such as NES on Raspberry Pi) can open the audio device
    /// cleanly, transferring remaining mixer playback to virtual timing and
    /// emptying mixer slots so a later reopen can never replay stale audio (N2).
    pub(crate) fn release_output_device(&mut self) -> bool {
        let had = self.output.take().is_some();
        self.idle_since = None;
        let drained = self.mixer.lock().ok().map(|mut guard| {
            let out_rate = guard.out_rate;
            let (speech, sfx) = guard.take_all();
            (out_rate, speech, sfx)
        });
        if let Some((out_rate, speech_clip, sfx_clips)) = drained {
            if let Some(active) = self.active_speech.as_mut()
                && active.on_mixer
            {
                active.audio_remaining_ms = speech_clip
                    .as_ref()
                    .filter(|clip| clip.clip_id == active.clip_id && !clip.is_finished())
                    .map_or(0.0, |clip| clip.remaining_ms(out_rate));
                active.on_mixer = false;
            }
            for clip in sfx_clips.iter().flatten() {
                if !clip.is_finished() {
                    if self.virtual_sfx_ms.len() >= MAX_CONCURRENT_SFX {
                        self.virtual_sfx_ms.remove(0);
                    }
                    self.virtual_sfx_ms.push(clip.remaining_ms(out_rate));
                }
            }
            // Drop reclaimed PCM Arcs explicitly on the host thread after releasing lock.
            drop(speech_clip);
            drop(sfx_clips);
        }
        had
    }

    /// Stops active & queued speech, dismisses any playback-owned narrator
    /// caption (even after its speech clip finished and is lingering), purges
    /// stale jobs from the TTS worker queue, and cancels any in-flight
    /// subprocess while keeping overlapping SFX and manual captions intact (N1, B4).
    pub(crate) fn interrupt_speech(&mut self) {
        let new_gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if let Some(worker) = self.tts_worker.as_ref() {
            worker.purge_stale(new_gen);
        }
        if self
            .caption
            .as_ref()
            .is_some_and(|caption| caption.playback_owned)
        {
            self.caption = None;
        }
        self.pending_speech.clear();
        self.active_speech = None;
        let dropped = self.mixer.lock().ok().and_then(|mut g| g.take_speech());
        drop(dropped);
    }

    /// Resets all live audio, speech queue, captions, and closes the audio device.
    pub(crate) fn reset(&mut self) {
        let new_gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if let Some(worker) = self.tts_worker.as_ref() {
            worker.purge_stale(new_gen);
        }
        self.pending_speech.clear();
        self.active_speech = None;
        self.caption = None;
        self.release_output_device();
        self.virtual_sfx_ms.clear();
    }

    fn ensure_output_open(&mut self) -> bool {
        self.poll_fatal_stream_error();
        if self.output.is_some() {
            self.idle_since = None;
            return true;
        }
        if !self.device_enabled {
            return false;
        }
        match CpalStageOutput::try_open(Arc::clone(&self.mixer)) {
            Ok(out) => {
                tracing::info!(
                    sample_rate = out.out_rate,
                    "opened live stage audio output stream"
                );
                self.output = Some(out);
                self.output_failed_logged = false;
                self.idle_since = None;
                true
            }
            Err(err) => {
                if !self.output_failed_logged {
                    tracing::info!(
                        error = %err,
                        "live stage audio output unavailable; continuing in fail-soft virtual-clock mode"
                    );
                    self.output_failed_logged = true;
                }
                false
            }
        }
    }

    fn ensure_tts_worker(&mut self) -> Result<&TtsWorker, String> {
        if self.tts_worker.is_none() {
            let worker = TtsWorker::spawn(Arc::clone(&self.generation))?;
            self.tts_worker = Some(worker);
        }
        Ok(self.tts_worker.as_ref().expect("tts worker initialized"))
    }

    /// Checks whether `extra_items` can fit inside the bounded speech queue
    /// (used by transactional `scene cue` preflight).
    pub(crate) fn can_enqueue_speech(&self, extra_items: usize, interrupt: bool) -> bool {
        let current = if interrupt {
            0
        } else {
            self.pending_speech.len() + usize::from(self.active_speech.is_some())
        };
        current.saturating_add(extra_items) <= MAX_PENDING_SPEECH
    }

    /// Plays a deterministic built-in procedural SFX clip immediately
    /// (non-blocking, overlays cleanly over active speech and SFX). Skips DSP
    /// synthesis entirely in headless virtual-clock mode (N7).
    pub(crate) fn play_sfx(&mut self, sound: StageSfxKind, volume: f32, pitch: f32) -> (u32, bool) {
        let output_ok = self.ensure_output_open();
        if !output_ok {
            let duration_ms = sound.duration_ms();
            if self.virtual_sfx_ms.len() >= MAX_CONCURRENT_SFX {
                self.virtual_sfx_ms.remove(0);
            }
            self.virtual_sfx_ms.push(f64::from(duration_ms));
            return (duration_ms, false);
        }
        let out_rate = self.output.as_ref().map_or(48_000, |o| o.out_rate);
        let (duration_ms, samples) = self
            .sfx_cache
            .get_or_synthesize(sound, volume, pitch, out_rate);
        let clip_id = self.next_clip_id;
        self.next_clip_id = self.next_clip_id.wrapping_add(1);
        let evicted = self.mixer.lock().ok().and_then(|mut guard| {
            guard.install_sfx(PlayingClip {
                samples,
                cursor: 0,
                clip_id,
            })
        });
        drop(evicted);
        (duration_ms, true)
    }

    /// Plays a small preflighted batch of SFX clips (from an atomic `scene cue`),
    /// preparing all buffers before acquiring the mixer lock once (N7).
    pub(crate) fn play_sfx_batch(&mut self, effects: &[(StageSfxKind, f32, f32)]) {
        if effects.is_empty() {
            return;
        }
        let output_ok = self.ensure_output_open();
        if !output_ok {
            for &(sound, _, _) in effects {
                if self.virtual_sfx_ms.len() >= MAX_CONCURRENT_SFX {
                    self.virtual_sfx_ms.remove(0);
                }
                self.virtual_sfx_ms.push(f64::from(sound.duration_ms()));
            }
            return;
        }
        let out_rate = self.output.as_ref().map_or(48_000, |o| o.out_rate);
        let mut prepared = Vec::with_capacity(effects.len());
        for &(sound, volume, pitch) in effects {
            let (_, samples) = self
                .sfx_cache
                .get_or_synthesize(sound, volume, pitch, out_rate);
            let clip_id = self.next_clip_id;
            self.next_clip_id = self.next_clip_id.wrapping_add(1);
            prepared.push(PlayingClip {
                samples,
                cursor: 0,
                clip_id,
            });
        }
        let mut evicted = Vec::with_capacity(prepared.len());
        if let Ok(mut guard) = self.mixer.lock() {
            for clip in prepared {
                if let Some(old) = guard.install_sfx(clip) {
                    evicted.push(old);
                }
            }
        }
        drop(evicted);
    }

    /// Displays an unvoiced bottom caption immediately (or clears it when
    /// `text` is empty).
    pub(crate) fn set_caption_immediate(
        &mut self,
        text: &str,
        duration_ms: u32,
        interrupt: bool,
    ) -> Option<String> {
        if interrupt {
            self.interrupt_speech();
        } else if let Some(active) = self.active_speech.as_mut() {
            active.owns_caption = false;
        }
        let trimmed = text.trim();
        if trimmed.is_empty() {
            self.caption = None;
            return None;
        }
        let clamped_ms = duration_ms.min(LIVE_CAPTION_MAX_DURATION_MS);
        self.caption = Some(LiveCaptionSnapshot {
            text: trimmed.to_owned(),
            remaining_ms: f64::from(clamped_ms),
            playback_owned: false,
        });
        Some(trimmed.to_owned())
    }

    /// Queues a voiced actor dialogue line on the sequential speech queue.
    /// Its speech bubble appears when playback starts.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enqueue_voiced_say(
        &mut self,
        actor: String,
        text: String,
        style: SpeechBubbleStyle,
        min_ttl_ms: u32,
        voice: String,
        rate_wpm: Option<u16>,
        explicit_hold_ms: Option<u32>,
        pad_ms: Option<u32>,
        interrupt: bool,
    ) -> Result<(), String> {
        if !self.can_enqueue_speech(1, interrupt) {
            return Err(format!(
                "live speech queue is full (max {MAX_PENDING_SPEECH} lines)"
            ));
        }
        if interrupt {
            self.interrupt_speech();
        }
        let job_id = self.next_job_id;
        self.next_job_id = self.next_job_id.wrapping_add(1);
        let generation = self.generation.load(Ordering::Acquire);
        let rate = rate_wpm.unwrap_or(STAGE_NARRATION_DEFAULT_WPM);
        let voice_clean = voice.trim().to_owned();

        self.submit_tts_job(
            job_id,
            generation,
            text.clone(),
            voice_clean,
            rate,
            SpeechItemKind::ActorSay {
                actor,
                text,
                style,
                min_ttl_ms,
                explicit_hold_ms,
                pad_ms,
            },
        );
        Ok(())
    }

    /// Queues a voiced narrator caption line on the sequential speech queue.
    /// The bottom caption bar updates when narration starts playing (unless
    /// `hide_bar` is set).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enqueue_voiced_caption(
        &mut self,
        text: String,
        explicit_hold_ms: Option<u32>,
        voice: Option<String>,
        rate_wpm: Option<u16>,
        pad_ms: Option<u32>,
        hide_bar: bool,
        interrupt: bool,
    ) -> Result<(), String> {
        if !self.can_enqueue_speech(1, interrupt) {
            return Err(format!(
                "live speech queue is full (max {MAX_PENDING_SPEECH} lines)"
            ));
        }
        if interrupt {
            self.interrupt_speech();
        }
        let job_id = self.next_job_id;
        self.next_job_id = self.next_job_id.wrapping_add(1);
        let generation = self.generation.load(Ordering::Acquire);
        let voice_clean = voice
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(STAGE_NARRATION_DEFAULT_VOICE)
            .to_owned();
        let rate = rate_wpm.unwrap_or(STAGE_NARRATION_DEFAULT_WPM);
        let fallback_duration_ms =
            explicit_hold_ms.unwrap_or_else(|| readable_caption_duration_ms(&text));

        self.submit_tts_job(
            job_id,
            generation,
            text.clone(),
            voice_clean,
            rate,
            SpeechItemKind::Caption {
                text,
                explicit_hold_ms,
                fallback_duration_ms,
                pad_ms,
                hide_bar,
            },
        );
        Ok(())
    }

    fn fail_pending_synthesizing_to_fallback(&mut self) {
        for item in &mut self.pending_speech {
            if matches!(item.status, SpeechPrepStatus::Synthesizing) {
                item.status = SpeechPrepStatus::Ready {
                    pcm: Arc::from([]),
                    duration_ms: item.kind.fallback_duration_ms(),
                };
            }
        }
    }

    fn submit_tts_job(
        &mut self,
        job_id: u64,
        generation: u64,
        text: String,
        voice: String,
        rate_wpm: u16,
        kind: SpeechItemKind,
    ) {
        let fallback_ms = kind.fallback_duration_ms();
        let status = match self.ensure_tts_worker() {
            Ok(worker) => {
                let job = TtsJob {
                    job_id,
                    generation,
                    text,
                    voice,
                    rate_wpm,
                };
                match worker.enqueue(job, generation) {
                    Ok(()) => SpeechPrepStatus::Synthesizing,
                    Err(TtsEnqueueError::Disconnected) => {
                        tracing::warn!(
                            "live TTS worker disconnected; discarding worker and falling back to visual timing"
                        );
                        self.tts_worker = None;
                        self.fail_pending_synthesizing_to_fallback();
                        SpeechPrepStatus::Ready {
                            pcm: Arc::from([]),
                            duration_ms: fallback_ms,
                        }
                    }
                    Err(TtsEnqueueError::QueueFull) => {
                        tracing::warn!(
                            "live TTS worker queue saturated; falling back to visual timing for line"
                        );
                        SpeechPrepStatus::Ready {
                            pcm: Arc::from([]),
                            duration_ms: fallback_ms,
                        }
                    }
                }
            }
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    "live TTS worker unavailable; falling back to visual timing"
                );
                SpeechPrepStatus::Ready {
                    pcm: Arc::from([]),
                    duration_ms: fallback_ms,
                }
            }
        };
        self.pending_speech.push_back(QueuedSpeechItem {
            job_id,
            kind,
            status,
        });
    }

    /// Advances TTS completion collection, fatal stream recovery, host-thread
    /// clip reclamation, sequential speech scheduling, virtual-clock playback
    /// (when headless), caption/bubble sync, and idle `cpal` stream release.
    pub(crate) fn tick(
        &mut self,
        dt: Duration,
        paused: bool,
        present_actors: Option<&BTreeSet<String>>,
    ) -> StageAudioStep {
        let mut step = StageAudioStep::default();
        self.set_paused(paused);

        // 0. Detect fatal CPAL stream errors (B2) and reclaim finished PCM
        // buffers on the host thread (B4).
        self.poll_fatal_stream_error();
        self.reclaim_finished_clips();

        // Always collect completed background TTS results so audio is ready the
        // moment gameplay runs. Handle channel disconnect explicitly so a dead
        // worker never stalls queued speech (B1).
        let current_gen = self.generation.load(Ordering::Acquire);
        let mut worker_disconnected = false;
        if let Some(worker) = self.tts_worker.as_ref() {
            loop {
                match worker.rx.try_recv() {
                    Ok(res) => {
                        if res.generation != current_gen {
                            continue;
                        }
                        if let Some(label) = res.backend_used {
                            self.tts_backend_label = label;
                        }
                        if let Some(err) = res.error {
                            tracing::warn!(
                                error = %err,
                                "live TTS synthesis failed; falling back to visual timing"
                            );
                        }
                        if let Some(item) = self
                            .pending_speech
                            .iter_mut()
                            .find(|item| item.job_id == res.job_id)
                        {
                            let duration_ms = pcm_duration_ms(res.pcm.len());
                            item.status = SpeechPrepStatus::Ready {
                                pcm: res.pcm,
                                duration_ms,
                            };
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        worker_disconnected = true;
                        break;
                    }
                }
            }
        }
        if worker_disconnected {
            tracing::warn!(
                "live TTS worker exited unexpectedly; falling back outstanding lines to visual timing"
            );
            self.tts_worker = None;
            self.fail_pending_synthesizing_to_fallback();
        }

        if paused {
            return step;
        }

        let dt_ms = dt.as_secs_f64() * 1000.0;

        // 1. Advance live caption countdown.
        if let Some(cap) = self.caption.as_mut() {
            cap.remaining_ms -= dt_ms;
            if cap.remaining_ms <= 0.0 {
                self.caption = None;
                step.caption_changed = true;
            }
        }

        // 2. Advance virtual SFX timers (when headless or after output release).
        if !self.virtual_sfx_ms.is_empty() {
            for rem in &mut self.virtual_sfx_ms {
                *rem -= dt_ms;
            }
            self.virtual_sfx_ms.retain(|&rem| rem > 0.0);
        }

        // 3. Advance active speech playback, explicit minimum turn hold (N4),
        // post-speech breath/pad gap, and long-speech visual refresh (N5).
        if let Some(active) = self.active_speech.as_mut() {
            if active.on_mixer && self.output.is_some() {
                let mixer_rem = self
                    .mixer
                    .lock()
                    .ok()
                    .and_then(|g| g.speech_remaining_ms(active.clip_id));
                active.audio_remaining_ms = mixer_rem.unwrap_or(0.0);
            } else if active.audio_remaining_ms > 0.0 {
                active.audio_remaining_ms = (active.audio_remaining_ms - dt_ms).max(0.0);
            }
            if active.hold_remaining_ms > 0.0 {
                active.hold_remaining_ms = (active.hold_remaining_ms - dt_ms).max(0.0);
            }
            if active.audio_remaining_ms <= 0.0 && active.post_gap_remaining_ms > 0.0 {
                active.post_gap_remaining_ms = (active.post_gap_remaining_ms - dt_ms).max(0.0);
            }

            let active_body_ms = active.audio_remaining_ms.max(active.hold_remaining_ms);
            if active_body_ms > 0.0 {
                // N5: keep playback-owned caption alive through entire audio/hold.
                if active.owns_caption
                    && let Some(cap) = self.caption.as_mut()
                    && cap.playback_owned
                {
                    let min_cap_ms = active_body_ms + f64::from(BUBBLE_HOLD_PADDING_MS);
                    if cap.remaining_ms < min_cap_ms {
                        cap.remaining_ms = min_cap_ms;
                    }
                }
                // N5: periodically refresh speech bubbles for turns longer than 30 s.
                if let Some(refresh) = active.bubble_refresh.as_mut() {
                    refresh.until_refresh_ms -= dt_ms;
                    if refresh.until_refresh_ms <= 0.0 {
                        let still_present =
                            present_actors.is_none_or(|present| present.contains(&refresh.actor));
                        if still_present {
                            let next_ttl = ((active_body_ms + f64::from(BUBBLE_HOLD_PADDING_MS))
                                .ceil() as u64)
                                .clamp(u64::from(SPEECH_MIN_TTL_MS), u64::from(SPEECH_MAX_TTL_MS))
                                as u32;
                            step.started_bubbles.push(StartedSpeechBubble {
                                actor: refresh.actor.clone(),
                                text: refresh.text.clone(),
                                style: refresh.style,
                                ttl_ms: next_ttl,
                            });
                            step.speech_visual_changed = true;
                            refresh.until_refresh_ms = (f64::from(next_ttl)
                                - BUBBLE_REFRESH_MARGIN_MS)
                                .max(BUBBLE_REFRESH_MARGIN_MS);
                        } else {
                            active.bubble_refresh = None;
                        }
                    }
                }
            }

            if active.audio_remaining_ms <= 0.0
                && active.post_gap_remaining_ms <= 0.0
                && active.hold_remaining_ms <= 0.0
            {
                self.active_speech = None;
            }
        }

        // 4. Start the next ready FIFO speech item when idle.
        while self.active_speech.is_none() {
            let front_ready = matches!(
                self.pending_speech.front().map(|i| &i.status),
                Some(SpeechPrepStatus::Ready { .. })
            );
            if !front_ready {
                break;
            }
            let item = self.pending_speech.pop_front().unwrap();
            let SpeechPrepStatus::Ready { pcm, duration_ms } = item.status else {
                unreachable!();
            };

            // Drop queued actor speech cleanly if the actor departed before its turn.
            if let SpeechItemKind::ActorSay { ref actor, .. } = item.kind
                && let Some(present) = present_actors
                && !present.contains(actor)
            {
                continue;
            }

            let clip_id = self.next_clip_id;
            self.next_clip_id = self.next_clip_id.wrapping_add(1);

            let (effective_speech_ms, on_mixer, has_audio) = if !pcm.is_empty() {
                let played_on_mixer = if self.ensure_output_open() {
                    let out_rate = self.output.as_ref().map_or(48_000, |o| o.out_rate);
                    let samples = resample_i16_to_f32(&pcm, SOURCE_SAMPLE_RATE_HZ, out_rate);
                    let replaced = self.mixer.lock().ok().and_then(|mut guard| {
                        guard.install_speech(PlayingClip {
                            samples,
                            cursor: 0,
                            clip_id,
                        })
                    });
                    drop(replaced);
                    true
                } else {
                    false
                };
                (duration_ms.max(1), played_on_mixer, true)
            } else {
                // TTS failed or produced silence -> fall back cleanly to visual duration.
                (item.kind.fallback_duration_ms(), false, false)
            };

            match item.kind {
                SpeechItemKind::ActorSay {
                    actor,
                    text,
                    style,
                    min_ttl_ms,
                    explicit_hold_ms,
                    pad_ms,
                } => {
                    let hold_ms = explicit_hold_ms.unwrap_or(0);
                    let turn_body_ms = effective_speech_ms.max(hold_ms);
                    let total_visual_ms = u64::from(min_ttl_ms).max(
                        u64::from(turn_body_ms).saturating_add(u64::from(BUBBLE_HOLD_PADDING_MS)),
                    );
                    let initial_ttl = total_visual_ms
                        .clamp(u64::from(SPEECH_MIN_TTL_MS), u64::from(SPEECH_MAX_TTL_MS))
                        as u32;
                    step.started_bubbles.push(StartedSpeechBubble {
                        actor: actor.clone(),
                        text: text.clone(),
                        style,
                        ttl_ms: initial_ttl,
                    });
                    step.speech_visual_changed = true;
                    let bubble_refresh =
                        (total_visual_ms > u64::from(SPEECH_MAX_TTL_MS)).then(|| {
                            ActiveBubbleRefresh {
                                actor: actor.clone(),
                                text,
                                style,
                                until_refresh_ms: (f64::from(initial_ttl)
                                    - BUBBLE_REFRESH_MARGIN_MS)
                                    .max(BUBBLE_REFRESH_MARGIN_MS),
                            }
                        });
                    let post_gap = if has_audio {
                        pad_ms.map(f64::from).unwrap_or(SPEECH_BREATH_GAP_MS)
                    } else {
                        0.0
                    };
                    self.active_speech = Some(ActiveSpeechPlayback {
                        speaker: actor,
                        clip_id,
                        on_mixer,
                        audio_remaining_ms: f64::from(effective_speech_ms),
                        post_gap_remaining_ms: post_gap,
                        hold_remaining_ms: f64::from(hold_ms),
                        owns_caption: false,
                        bubble_refresh,
                    });
                }
                SpeechItemKind::Caption {
                    text,
                    explicit_hold_ms,
                    fallback_duration_ms,
                    pad_ms,
                    hide_bar,
                } => {
                    let hold_ms = explicit_hold_ms.unwrap_or(0);
                    let owns_caption = !hide_bar;
                    if owns_caption {
                        // N5: do not clamp playback-owned captions at 30 s when valid
                        // speech exceeds 30 s.
                        let visual_ms = f64::from(explicit_hold_ms.unwrap_or(fallback_duration_ms))
                            .max(
                                f64::from(effective_speech_ms) + f64::from(BUBBLE_HOLD_PADDING_MS),
                            );
                        self.caption = Some(LiveCaptionSnapshot {
                            text,
                            remaining_ms: visual_ms,
                            playback_owned: true,
                        });
                        step.caption_changed = true;
                    }
                    let post_gap = if has_audio {
                        pad_ms.map(f64::from).unwrap_or(SPEECH_BREATH_GAP_MS)
                    } else {
                        0.0
                    };
                    self.active_speech = Some(ActiveSpeechPlayback {
                        speaker: "narrator".into(),
                        clip_id,
                        on_mixer,
                        audio_remaining_ms: f64::from(effective_speech_ms),
                        post_gap_remaining_ms: post_gap,
                        hold_remaining_ms: f64::from(hold_ms),
                        owns_caption,
                        bubble_refresh: None,
                    });
                }
            }
        }

        // 5. Release idle cpal stream after sustained silence so PipeWire suspends
        // and Raspberry Pi ALSA stays free for NES/other scenarios.
        if self.output.is_some() {
            let mixer_busy = self.mixer.lock().ok().is_some_and(|g| g.has_active_audio());
            let busy =
                mixer_busy || self.active_speech.is_some() || !self.pending_speech.is_empty();
            if busy {
                self.idle_since = None;
            } else {
                let since = *self.idle_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_secs(IDLE_DEVICE_RELEASE_SECS) {
                    tracing::debug!("releasing idle live stage audio stream");
                    self.release_output_device();
                }
            }
        }

        step
    }

    /// Compact live audio snapshot for `SceneState.audio` (returns `None` when
    /// completely idle so quiescent `SceneState` JSON stays minimal).
    pub(crate) fn snapshot(&self) -> Option<SceneAudioState> {
        let healthy_output = self.stream_healthy();
        let mixer_sfx = if healthy_output {
            self.mixer.lock().ok().map_or(0, |g| g.active_sfx_count())
        } else {
            0
        };
        let active_sfx = mixer_sfx.saturating_add(self.virtual_sfx_ms.len() as u32);
        let queued_speech =
            self.pending_speech.len() as u32 + u32::from(self.active_speech.is_some());
        if queued_speech == 0 && active_sfx == 0 && self.caption.is_none() {
            return None;
        }
        let (active_speaker, active_speech_remaining_ms) = match &self.active_speech {
            Some(active) => {
                let live_mixer_rem = if healthy_output && active.on_mixer {
                    self.mixer
                        .lock()
                        .ok()
                        .and_then(|g| g.speech_remaining_ms(active.clip_id))
                } else {
                    None
                };
                let rem = active.effective_remaining_ms(live_mixer_rem);
                (
                    Some(active.speaker.clone()),
                    Some(rem.ceil().max(0.0) as u32),
                )
            }
            None => (None, None),
        };
        let (caption, caption_remaining_ms) = match &self.caption {
            Some(c) => (
                Some(c.text.clone()),
                Some(c.remaining_ms.ceil().max(0.0) as u32),
            ),
            None => (None, None),
        };
        Some(SceneAudioState {
            output_available: healthy_output,
            tts_backend: self.tts_backend_label.clone(),
            queued_speech,
            active_speaker,
            active_speech_remaining_ms,
            active_sfx,
            caption,
            caption_remaining_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeNarrator {
        samples_per_clip: usize,
        fail: bool,
    }

    impl Narrator for FakeNarrator {
        fn synthesize(
            &mut self,
            _text: &str,
            _voice: &str,
            _rate_wpm: u16,
            _clip_index: usize,
        ) -> Result<Vec<i16>, String> {
            if self.fail {
                return Err("synthetic tts failure".into());
            }
            Ok(vec![4_000; self.samples_per_clip])
        }

        fn backend_label(&self) -> Option<String> {
            Some("fake-tts".into())
        }
    }

    fn wait_for_started_bubble(
        engine: &mut StageAudioEngine,
        present: Option<&BTreeSet<String>>,
    ) -> StageAudioStep {
        for _ in 0..200 {
            let step = engine.tick(Duration::from_millis(16), false, present);
            if !step.started_bubbles.is_empty() || step.caption_changed {
                return step;
            }
            thread::sleep(Duration::from_millis(2));
        }
        panic!("timed out waiting for background TTS worker to deliver clip");
    }

    #[test]
    fn resample_i16_to_f32_preserves_duration_and_amplitude() {
        let src = vec![16_384i16; SOURCE_SAMPLE_RATE_HZ as usize]; // 1.0 s at 22,050 Hz
        let dst = resample_i16_to_f32(&src, SOURCE_SAMPLE_RATE_HZ, 48_000);
        assert_eq!(dst.len(), 48_000);
        assert!((dst[0] - 0.5).abs() < 1e-4);
        assert!((dst[24_000] - 0.5).abs() < 1e-4);

        let same = resample_i16_to_f32(&src, SOURCE_SAMPLE_RATE_HZ, SOURCE_SAMPLE_RATE_HZ);
        assert_eq!(same.len(), SOURCE_SAMPLE_RATE_HZ as usize);
    }

    #[test]
    fn mixer_respects_pause_mute_volume_soft_clip_and_drops_zero_arcs_in_callback() {
        // B4: real-time callback must never drop PCM Arc<[f32]> owners.
        let speech_buf: Arc<[f32]> = Arc::from(vec![1.0f32; 8]);
        let sfx_buf: Arc<[f32]> = Arc::from(vec![1.0f32; 8]);
        let mixer = Mutex::new(MixerInner::new(AudioSettings {
            master_volume: 0.5,
            muted: false,
        }));
        {
            let mut g = mixer.lock().unwrap();
            g.install_speech(PlayingClip {
                samples: Arc::clone(&speech_buf),
                cursor: 0,
                clip_id: 1,
            });
            g.install_sfx(PlayingClip {
                samples: Arc::clone(&sfx_buf),
                cursor: 0,
                clip_id: 2,
            });
            g.paused = true;
        }
        assert_eq!(Arc::strong_count(&speech_buf), 2);
        assert_eq!(Arc::strong_count(&sfx_buf), 2);

        // While paused, outputs silence and does not advance cursors.
        let mut buf = [0.0f32; 8];
        write_callback(&mixer, &mut buf, 2);
        assert!(buf.iter().all(|&s| s == 0.0));
        assert_eq!(mixer.lock().unwrap().speech.as_ref().unwrap().cursor, 0);

        // Unpaused mixes both clips scaled by volume=0.5 -> 1.0 -> soft-clipped < 0.98.
        mixer.lock().unwrap().paused = false;
        write_callback(&mixer, &mut buf, 2);
        assert!(buf[0] > 0.85 && buf[0] < 0.98, "got {}", buf[0]);
        assert_eq!(mixer.lock().unwrap().speech.as_ref().unwrap().cursor, 4);

        // Muted finishes both clips while outputting silence AND dropping ZERO Arcs!
        mixer.lock().unwrap().muted = true;
        write_callback(&mixer, &mut buf, 2);
        assert!(buf.iter().all(|&s| s == 0.0));
        assert!(
            !mixer.lock().unwrap().has_active_audio(),
            "finished clips must not count as active"
        );
        assert_eq!(
            Arc::strong_count(&speech_buf),
            2,
            "write_callback must NOT drop speech Arc<[f32]>"
        );
        assert_eq!(
            Arc::strong_count(&sfx_buf),
            2,
            "write_callback must NOT drop sfx Arc<[f32]>"
        );

        // Host thread reclaims and drops both buffers outside the audio callback.
        let reclaimed = mixer.lock().unwrap().take_finished();
        drop(reclaimed);
        assert_eq!(Arc::strong_count(&speech_buf), 1);
        assert_eq!(Arc::strong_count(&sfx_buf), 1);
    }

    #[test]
    fn sequential_voiced_say_defers_second_bubble_skips_departed_and_honors_interrupt() {
        // 0.20s clips (4410 samples at 22,050 Hz).
        let mut engine = StageAudioEngine::with_test_narrator(FakeNarrator {
            samples_per_clip: 4_410,
            fail: false,
        });
        let present: BTreeSet<String> = ["clock.duck".into(), "clock.crow:0".into()]
            .into_iter()
            .collect();

        engine
            .enqueue_voiced_say(
                "clock.duck".into(),
                "First line".into(),
                SpeechBubbleStyle::Speech,
                1_000,
                "espeak:en-us".into(),
                None,
                None,
                None,
                false,
            )
            .unwrap();
        engine
            .enqueue_voiced_say(
                "clock.crow:0".into(),
                "Second line".into(),
                SpeechBubbleStyle::Shout,
                1_000,
                "espeak:en-us+m3".into(),
                None,
                None,
                None,
                false,
            )
            .unwrap();

        // First bubble starts immediately on TTS readiness; second stays queued!
        let first = wait_for_started_bubble(&mut engine, Some(&present));
        assert_eq!(first.started_bubbles.len(), 1);
        assert_eq!(first.started_bubbles[0].actor, "clock.duck");
        let snap = engine.snapshot().expect("audio active");
        assert_eq!(snap.active_speaker.as_deref(), Some("clock.duck"));
        assert_eq!(snap.queued_speech, 2);

        // While paused, active speech does NOT advance.
        let rem_before_pause = snap.active_speech_remaining_ms.unwrap();
        engine.tick(Duration::from_secs(2), true, Some(&present));
        assert_eq!(
            engine.snapshot().unwrap().active_speech_remaining_ms,
            Some(rem_before_pause)
        );

        // Advance past 200ms clip + 150ms breath gap -> second speaker starts!
        let mut second_started = None;
        for _ in 0..40 {
            let step = engine.tick(Duration::from_millis(20), false, Some(&present));
            if let Some(b) = step.started_bubbles.into_iter().next() {
                second_started = Some(b);
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        let second = second_started.expect("second speaker should start sequentially");
        assert_eq!(second.actor, "clock.crow:0");
        assert_eq!(second.style, SpeechBubbleStyle::Shout);

        // Queue a third speaker whose actor leaves before playback -> dropped cleanly!
        engine
            .enqueue_voiced_say(
                "clock.spider".into(),
                "Ghost line".into(),
                SpeechBubbleStyle::Speech,
                1_000,
                "espeak:en-us".into(),
                None,
                None,
                None,
                false,
            )
            .unwrap();
        for _ in 0..40 {
            let step = engine.tick(Duration::from_millis(20), false, Some(&present));
            assert!(
                step.started_bubbles
                    .iter()
                    .all(|b| b.actor != "clock.spider"),
                "departed actor must not speak"
            );
            if engine.snapshot().is_none() {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(engine.snapshot().is_none());

        // Interrupt cancels prior queued speech immediately.
        engine
            .enqueue_voiced_caption("Narrator one".into(), None, None, None, None, false, false)
            .unwrap();
        let cap_step = wait_for_started_bubble(&mut engine, Some(&present));
        assert!(cap_step.caption_changed);
        assert_eq!(engine.active_caption(), Some("Narrator one"));
        engine.set_caption_immediate("", 1_000, true);
        assert!(engine.active_caption().is_none());
        assert!(engine.snapshot().is_none());
    }

    #[test]
    fn tts_failure_fails_soft_and_sfx_layers_without_blocking_speech() {
        let mut engine = StageAudioEngine::with_test_narrator(FakeNarrator {
            samples_per_clip: 0,
            fail: true,
        });
        let (sfx_ms, _) = engine.play_sfx(StageSfxKind::Rimshot, 0.9, 1.0);
        assert!(sfx_ms >= 750);
        assert_eq!(engine.snapshot().unwrap().active_sfx, 1);

        engine
            .enqueue_voiced_caption(
                "Fail-soft line".into(),
                Some(600),
                None,
                None,
                None,
                false,
                false,
            )
            .unwrap();
        let step = wait_for_started_bubble(&mut engine, None);
        assert!(step.caption_changed);
        assert_eq!(engine.active_caption(), Some("Fail-soft line"));
        assert_eq!(
            engine.snapshot().unwrap().active_speaker.as_deref(),
            Some("narrator")
        );
    }

    #[test]
    fn b1_disconnected_tts_worker_falls_back_to_visual_timing_and_drains() {
        let mut engine = StageAudioEngine::default();
        engine.tts_worker = Some(TtsWorker::spawn_exiting_after_first_job());

        engine
            .enqueue_voiced_caption("Line X".into(), Some(250), None, None, None, false, false)
            .unwrap();
        engine
            .enqueue_voiced_caption("Line Y".into(), Some(250), None, None, None, false, false)
            .unwrap();

        let mut saw_x = false;
        let mut saw_y = false;
        for _ in 0..200 {
            engine.tick(Duration::from_millis(50), false, None);
            match engine.active_caption() {
                Some("Line X") => saw_x = true,
                Some("Line Y") => saw_y = true,
                _ => {}
            }
            if saw_x && saw_y && engine.snapshot().is_none() {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(saw_x, "first line must fall back cleanly after worker exit");
        assert!(saw_y, "second line must also play after worker exit");
        assert!(
            engine.snapshot().is_none(),
            "queue must drain cleanly after worker disconnect"
        );
    }

    #[test]
    fn b2_and_n2_fatal_stream_loss_and_device_release_transfer_to_virtual_and_clear_mixer() {
        let mut engine = StageAudioEngine::with_test_narrator(FakeNarrator {
            samples_per_clip: 4_410,
            fail: false,
        });
        let fatal = Arc::new(AtomicU8::new(FATAL_STREAM_NONE));
        engine.output = Some(CpalStageOutput::mock_for_test(48_000, Arc::clone(&fatal)));
        {
            let mut g = engine.mixer.lock().unwrap();
            g.out_rate = 48_000;
            // 0.5 s speech clip + 0.5 s SFX clip loaded in mixer.
            g.install_speech(PlayingClip {
                samples: Arc::from(vec![0.4f32; 24_000]),
                cursor: 0,
                clip_id: 99,
            });
            g.install_sfx(PlayingClip {
                samples: Arc::from(vec![0.3f32; 24_000]),
                cursor: 0,
                clip_id: 100,
            });
        }
        engine.active_speech = Some(ActiveSpeechPlayback {
            speaker: "narrator".into(),
            clip_id: 99,
            on_mixer: true,
            audio_remaining_ms: 500.0,
            post_gap_remaining_ms: SPEECH_BREATH_GAP_MS,
            hold_remaining_ms: 0.0,
            owns_caption: false,
            bubble_refresh: None,
        });

        // Recoverable Xrun must NOT drop the stream.
        assert!(!is_fatal_stream_error(CpalErrorKind::Xrun));
        assert!(is_fatal_stream_error(CpalErrorKind::DeviceNotAvailable));
        assert!(engine.output_available());

        // Simulate -ENODEV / DeviceNotAvailable on CPAL error callback.
        fatal.store(
            encode_fatal_stream_error(CpalErrorKind::DeviceNotAvailable),
            Ordering::Release,
        );
        assert!(
            !engine.output_available(),
            "fatal flag immediately marks output unavailable"
        );

        engine.tick(Duration::from_millis(16), false, None);
        assert!(engine.output.is_none(), "dead stream must be released");
        assert!(
            !engine.mixer.lock().unwrap().has_active_audio(),
            "N2: mixer must be cleared on release so reopen never replays expired audio"
        );
        assert!(
            engine.mixer.lock().unwrap().speech.is_none(),
            "speech slot must be completely empty after release"
        );
        let snap = engine.snapshot().expect("remaining playback transferred");
        assert!(!snap.output_available);
        assert_eq!(snap.active_sfx, 1);
        assert_eq!(snap.active_speaker.as_deref(), Some("narrator"));

        // Advance virtual time -> speech & SFX drain completely without freezing!
        for _ in 0..50 {
            engine.tick(Duration::from_millis(20), false, None);
        }
        assert!(
            engine.snapshot().is_none(),
            "transferred virtual playback must drain to idle"
        );
    }

    #[test]
    fn n1_repeated_interrupts_purge_stale_jobs_so_urgent_replacement_always_synthesizes() {
        use std::sync::atomic::{AtomicBool, AtomicUsize};

        struct BlockingOnceNarrator {
            release_first: Arc<AtomicBool>,
            calls: Arc<AtomicUsize>,
        }
        impl Narrator for BlockingOnceNarrator {
            fn synthesize(
                &mut self,
                text: &str,
                _voice: &str,
                _rate_wpm: u16,
                _clip_index: usize,
            ) -> Result<Vec<i16>, String> {
                let n = self.calls.fetch_add(1, Ordering::AcqRel);
                if n == 0 {
                    while !self.release_first.load(Ordering::Acquire) {
                        thread::sleep(Duration::from_millis(2));
                    }
                }
                if text == "URGENT" {
                    Ok(vec![5_000; 2_205]) // 100ms
                } else {
                    Ok(vec![1_000; 2_205])
                }
            }
        }

        let release = Arc::new(AtomicBool::new(false));
        let calls = Arc::new(AtomicUsize::new(0));
        let mut engine = StageAudioEngine::with_test_narrator(BlockingOnceNarrator {
            release_first: Arc::clone(&release),
            calls: Arc::clone(&calls),
        });

        // Saturate with 3 batches of 16 lines separated by interrupts while the
        // first job is still blocked in the worker.
        for batch in 0..3 {
            for i in 0..MAX_PENDING_SPEECH {
                engine
                    .enqueue_voiced_caption(
                        format!("stale-{batch}-{i}"),
                        Some(250),
                        None,
                        None,
                        None,
                        false,
                        i == 0 && batch > 0,
                    )
                    .unwrap();
            }
        }

        // Urgent replacement must purge all stale pending jobs and fit cleanly!
        engine
            .enqueue_voiced_caption("URGENT".into(), Some(250), None, None, None, false, true)
            .unwrap();
        release.store(true, Ordering::Release);

        let step = wait_for_started_bubble(&mut engine, None);
        assert!(step.caption_changed);
        assert_eq!(engine.active_caption(), Some("URGENT"));
        // Stale batches were purged, so total calls <= 2 (the blocked first + URGENT)!
        assert!(
            calls.load(Ordering::Acquire) <= 2,
            "stale jobs must be purged instead of running (got {} calls)",
            calls.load(Ordering::Acquire)
        );
    }

    #[test]
    fn n4_and_n6_explicit_hold_pad_and_hide_bar_are_enforced_from_playback_start() {
        // 200ms clips (4410 samples at 22,050 Hz).
        let mut engine = StageAudioEngine::with_test_narrator(FakeNarrator {
            samples_per_clip: 4_410,
            fail: false,
        });

        // Queue Caption 1 with an explicit 2,000 ms hold followed by Caption 2
        // with hide_bar=true and pad_ms=1,000 ms.
        engine
            .enqueue_voiced_caption(
                "Hold me two seconds".into(),
                Some(2_000),
                None,
                None,
                Some(150),
                false,
                false,
            )
            .unwrap();
        engine
            .enqueue_voiced_caption(
                "Hidden narration".into(),
                None,
                None,
                None,
                Some(1_000),
                true,
                false,
            )
            .unwrap();

        let step = wait_for_started_bubble(&mut engine, None);
        assert!(step.caption_changed);
        assert_eq!(engine.active_caption(), Some("Hold me two seconds"));

        // After 1,500 ms (well past 200ms audio + 150ms gap), Caption 1 must STILL
        // be active and Caption 2 must NOT have started yet!
        engine.tick(Duration::from_millis(1_500), false, None);
        assert_eq!(engine.active_caption(), Some("Hold me two seconds"));
        assert_eq!(engine.snapshot().unwrap().queued_speech, 2);

        // Advance another 600 ms (past 2,000 ms hold) -> Caption 2 starts with hide_bar!
        engine.tick(Duration::from_millis(600), false, None);
        assert_eq!(engine.snapshot().unwrap().queued_speech, 1);
        assert_eq!(
            engine.snapshot().unwrap().active_speaker.as_deref(),
            Some("narrator")
        );
        // Caption 2 has hide_bar=true so it must NOT overwrite the caption bar with "Hidden narration".
        assert_ne!(engine.active_caption(), Some("Hidden narration"));

        // Caption 2 has 200ms audio + 1,000ms pad = 1,200ms total turn!
        engine.tick(Duration::from_millis(700), false, None);
        assert!(
            engine.snapshot().is_some_and(|s| s.queued_speech == 1),
            "pad_ms=1000 must keep speech active after 200ms clip finishes"
        );
        engine.tick(Duration::from_millis(600), false, None);
        assert!(engine.snapshot().is_none(), "speech drains after pad_ms");
    }

    #[test]
    fn n5_long_speech_over_30s_keeps_caption_and_refreshes_actor_bubble() {
        // 36-second clip at 22,050 Hz.
        let mut engine = StageAudioEngine::with_test_narrator(FakeNarrator {
            samples_per_clip: SOURCE_SAMPLE_RATE_HZ as usize * 36,
            fail: false,
        });
        let present: BTreeSet<String> = ["clock.duck".into()].into_iter().collect();

        // 1. Long narrator caption stays visible past 30 s.
        engine
            .enqueue_voiced_caption(
                "Long narrator speech".into(),
                None,
                None,
                None,
                None,
                false,
                false,
            )
            .unwrap();
        let cap = wait_for_started_bubble(&mut engine, Some(&present));
        assert!(cap.caption_changed);
        engine.tick(Duration::from_secs(32), false, Some(&present));
        assert_eq!(
            engine.active_caption(),
            Some("Long narrator speech"),
            "36s speech caption must still be visible at 32s"
        );
        engine.tick(Duration::from_secs(5), false, Some(&present));
        assert!(engine.snapshot().is_none());

        // 2. Long actor line emits a bubble refresh past 25 s so the bubble never expires early.
        engine
            .enqueue_voiced_say(
                "clock.duck".into(),
                "A very long dramatic monologue".into(),
                SpeechBubbleStyle::Speech,
                4_000,
                "espeak:en-us".into(),
                None,
                None,
                None,
                false,
            )
            .unwrap();
        let start = wait_for_started_bubble(&mut engine, Some(&present));
        assert_eq!(start.started_bubbles.len(), 1);
        assert_eq!(start.started_bubbles[0].ttl_ms, SPEECH_MAX_TTL_MS);

        let mut refreshed = false;
        for _ in 0..30 {
            let step = engine.tick(Duration::from_secs(1), false, Some(&present));
            if !step.started_bubbles.is_empty() {
                refreshed = true;
                assert_eq!(step.started_bubbles[0].actor, "clock.duck");
                assert!(step.started_bubbles[0].ttl_ms >= 6_000);
                break;
            }
        }
        assert!(
            refreshed,
            "36s actor speech must refresh bubble before 30s expiry"
        );
    }

    #[test]
    fn interrupt_speech_dismisses_playback_owned_caption_but_preserves_unvoiced_caption() {
        let mut engine = StageAudioEngine::with_test_narrator(FakeNarrator {
            samples_per_clip: 4_410,
            fail: false,
        });
        engine
            .enqueue_voiced_caption(
                "Spoken caption".into(),
                Some(5_000),
                None,
                None,
                None,
                false,
                false,
            )
            .unwrap();
        let step = wait_for_started_bubble(&mut engine, None);
        assert!(step.caption_changed);
        assert_eq!(engine.active_caption(), Some("Spoken caption"));

        // Interrupting active spoken caption clears it immediately so stale text doesn't linger.
        engine.interrupt_speech();
        assert!(engine.active_caption().is_none());
        assert!(engine.snapshot().is_none());

        // Manually shown unvoiced caption stays visible if interrupt_speech runs.
        engine.set_caption_immediate("Manual title", 4_000, false);
        engine.interrupt_speech();
        assert_eq!(engine.active_caption(), Some("Manual title"));

        // B4a: Playback-owned caption that lingers after a short 200 ms narration
        // finishes (`active_speech == None`) is still cleared by interrupt_speech().
        engine.set_caption_immediate("", 1_000, false);
        engine
            .enqueue_voiced_caption("Hello".into(), None, None, None, None, false, false)
            .unwrap();
        let step = wait_for_started_bubble(&mut engine, None);
        assert!(step.caption_changed);
        // Advance 400 ms (past 200 ms audio + 150 ms breath gap; readable caption still lingering).
        engine.tick(Duration::from_millis(400), false, None);
        let snap = engine
            .snapshot()
            .expect("caption should still be lingering");
        assert_eq!(snap.queued_speech, 0);
        assert!(snap.active_speaker.is_none());
        assert_eq!(snap.caption.as_deref(), Some("Hello"));
        engine.interrupt_speech();
        assert!(
            engine.active_caption().is_none(),
            "B4: lingering playback-owned caption must clear on interrupt_speech()"
        );

        // B4b: Playback-owned caption lingering while a subsequent actor speaks is
        // ALSO cleared by interrupt_speech(), unless manually replaced first.
        let present: BTreeSet<String> = ["clock.duck".into()].into_iter().collect();
        engine
            .enqueue_voiced_caption(
                "Narrator lead-in".into(),
                None,
                None,
                None,
                None,
                false,
                false,
            )
            .unwrap();
        engine
            .enqueue_voiced_say(
                "clock.duck".into(),
                "Quack reply!".into(),
                SpeechBubbleStyle::Speech,
                2_000,
                "espeak:en-us".into(),
                None,
                None,
                None,
                false,
            )
            .unwrap();
        let _ = wait_for_started_bubble(&mut engine, Some(&present));
        // Advance until narrator's 200 ms clip + 150 ms breath gap finish and clock.duck starts
        // speaking while the narrator's readable caption is still lingering.
        let mut duck_speaking = false;
        for _ in 0..80 {
            engine.tick(Duration::from_millis(25), false, Some(&present));
            if engine.snapshot().and_then(|s| s.active_speaker).as_deref() == Some("clock.duck") {
                duck_speaking = true;
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(
            duck_speaking,
            "clock.duck should take active_speech while narrator caption lingers"
        );
        let snap2 = engine
            .snapshot()
            .expect("duck speaking while caption lingers");
        assert_eq!(snap2.active_speaker.as_deref(), Some("clock.duck"));
        assert_eq!(snap2.caption.as_deref(), Some("Narrator lead-in"));
        engine.interrupt_speech();
        assert!(
            engine.active_caption().is_none(),
            "B4: playback-owned caption must clear even after a subsequent actor took active_speech"
        );

        // Manual caption replacing a spoken caption during playback survives interrupt_speech().
        engine
            .enqueue_voiced_caption("Spoken".into(), Some(3_000), None, None, None, false, false)
            .unwrap();
        let _ = wait_for_started_bubble(&mut engine, None);
        engine.set_caption_immediate("Manual override", 4_000, false);
        engine.interrupt_speech();
        assert_eq!(engine.active_caption(), Some("Manual override"));
    }
}
