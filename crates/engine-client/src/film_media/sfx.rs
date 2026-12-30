//! Deterministic built-in procedural SFX & sting synthesizer for headless
//! stage filming (`engine-client --film` and `--stage-session`).
//!
//! All sounds are generated purely in-process at 22,050 Hz mono PCM16 using
//! deterministic `f64` DSP and fixed-seed PRNGs — zero external audio assets,
//! zero subprocesses, and bit-for-bit identical output across rewinds and runs.

use std::f64::consts::TAU;

use spacewars_control::{
    STAGE_SFX_MAX_PITCH, STAGE_SFX_MAX_VOLUME, STAGE_SFX_MIN_PITCH, STAGE_SFX_MIN_VOLUME,
    StageSfxKind,
};

use super::audio::{SAMPLE_RATE, tick_to_sample};

/// Target peak amplitude at `volume = 1.0` (~-3.7 dBFS), balanced cleanly
/// alongside Piper/espeak narration with comfortable headroom for overlays.
const TARGET_PEAK_AT_UNITY: f64 = 0.65 * 32_767.0;
const MIN_FILTER_HZ: f64 = 25.0;
const MAX_FILTER_HZ: f64 = 9_000.0;

/// Deterministic SplitMix64 PRNG so noise-based effects (`thunder`, `rimshot`,
/// `whoosh`, `applause`, `spotlight`, `caw`) are bit-for-bit identical on
/// every platform and replay.
struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform sample in `[-1.0, 1.0]`.
    fn next_bipolar(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        let unit = (bits as f64) * (1.0 / ((1u64 << 53) as f64));
        unit * 2.0 - 1.0
    }

    /// Uniform sample in `[0.0, 1.0)`.
    fn next_unit(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        (bits as f64) * (1.0 / ((1u64 << 53) as f64))
    }
}

/// Stable 2-pole Chamberlin state-variable filter operating in `f64` for clean
/// low-pass, band-pass, and high-pass shaping without coefficient blow-up.
#[derive(Default)]
struct StateVariableFilter {
    low: f64,
    band: f64,
}

impl StateVariableFilter {
    fn step(&mut self, input: f64, cutoff_hz: f64, q: f64, sample_rate: f64) -> (f64, f64, f64) {
        let clamped_hz = cutoff_hz.clamp(MIN_FILTER_HZ, MAX_FILTER_HZ);
        let f = (2.0 * (std::f64::consts::PI * clamped_hz / sample_rate).sin()).min(1.4);
        let damp = (1.0 / q.max(0.5)).clamp(0.15, 2.0);
        // Oversample 2x internally so high-Q resonant sweeps stay unconditionally stable.
        let mut high = 0.0;
        for _ in 0..2 {
            high = input - self.low - damp * self.band;
            self.band += 0.5 * f * high;
            self.low += 0.5 * f * self.band;
        }
        (self.low, self.band, high)
    }
}

