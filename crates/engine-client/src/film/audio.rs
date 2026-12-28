//! Offline narration synthesis (`espeak-ng` 22,050 Hz mono PCM16), strict
//! RIFF/WAVE parsing/writing, and unified caption/audio timeline scheduling.

use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) const SAMPLE_RATE: u32 = 22_050;
pub(crate) const SIM_HZ: u64 = 60;
const CHANNELS: u16 = 1;
const BITS_PER_SAMPLE: u16 = 16;
const BLOCK_ALIGN: u16 = CHANNELS * (BITS_PER_SAMPLE / 8);
const BYTE_RATE: u32 = SAMPLE_RATE * BLOCK_ALIGN as u32;
const ESPEAK_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_STDERR_BYTES: usize = 16 * 1024;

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
pub(crate) const fn samples_for_video_frames(total_frames: u64, fps: u32) -> usize {
    if fps == 0 {
        return 0;
    }
    ((total_frames as u128 * SAMPLE_RATE as u128 + (fps as u128) / 2) / fps as u128) as usize
}

/// Converts a positive duration in seconds to whole 60 Hz simulation ticks.
pub(crate) fn seconds_to_sim_ticks(seconds: f32) -> u64 {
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

/// Pluggable speech synthesizer so tests can exercise the full caption/audio
/// timeline deterministically without invoking external subprocesses.
pub(crate) trait Narrator {
    fn synthesize(
        &mut self,
        text: &str,
        voice: &str,
        rate_wpm: u16,
        clip_index: usize,
    ) -> Result<Vec<i16>, String>;
}

/// Production narrator invoking `espeak-ng` into a scoped temporary directory.
pub(crate) struct EspeakNarrator<'a> {
    temp_dir: &'a Path,
}

impl<'a> EspeakNarrator<'a> {
    pub(crate) fn new(temp_dir: &'a Path) -> Self {
        Self { temp_dir }
    }
}

impl Narrator for EspeakNarrator<'_> {
    fn synthesize(
        &mut self,
        text: &str,
        voice: &str,
        rate_wpm: u16,
        clip_index: usize,
    ) -> Result<Vec<i16>, String> {
        synthesize_espeak_pcm16(text, voice, rate_wpm, self.temp_dir, clip_index)
    }
}

/// Synthesizes one caption line through `espeak-ng` into a temporary WAV file,
/// enforces a bounded wall-time timeout, validates the WAV payload strictly,
/// and removes the temporary WAV file before returning.
pub(crate) fn synthesize_espeak_pcm16(
    text: &str,
    voice: &str,
    rate_wpm: u16,
    temp_dir: &Path,
    clip_index: usize,
) -> Result<Vec<i16>, String> {
    let wav_path = temp_dir.join(format!("narration-clip-{clip_index:04}.wav"));
    let mut child = Command::new("espeak-ng")
        .arg("-v")
        .arg(voice)
        .arg("-s")
        .arg(rate_wpm.to_string())
        .arg("-w")
        .arg(&wav_path)
        .arg("--")
        .arg(text)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                "espeak-ng not found on PATH; install espeak-ng or pass --film-no-narration".into()
            } else {
                format!("failed to spawn espeak-ng: {error}")
            }
        })?;

    let stderr_handle = child.stderr.take().map(|mut pipe| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe
                .by_ref()
                .take(MAX_STDERR_BYTES as u64)
                .read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).trim().to_owned()
        })
    });

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= ESPEAK_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = fs::remove_file(&wav_path);
                    if let Some(handle) = stderr_handle {
                        let _ = handle.join();
                    }
                    return Err(format!(
                        "espeak-ng timed out after {}s while synthesizing caption {clip_index}",
                        ESPEAK_TIMEOUT.as_secs()
                    ));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(&wav_path);
                if let Some(handle) = stderr_handle {
                    let _ = handle.join();
                }
                return Err(format!("failed waiting on espeak-ng: {error}"));
            }
        }
    };

    let stderr_text = stderr_handle
        .and_then(|handle| handle.join().ok())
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

    let bytes = fs::read(&wav_path).map_err(|error| {
        let _ = fs::remove_file(&wav_path);
        format!(
            "failed reading espeak-ng output WAV {}: {error}",
            wav_path.display()
        )
    })?;
    let _ = fs::remove_file(&wav_path);
    parse_pcm16_mono_22050_wav(&bytes)
}

/// Strictly parses a RIFF/WAVE PCM16 mono 22,050 Hz file, verifying RIFF
/// framing, `fmt ` parameters, chunk bounds, and `data` sample alignment.
pub(crate) fn parse_pcm16_mono_22050_wav(bytes: &[u8]) -> Result<Vec<i16>, String> {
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
    let mut saw_fmt = false;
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
            if sample_rate != SAMPLE_RATE {
                return Err(format!(
                    "unsupported WAV sample rate {sample_rate} Hz (expected {SAMPLE_RATE} Hz)"
                ));
            }
            if bits_per_sample != BITS_PER_SAMPLE {
                return Err(format!(
                    "unsupported WAV bit depth {bits_per_sample} (expected 16-bit PCM)"
                ));
            }
            if block_align != BLOCK_ALIGN || byte_rate != BYTE_RATE {
                return Err(format!(
                    "inconsistent WAV fmt parameters (block_align={block_align}, byte_rate={byte_rate})"
                ));
            }
            saw_fmt = true;
        } else if chunk_id == b"data" {
            if !saw_fmt {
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

    if !saw_fmt {
        return Err("WAV file missing fmt chunk".into());
    }
    let Some(data) = pcm_slice else {
        return Err("WAV file missing data chunk".into());
    };

    let mut samples = Vec::with_capacity(data.len() / 2);
    for pair in data.chunks_exact(2) {
        samples.push(i16::from_le_bytes([pair[0], pair[1]]));
    }
    Ok(samples)
}

/// Writes a valid 22,050 Hz mono PCM16 RIFF/WAVE file.
pub(crate) fn write_pcm16_mono_22050_wav(path: &Path, samples: &[i16]) -> Result<(), String> {
    let data_bytes = samples
        .len()
        .checked_mul(2)
        .and_then(|len| u32::try_from(len).ok())
        .ok_or_else(|| "mixed narration WAV exceeds 4 GiB RIFF limit".to_owned())?;
    let riff_size = data_bytes
        .checked_add(36)
        .ok_or_else(|| "mixed narration WAV exceeds 4 GiB RIFF limit".to_owned())?;

    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&CHANNELS.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&BYTE_RATE.to_le_bytes());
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
    text: String,
    start_video_tick: u64,
    subtitle_end_video_tick: u64,
    pcm: Option<Vec<i16>>,
}

/// Unified subtitle + narration audio scheduler operating in 60 Hz video
/// timeline ticks (`video_tick = title_card_ticks + sim_tick`).
#[derive(Debug, Default)]
pub(crate) struct CaptionTimeline {
    events: Vec<CaptionEvent>,
    next_free_tick: u64,
}

impl CaptionTimeline {
    pub(crate) fn clip_count(&self) -> usize {
        self.events.len()
    }

    pub(crate) fn has_audio(&self) -> bool {
        self.events.iter().any(|event| event.pcm.is_some())
    }

    /// Monotonic 60 Hz video tick by which all scheduled captions and narration
    /// clips have finished playing (including trailing pad).
    pub(crate) fn drain_until_tick(&self) -> u64 {
        self.next_free_tick
    }

    /// Schedules a narrated or silent caption starting at `now_video_tick` (or
    /// immediately after any still-playing prior caption so lines never collide),
    /// returning the 60 Hz video tick when this caption's wait window ends.
    pub(crate) fn schedule(
        &mut self,
        now_video_tick: u64,
        text: String,
        pcm: Option<Vec<i16>>,
        pad_seconds: f32,
        explicit_hold_seconds: Option<f32>,
    ) -> u64 {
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

        self.events.push(CaptionEvent {
            text,
            start_video_tick: start_tick,
            subtitle_end_video_tick: subtitle_end,
            pcm,
        });
        self.next_free_tick = end_tick;
        end_tick
    }