/// Synthesizes one deterministic 22,050 Hz mono PCM16 sound effect clip for
/// `sound` scaled by `volume` (`0.05..=1.5`) and `pitch` (`0.5..=2.0`).
pub fn synthesize_sfx_pcm16(sound: StageSfxKind, volume: f32, pitch: f32) -> Vec<i16> {
    let volume = f64::from(if volume.is_finite() {
        volume.clamp(STAGE_SFX_MIN_VOLUME, STAGE_SFX_MAX_VOLUME)
    } else {
        1.0
    });
    let pitch = f64::from(if pitch.is_finite() {
        pitch.clamp(STAGE_SFX_MIN_PITCH, STAGE_SFX_MAX_PITCH)
    } else {
        1.0
    });
    let sr = f64::from(SAMPLE_RATE);
    // Use `tick_to_sample(duration_ticks)` (floor at 60 Hz boundary) so odd tick
    // counts like `sad_trombone` (87 ticks = 31,972.5 samples -> 31,972) always
    // round-trip cleanly back to the exact canonical tick count under
    // `samples_to_sim_ticks_ceil`.
    let len = tick_to_sample(sound.duration_ticks()).max(64);
    let mut raw = vec![0.0f64; len];

    match sound {
        StageSfxKind::Rimshot => render_rimshot(&mut raw, sr, pitch),
        StageSfxKind::SadTrombone => render_sad_trombone(&mut raw, sr, pitch),
        StageSfxKind::Boing => render_boing(&mut raw, sr, pitch),
        StageSfxKind::Thunder => render_thunder(&mut raw, sr, pitch),
        StageSfxKind::Chime => render_chime(&mut raw, sr, pitch),
        StageSfxKind::Fanfare => render_fanfare(&mut raw, sr, pitch),
        StageSfxKind::DramaticSting => render_dramatic_sting(&mut raw, sr, pitch),
        StageSfxKind::Whoosh => render_whoosh(&mut raw, sr, pitch),
        StageSfxKind::Spotlight => render_spotlight(&mut raw, sr, pitch),
        StageSfxKind::Quack => render_quack(&mut raw, sr, pitch),
        StageSfxKind::Caw => render_caw(&mut raw, sr, pitch),
        StageSfxKind::Applause => render_applause(&mut raw, sr, pitch),
    }

    apply_edge_fades(&mut raw, sr);

    let peak = raw
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(0.0f64, |acc, v| acc.max(v.abs()));
    if peak <= 1e-9 {
        return vec![0i16; len];
    }

    let gain = (TARGET_PEAK_AT_UNITY / peak) * volume;
    // TARGET_PEAK_AT_UNITY * STAGE_SFX_MAX_VOLUME (0.65 * 1.5 = 0.975 FS) fits
    // cleanly within PCM16 without pre-limiting; overlap limiting runs once in
    // `CaptionTimeline::write_mixed_wav` when multiple tracks sum.
    raw.into_iter()
        .map(|s| {
            let scaled = if s.is_finite() { s * gain } else { 0.0 };
            scaled
                .round()
                .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
        })
        .collect()
}

fn apply_edge_fades(buf: &mut [f64], sr: f64) {
    let fade_in = ((0.003 * sr) as usize).min(buf.len() / 4).max(1);
    let fade_out = ((0.012 * sr) as usize).min(buf.len() / 3).max(1);
    for (i, sample) in buf.iter_mut().take(fade_in).enumerate() {
        *sample *= i as f64 / fade_in as f64;
    }
    let len = buf.len();
    for i in 0..fade_out {
        let idx = len - 1 - i;
        buf[idx] *= i as f64 / fade_out as f64;
    }
}

fn additive_brass(phase: f64, harmonics: usize, brightness: f64) -> f64 {
    let mut sum = 0.0;
    for k in 1..=harmonics {
        let kf = k as f64;
        let weight = brightness.powf(kf - 1.0) / kf;
        sum += (phase * kf).sin() * weight;
    }
    sum
}