    /// Returns the caption text active on the bottom subtitle bar at `video_tick`.
    pub(crate) fn active_subtitle(&self, video_tick: u64) -> Option<&str> {
        self.events
            .iter()
            .rev()
            .find(|event| {
                video_tick >= event.start_video_tick && video_tick < event.subtitle_end_video_tick
            })
            .map(|event| event.text.as_str())
    }

    /// Mixes all scheduled PCM clips onto an exact-length 22,050 Hz mono PCM16
    /// buffer matching `total_frames` at `fps` (padding with silence or trimming
    /// cleanly to the exact rounded video duration) and writes the WAV file.
    pub(crate) fn write_mixed_wav(
        &self,
        path: &Path,
        total_frames: u64,
        fps: u32,
    ) -> Result<usize, String> {
        let exact_samples = samples_for_video_frames(total_frames, fps);
        let mut accum = vec![0i32; exact_samples];
        for event in &self.events {
            let Some(ref pcm) = event.pcm else {
                continue;
            };
            let start = tick_to_sample(event.start_video_tick);
            if start >= exact_samples {
                continue;
            }
            let writable = pcm.len().min(exact_samples - start);
            for (dst, &src) in accum[start..start + writable]
                .iter_mut()
                .zip(pcm[..writable].iter())
            {
                *dst = dst.saturating_add(i32::from(src));
            }
        }
        let mixed: Vec<i16> = accum
            .into_iter()
            .map(|sample| sample.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16)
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
    fn wav_parser_rejects_truncated_wrong_rate_and_non_pcm() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("valid.wav");
        write_pcm16_mono_22050_wav(&path, &[10, 20, 30, 40]).unwrap();
        let valid = fs::read(&path).unwrap();

        // Truncated data payload.
        assert!(parse_pcm16_mono_22050_wav(&valid[..valid.len() - 2]).is_err());

        // Wrong sample rate (44,100 Hz).
        let mut wrong_rate = valid.clone();
        wrong_rate[24..28].copy_from_slice(&44_100u32.to_le_bytes());
        assert!(parse_pcm16_mono_22050_wav(&wrong_rate).is_err());

        // Stereo instead of mono.
        let mut stereo = valid.clone();
        stereo[22..24].copy_from_slice(&2u16.to_le_bytes());
        assert!(parse_pcm16_mono_22050_wav(&stereo).is_err());

        // Non-PCM format (IEEE float = 3).
        let mut float_fmt = valid;
        float_fmt[20..22].copy_from_slice(&3u16.to_le_bytes());
        assert!(parse_pcm16_mono_22050_wav(&float_fmt).is_err());
    }

    #[test]
    fn caption_timeline_prevents_overlap_and_mixes_exact_duration() {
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

        // Mix for 90 frames at 30 fps (= 3.0 s = 66,150 samples exactly).
        let dir = tempfile::tempdir().unwrap();
        let mixed_path = dir.path().join("mix.wav");
        let written = timeline.write_mixed_wav(&mixed_path, 90, 30).unwrap();
        assert_eq!(written, 66_150);
        let parsed = parse_pcm16_mono_22050_wav(&fs::read(&mixed_path).unwrap()).unwrap();
        assert_eq!(parsed.len(), 66_150);
        // Before tick 60 (1.0 s) is silent.
        assert_eq!(parsed[0], 0);
        assert_eq!(parsed[tick_to_sample(60)], 1000);
        assert_eq!(parsed[tick_to_sample(105)], 2000);
        // Tail after tick 135 is padded silence.
        assert_eq!(parsed[66_149], 0);
    }

    #[test]
    fn tick_to_sample_is_drift_free() {
        assert_eq!(tick_to_sample(60), 22_050);
        assert_eq!(tick_to_sample(120), 44_100);
        assert_eq!(samples_for_video_frames(30, 30), 22_050);
        assert_eq!(samples_for_video_frames(60, 60), 22_050);
    }
}