fn smooth_gate(local_t: f64, dur: f64, attack: f64, release: f64) -> f64 {
    if local_t < 0.0 || local_t >= dur {
        return 0.0;
    }
    let atk = if attack > 0.0 {
        (local_t / attack).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let rel = if release > 0.0 {
        ((dur - local_t) / release).clamp(0.0, 1.0)
    } else {
        1.0
    };
    atk * rel
}

/// Classic comedy *ba-dum-TSS!* (snare tap → tom drop → shimmering cymbal).
fn render_rimshot(buf: &mut [f64], sr: f64, pitch: f64) {
    let mut rng = DeterministicRng::new(0x5249_4D53_484F_5401);
    let mut snare_svf = StateVariableFilter::default();
    let mut cym_svf = StateVariableFilter::default();
    let mut snare_phase = 0.0;
    let mut tom_phase = 0.0;
    let cym_freqs = [3110.0, 4420.0, 5810.0, 7250.0];
    let mut cym_phases = [0.0; 4];

    for (i, out) in buf.iter_mut().enumerate() {
        let t = i as f64 / sr;
        let noise = rng.next_bipolar();
        let mut acc = 0.0;

        // Hit 1: Snare tap (0.00..0.15 s)
        if t < 0.15 {
            let lt = t;
            let freq = (195.0 - 55.0 * (lt / 0.15).min(1.0)) * pitch;
            snare_phase += TAU * freq.clamp(40.0, MAX_FILTER_HZ) / sr;
            let body = snare_phase.sin() * (-lt / 0.032).exp();
            let (_, bp, _) = snare_svf.step(noise, 2600.0 * pitch.sqrt(), 1.2, sr);
            let rattle = bp * (-lt / 0.042).exp();
            acc += (body * 0.7 + rattle * 0.9) * (lt / 0.003).min(1.0);
        }

        // Hit 2: Tom drop (0.16..0.35 s)
        if (0.16..0.35).contains(&t) {
            let lt = t - 0.16;
            let freq = (170.0 - 78.0 * (lt / 0.19).min(1.0)) * pitch;
            tom_phase += TAU * freq.clamp(40.0, MAX_FILTER_HZ) / sr;
            let env = (-lt / 0.068).exp() * (lt / 0.003).min(1.0);
            acc += (tom_phase.sin() + 0.25 * (2.0 * tom_phase).sin()) * env * 0.95;
        }

        // Hit 3: Cymbal sizzle (0.36..end)
        if t >= 0.36 {
            let lt = t - 0.36;
            let (_, _, hp) = cym_svf.step(noise, 4300.0 * pitch.sqrt(), 0.9, sr);
            let mut metal = 0.0;
            for (k, &f) in cym_freqs.iter().enumerate() {
                let hz = (f * pitch.sqrt()).clamp(400.0, MAX_FILTER_HZ);
                cym_phases[k] += TAU * hz / sr;
                metal += cym_phases[k].sin() * 0.18;
            }
            let env = (-lt / 0.165).exp() * (lt / 0.004).min(1.0);
            acc += (hp * 0.85 + metal * 0.45) * env * 0.9;
        }

        *out = acc;
    }
}

/// Descending chromatic comic brass *wah-wah-wah-waaaah!*.
fn render_sad_trombone(buf: &mut [f64], sr: f64, pitch: f64) {
    // D4 -> C#4 -> C4 -> B3 (with drooping vibrato tail on final note)
    let notes: [(f64, f64, f64, bool); 4] = [
        (0.00, 0.27, 293.66, false),
        (0.29, 0.27, 277.18, false),
        (0.58, 0.27, 261.63, false),
        (0.87, 0.56, 246.94, true),
    ];
    let mut svf = StateVariableFilter::default();
    let mut phase = 0.0;
    let mut last_cutoff = 500.0 * pitch.sqrt();

    for (i, out) in buf.iter_mut().enumerate() {
        let t = i as f64 / sr;
        let mut active = None;
        for &(start, dur, base_hz, droop) in &notes {
            if t >= start && t < start + dur {
                active = Some((t - start, dur, base_hz, droop));
                break;
            }
        }
        // Apply the note envelope BEFORE the filter so note releases ring
        // continuously into rests with zero sample discontinuities or clicks.
        let (driven, cutoff) = if let Some((lt, dur, base_hz, droop)) = active {
            let progress = (lt / dur).clamp(0.0, 1.0);
            // Expressive trombone slide-in + sad droop on the final note.
            let scoop = 1.0 - 0.035 * (-lt / 0.045).exp();
            let tail_bend = if droop {
                let bend = 1.0 - 0.095 * progress * progress;
                let vib = 1.0 + 0.018 * (TAU * 5.6 * lt).sin() * progress.min(0.8);
                bend * vib
            } else {
                1.0 - 0.018 * progress
            };
            let hz = (base_hz * pitch * scoop * tail_bend).clamp(45.0, MAX_FILTER_HZ);
            phase += TAU * hz / sr;
            let raw_horn = additive_brass(phase, 7, 0.86);
            // Mute "wah" filter envelope opens briefly then closes nasally.
            let wah = 0.55 + 0.45 * (std::f64::consts::PI * progress.powf(0.7)).sin();
            let cutoff = (420.0 + 1350.0 * wah) * pitch.sqrt();
            let env = smooth_gate(lt, dur, 0.028, if droop { 0.14 } else { 0.05 });
            last_cutoff = cutoff;
            (raw_horn * env, cutoff)
        } else {
            (0.0, last_cutoff)
        };
        let (lp, bp, _) = svf.step(driven, cutoff, 1.5, sr);
        *out = lp * 0.72 + bp * 0.35;
    }
}

/// Cartoon spring bounce (upward pitch sweep with springy FM wobble).
fn render_boing(buf: &mut [f64], sr: f64, pitch: f64) {
    let mut phase = 0.0;
    let dur = buf.len() as f64 / sr;
    for (i, out) in buf.iter_mut().enumerate() {
        let t = i as f64 / sr;
        let p = (t / dur).clamp(0.0, 1.0);
        let rise = 125.0 + 225.0 * (1.0 - (-t / 0.11).exp());
        let wobble_depth = 0.34 * (-t / 0.22).exp();
        let wobble = 1.0 + wobble_depth * (TAU * 19.5 * t).sin();
        let hz = (rise * wobble * pitch).clamp(40.0, MAX_FILTER_HZ);
        phase += TAU * hz / sr;
        let body = phase.sin() + 0.38 * (2.0 * phase).sin() + 0.16 * (3.0 * phase).sin();
        let env = (t / 0.005).min(1.0) * (-t / 0.16).exp() * (1.0 - p * 0.25);
        *out = body * env;
    }
}

/// Dramatic lightning crack followed by rolling low-frequency thunder rumble.
fn render_thunder(buf: &mut [f64], sr: f64, pitch: f64) {
    let mut rng = DeterministicRng::new(0x5448_554E_4445_5204);
    let mut crack_svf = StateVariableFilter::default();
    let mut rumble_svf_a = StateVariableFilter::default();
    let mut rumble_svf_b = StateVariableFilter::default();
    let mut sub1 = 0.0;
    let mut sub2 = 0.0;

    for (i, out) in buf.iter_mut().enumerate() {
        let t = i as f64 / sr;
        let n1 = rng.next_bipolar();
        let n2 = rng.next_bipolar();

        // Sharp initial double lightning crack.
        let crack_env = (-t / 0.028).exp()
            + 0.7 * (-((t - 0.055).max(0.0)) / 0.035).exp() * if t >= 0.055 { 1.0 } else { 0.0 };
        let (_, crack_bp, _) = crack_svf.step(n1, 1150.0 * pitch.sqrt(), 0.9, sr);

        // Rolling storm rumble with two secondary swells.
        let swell_a = (-((t - 0.38) / 0.24).powi(2)).exp();
        let swell_b = 0.65 * (-((t - 0.86) / 0.30).powi(2)).exp();
        let rumble_env =
            ((t / 0.025).min(1.0) * (-t / 0.72).exp()) * (0.65 + 0.55 * swell_a + 0.45 * swell_b);
        let cutoff = (260.0 - 175.0 * (t / 1.6).min(1.0)) * pitch.sqrt();
        let (lp1, _, _) = rumble_svf_a.step(n2, cutoff, 0.8, sr);
        let (lp2, _, _) = rumble_svf_b.step(lp1, cutoff * 0.9, 0.75, sr);

        sub1 += TAU * (54.0 * pitch.sqrt()).clamp(30.0, 220.0) / sr;
        sub2 += TAU * (73.0 * pitch.sqrt()).clamp(35.0, 280.0) / sr;
        let sub = (sub1.sin() * 0.6 + sub2.sin() * 0.4) * (-t / 0.55).exp() * (0.5 + 0.5 * swell_a);

        *out = crack_bp * crack_env * 0.9 + lp2 * rumble_env * 2.2 + sub * 0.28;
    }
}

/// Warm resonant midnight clock bell chime.
fn render_chime(buf: &mut [f64], sr: f64, pitch: f64) {
    let base = 587.33 * pitch; // D5
    // Tubular bell harmonic ratios + distinct decay constants.
    let partials: [(f64, f64, f64); 5] = [
        (1.000, 1.00, 0.36),
        (2.000, 0.52, 0.26),
        (2.756, 0.34, 0.19),
        (4.070, 0.18, 0.11),
        (5.404, 0.10, 0.07),
    ];
    let mut phases = [0.0f64; 5];

    for (i, out) in buf.iter_mut().enumerate() {
        let t = i as f64 / sr;
        let atk = (t / 0.0025).min(1.0);
        let shimmer = 1.0 + 0.08 * (TAU * 3.8 * t).sin();
        let mut acc = 0.0;
        for (idx, &(ratio, amp, tau)) in partials.iter().enumerate() {
            let hz = (base * ratio).clamp(50.0, MAX_FILTER_HZ);
            phases[idx] += TAU * hz / sr;
            acc += phases[idx].sin() * amp * (-t / tau).exp();
        }
        *out = acc * atk * shimmer;
    }
}

/// Bright celebratory brass fanfare (`C5–E5–G5–C6` chord).
fn render_fanfare(buf: &mut [f64], sr: f64, pitch: f64) {
    let seq: [(f64, f64, f64); 3] = [
        (0.00, 0.135, 523.25),
        (0.145, 0.135, 659.25),
        (0.29, 0.135, 783.99),
    ];
    let chord_freqs = [523.25, 659.25, 783.99, 1046.50];
    let mut lead_phase = 0.0;
    let mut chord_phases = [0.0f64; 4];
    let mut svf = StateVariableFilter::default();
    let total_dur = buf.len() as f64 / sr;

    for (i, out) in buf.iter_mut().enumerate() {
        let t = i as f64 / sr;
        let mut acc = 0.0;

        for &(start, dur, hz) in &seq {
            if t >= start && t < start + dur {
                let lt = t - start;
                let freq = (hz * pitch).clamp(60.0, MAX_FILTER_HZ);
                lead_phase += TAU * freq / sr;
                let env = smooth_gate(lt, dur, 0.012, 0.028);
                acc += additive_brass(lead_phase, 6, 0.82) * env;
            }
        }

        if t >= 0.44 {
            let lt = t - 0.44;
            let dur = total_dur - 0.44;
            let vib = 1.0 + 0.008 * (TAU * 5.8 * lt).sin() * (lt / 0.25).min(1.0);
            let env = smooth_gate(lt, dur, 0.018, 0.22);
            for (k, &hz) in chord_freqs.iter().enumerate() {
                let freq = (hz * pitch * vib).clamp(60.0, MAX_FILTER_HZ);
                chord_phases[k] += TAU * freq / sr;
                let weight = if k == 3 { 0.45 } else { 0.34 };
                acc += additive_brass(chord_phases[k], 5, 0.80) * weight * env;
            }
        }

        let (lp, _, _) = svf.step(
            acc,
            (3400.0 * pitch.sqrt()).clamp(400.0, MAX_FILTER_HZ),
            0.9,
            sr,
        );
        *out = lp;
    }
}

/// Classic suspenseful *DUN-DUN-DUUUUN!* dramatic minor orchestral sting.
fn render_dramatic_sting(buf: &mut [f64], sr: f64, pitch: f64) {
    // Two tense G punches, then big C-minor resolve chord + timpani boom.
    let hits: [(f64, f64, &[f64], f64); 3] = [
        (0.00, 0.19, &[196.00, 392.00, 493.88], 98.0),
        (0.22, 0.19, &[196.00, 392.00, 493.88], 98.0),
        (0.44, 0.65, &[130.81, 196.00, 261.63, 311.13, 392.00], 65.41),
    ];
    let mut voice_phases = [0.0f64; 5];
    let mut timp_phase = 0.0;
    let mut svf = StateVariableFilter::default();

    for (i, out) in buf.iter_mut().enumerate() {
        let t = i as f64 / sr;
        let mut acc = 0.0;
        for &(start, dur, freqs, timp_hz) in &hits {
            if t >= start && t < start + dur {
                let lt = t - start;
                let env = smooth_gate(lt, dur, 0.008, if dur > 0.3 { 0.28 } else { 0.05 });
                let punch = 1.0 + 0.35 * (-lt / 0.04).exp();
                for (k, &base_hz) in freqs.iter().enumerate() {
                    let detune = 1.0 + (k as f64 - 2.0) * 0.0025;
                    let hz = (base_hz * pitch * detune).clamp(40.0, MAX_FILTER_HZ);
                    voice_phases[k] += TAU * hz / sr;
                    acc += additive_brass(voice_phases[k], 6, 0.84) * (0.36 * env * punch);
                }
                let timp_f = (timp_hz * pitch * (1.0 + 0.22 * (-lt / 0.035).exp()))
                    .clamp(35.0, MAX_FILTER_HZ);
                timp_phase += TAU * timp_f / sr;
                acc += timp_phase.sin() * (-lt / 0.14).exp() * 0.75;
            }
        }
        let (lp, _, _) = svf.step(
            acc,
            (2400.0 * pitch.sqrt()).clamp(300.0, MAX_FILTER_HZ),
            0.9,
            sr,
        );
        *out = lp;
    }
}

/// Fast swept-bandpass cinematic swoosh for camera cuts, dives, or swoops.
fn render_whoosh(buf: &mut [f64], sr: f64, pitch: f64) {
    let mut rng = DeterministicRng::new(0x5748_4F4F_5348_0808);
    let mut svf = StateVariableFilter::default();
    let dur = buf.len() as f64 / sr;

    for (i, out) in buf.iter_mut().enumerate() {
        let t = i as f64 / sr;
        let p = (t / dur).clamp(0.0, 1.0);
        let bell = (std::f64::consts::PI * p.powf(0.85)).sin().powf(1.4);
        let center_hz = (240.0 + 2100.0 * bell) * pitch;
        let noise = rng.next_bipolar();
        let (_, bp, _) = svf.step(noise, center_hz, 2.2, sr);
        *out = bp * bell;
    }
}

/// Theatrical stage-spotlight relay *ka-CHUNK!* switch click + brief warm hum.
fn render_spotlight(buf: &mut [f64], sr: f64, pitch: f64) {
    let mut rng = DeterministicRng::new(0x5350_4F54_4C49_4709);
    let mut click_svf = StateVariableFilter::default();
    let mut thud_phase = 0.0;
    let mut hum_phase = 0.0;

    for (i, out) in buf.iter_mut().enumerate() {
        let t = i as f64 / sr;
        let noise = rng.next_bipolar();
        let mut acc = 0.0;

        // First relay contact click (0.00..0.028 s)
        if t < 0.028 {
            let (_, bp, _) = click_svf.step(noise, 2800.0 * pitch.sqrt(), 1.6, sr);
            acc += bp * (-t / 0.007).exp() * 0.9;
        }
        // Heavy mechanical latch thunk (0.042..0.11 s)
        if t >= 0.042 {
            let lt = t - 0.042;
            let (_, bp, _) = click_svf.step(noise, 1800.0 * pitch.sqrt(), 1.4, sr);
            let thud_hz = (210.0 - 95.0 * (lt / 0.05).min(1.0)) * pitch;
            thud_phase += TAU * thud_hz.clamp(40.0, MAX_FILTER_HZ) / sr;
            acc += (bp * (-lt / 0.009).exp() * 1.1) + thud_phase.sin() * (-lt / 0.022).exp() * 0.95;

            // Warm brief stage transformer hum bloom.
            hum_phase += TAU * (120.0 * pitch).clamp(45.0, 480.0) / sr;
            let hum_env = (lt / 0.015).min(1.0) * (-lt / 0.075).exp();
            acc += (hum_phase.sin() + 0.35 * (2.0 * hum_phase).sin()) * hum_env * 0.25;
        }
        *out = acc;
    }
}

/// Cheerful formant-shaped cartoon duck quack.
fn render_quack(buf: &mut [f64], sr: f64, pitch: f64) {
    let mut phase = 0.0;
    let mut f1 = StateVariableFilter::default();
    let mut f2 = StateVariableFilter::default();
    let dur = buf.len() as f64 / sr;

    for (i, out) in buf.iter_mut().enumerate() {
        let t = i as f64 / sr;
        let p = (t / dur).clamp(0.0, 1.0);
        // Quick nasal rise then classic downward duck bend.
        let pitch_curve = if p < 0.22 {
            310.0 + 45.0 * (p / 0.22)
        } else {
            355.0 - 150.0 * ((p - 0.22) / 0.78).powf(0.85)
        };
        let hz = (pitch_curve * pitch).clamp(60.0, MAX_FILTER_HZ);
        phase += TAU * hz / sr;
        let glottal = additive_brass(phase, 9, 0.92);
        let f1_hz = (980.0 - 240.0 * p) * pitch.sqrt();
        let f2_hz = (2150.0 - 520.0 * p) * pitch.sqrt();
        let (_, b1, _) = f1.step(glottal, f1_hz, 3.2, sr);
        let (_, b2, _) = f2.step(glottal, f2_hz, 3.8, sr);
        let env = smooth_gate(t, dur, 0.014, 0.085);
        *out = (b1 * 0.78 + b2 * 0.55) * env;
    }
}

/// Raspy perched crow caw.
fn render_caw(buf: &mut [f64], sr: f64, pitch: f64) {
    let mut rng = DeterministicRng::new(0x4341_5743_4157_0B0B);
    let mut phase = 0.0;
    let mut rasp_phase = 0.0;
    let mut formant = StateVariableFilter::default();
    let mut breath = StateVariableFilter::default();
    let dur = buf.len() as f64 / sr;

    for (i, out) in buf.iter_mut().enumerate() {
        let t = i as f64 / sr;
        let p = (t / dur).clamp(0.0, 1.0);
        // Arch up then drop raspy.
        let arch = (std::f64::consts::PI * p.powf(0.7)).sin();
        let jitter = 1.0 + 0.04 * (TAU * 46.0 * t).sin();
        let hz = ((440.0 + 185.0 * arch) * pitch * jitter).clamp(70.0, MAX_FILTER_HZ);
        phase += TAU * hz / sr;
        rasp_phase += TAU * (44.0 * pitch.sqrt()) / sr;

        let raw = additive_brass(phase, 8, 0.90) * (0.68 + 0.32 * rasp_phase.sin());
        let (_, nasal, _) = formant.step(raw, (1320.0 + 300.0 * arch) * pitch.sqrt(), 2.8, sr);
        let (_, grit, _) = breath.step(rng.next_bipolar(), 2200.0 * pitch.sqrt(), 1.4, sr);
        let env = smooth_gate(t, dur, 0.025, 0.12);
        *out = (nasal * 0.85 + grit * 0.18) * env;
    }
}

/// Warm theatrical audience handclap swell (deterministic layered clap grains).
fn render_applause(buf: &mut [f64], sr: f64, pitch: f64) {
    let mut rng = DeterministicRng::new(0x4150_504C_4155_530C);
    let dur = buf.len() as f64 / sr;
    let grain_count = 72usize;

    for _ in 0..grain_count {
        // Spread grains across [0.02, dur - 0.08] with denser core in the middle.
        let start_s = 0.02 + rng.next_unit() * (dur - 0.11).max(0.1);
        let grain_dur = 0.018 + rng.next_unit() * 0.020;
        let center_hz = (950.0 + rng.next_unit() * 1650.0) * pitch.sqrt();
        let amp = 0.45 + rng.next_unit() * 0.55;
        let start_idx = ((start_s * sr) as usize).min(buf.len());
        let grain_len = ((grain_dur * sr) as usize).min(buf.len().saturating_sub(start_idx));
        let mut svf = StateVariableFilter::default();

        for j in 0..grain_len {
            let lt = j as f64 / sr;
            let env = (lt / 0.002).min(1.0) * (-lt / (grain_dur * 0.32)).exp();
            let (_, bp, _) = svf.step(rng.next_bipolar(), center_hz, 1.8, sr);
            buf[start_idx + j] += bp * env * amp;
        }
    }

    // Wrap the whole audience in a smooth theatrical swell and fade-out.
    for (i, sample) in buf.iter_mut().enumerate() {
        let t = i as f64 / sr;
        let swell = (t / 0.22).min(1.0) * ((dur - t) / 0.48).clamp(0.0, 1.0);
        *sample *= swell;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_sfx_kinds_are_deterministic_non_silent_bounded_and_click_free() {
        for sound in StageSfxKind::ALL {
            let a = synthesize_sfx_pcm16(sound, 0.85, 1.0);
            let b = synthesize_sfx_pcm16(sound, 0.85, 1.0);
            assert_eq!(a, b, "SFX {:?} must be bit-for-bit deterministic", sound);

            let expected_len = tick_to_sample(sound.duration_ticks());
            assert_eq!(a.len(), expected_len);
            assert_eq!(
                super::super::audio::samples_to_sim_ticks_ceil(a.len()),
                sound.duration_ticks(),
                "SFX {:?} sample length must match exact canonical tick count",
                sound.as_str()
            );
            assert_eq!(
                super::super::audio::seconds_to_sim_ticks(sound.duration_seconds()),
                sound.duration_ticks(),
                "SFX {:?} duration_seconds must match duration_ticks",
                sound.as_str()
            );

            let peak = a.iter().map(|&s| i32::from(s).abs()).max().unwrap_or(0);
            assert!(
                peak > 8_000,
                "SFX {:?} too quiet (peak={peak})",
                sound.as_str()
            );
            assert!(
                peak <= 32_767,
                "SFX {:?} exceeded PCM16 bounds (peak={peak})",
                sound.as_str()
            );

            // Edge fades guarantee zero-click start and end samples.
            assert_eq!(a[0], 0, "SFX {:?} first sample must start at 0", sound);
            assert_eq!(
                *a.last().unwrap(),
                0,
                "SFX {:?} last sample must end at 0",
                sound
            );

            // Extreme pitch & volume combinations stay bounded and non-silent.
            for &pitch in &[STAGE_SFX_MIN_PITCH, STAGE_SFX_MAX_PITCH] {
                let extreme = synthesize_sfx_pcm16(sound, STAGE_SFX_MAX_VOLUME, pitch);
                assert_eq!(extreme.len(), expected_len);
                let ex_peak = extreme
                    .iter()
                    .map(|&s| i32::from(s).abs())
                    .max()
                    .unwrap_or(0);
                assert!(ex_peak > 10_000 && ex_peak <= 32_767);
            }
        }
    }

    #[test]
    fn volume_and_pitch_parameters_meaningfully_shape_output() {
        let quiet = synthesize_sfx_pcm16(StageSfxKind::Boing, 0.25, 1.0);
        let loud = synthesize_sfx_pcm16(StageSfxKind::Boing, 1.0, 1.0);
        let quiet_peak = quiet.iter().map(|&s| i32::from(s).abs()).max().unwrap();
        let loud_peak = loud.iter().map(|&s| i32::from(s).abs()).max().unwrap();
        assert!(
            loud_peak > quiet_peak * 3,
            "volume 1.0 peak ({loud_peak}) should be much louder than volume 0.25 ({quiet_peak})"
        );

        let low = synthesize_sfx_pcm16(StageSfxKind::Chime, 0.85, 0.6);
        let high = synthesize_sfx_pcm16(StageSfxKind::Chime, 0.85, 1.6);
        assert_ne!(low, high);
        // Higher pitch chime should exhibit significantly more zero-crossings.
        let zc = |samples: &[i16]| -> usize {
            samples
                .windows(2)
                .filter(|w| (w[0] >= 0) != (w[1] >= 0))
                .count()
        };
        assert!(
            zc(&high) > zc(&low) * 2,
            "higher pitch should raise zero-crossing rate (low={}, high={})",
            zc(&low),
            zc(&high)
        );
    }

    #[test]
    fn sad_trombone_note_releases_have_no_internal_click_discontinuities() {
        let pcm = synthesize_sfx_pcm16(StageSfxKind::SadTrombone, 0.85, 1.0);
        // Check around all four note releases (0.27s, 0.56s, 0.85s, 1.43s):
        // adjacent sample jumps must stay smooth rather than jumping thousands of units.
        for release_s in [0.27, 0.56, 0.85, 1.43] {
            let center = (release_s * f64::from(SAMPLE_RATE)) as usize;
            let lo = center.saturating_sub(220);
            let hi = (center + 220).min(pcm.len() - 1);
            let max_step = pcm[lo..=hi]
                .windows(2)
                .map(|w| (i32::from(w[1]) - i32::from(w[0])).abs())
                .max()
                .unwrap_or(0);
            assert!(
                max_step < 1_500,
                "sad_trombone release near {release_s}s had click jump of {max_step} PCM units"
            );
        }
    }
}
