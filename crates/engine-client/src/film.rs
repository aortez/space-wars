//! Native headless stage-play filming (`engine-client --film`).
//!
//! Steps any supported Spacewars scenario deterministically at 60 Hz in-process
//! without Xvfb or desktop display servers, composites full-window title cards
//! and bottom narrator subtitles through Slint's `MinimalSoftwareWindow`, mixes
//! Piper neural or `espeak-ng` narration and voiced character audio on an
//! exact-duration 22,050 Hz PCM16 timeline, and writes an atomic H.264/AAC MP4
//! outside Git repositories.

use std::env;
use std::fs;
use std::path::PathBuf;

use clap::Args;
use spacewars_control::{
    FilmBeatFailure, FilmResult, STAGE_PLAY_SCHEMA_VERSION, STAGE_SUPPORTED_FPS, StagePlayScript,
    StageSessionRequest,
};

use engine_client::film_media::{audio, encode};

pub(crate) mod camera;
mod runner;
mod session;
mod strip;

#[derive(Args, Debug, Clone, Default)]
#[group(id = "film_options")]
pub(crate) struct Options {
    /// Render a stage-play JSON cue sheet headlessly to an MP4 video.
    #[arg(long, value_name = "PLAY.JSON")]
    pub film: Option<PathBuf>,

    /// Explicit destination MP4 file path (must be outside any Git repository).
    #[arg(
        long,
        value_name = "MP4",
        requires = "film",
        conflicts_with = "film_dir"
    )]
    pub film_output: Option<PathBuf>,

    /// Output directory for auto-named MP4 files (overrides SPACEWARS_FILM_DIR).
    #[arg(long, value_name = "DIR")]
    pub film_dir: Option<PathBuf>,

    /// Override the script's export framerate (15, 20, 30, or 60).
    #[arg(long, value_name = "FPS", requires = "film", value_parser = parse_film_fps)]
    pub film_fps: Option<u32>,

    /// Disable spoken TTS narration & character voice audio (retaining subtitle bar & holds).
    #[arg(long)]
    pub film_no_narration: bool,

    /// Offline TTS backend for narration & voiced speech bubbles (auto, piper, or espeak-ng).
    #[arg(long, value_name = "BACKEND", value_parser = parse_film_tts)]
    pub film_tts: Option<audio::FilmTtsBackend>,

    /// Explicit path to a Piper TTS executable (overrides SPACEWARS_PIPER_BIN).
    #[arg(long, value_name = "PATH")]
    pub film_piper_bin: Option<PathBuf>,

    /// Explicit path to a Piper `.onnx` voice model (overrides SPACEWARS_PIPER_MODEL).
    #[arg(long, value_name = "ONNX")]
    pub film_piper_model: Option<PathBuf>,

    /// Allow overwriting an existing file passed to --film-output.
    #[arg(long, requires = "film")]
    pub film_overwrite: bool,

    /// Save a playable `.partial.mp4` if a beat fails mid-filming.
    #[arg(long, requires = "film")]
    pub film_keep_partial: bool,

    /// Print structured FilmResult JSON to stdout instead of a human summary.
    #[arg(long, requires = "film")]
    pub film_json: bool,

    /// Validate a stage-play JSON cue sheet without rendering video.
    #[arg(
        long,
        value_name = "PLAY.JSON",
        conflicts_with_all = ["film", "film_schema", "stage_session", "stage_session_schema"]
    )]
    pub film_validate: Option<PathBuf>,

    /// Print the stage-play v1 JSON schema guide and reference example.
    #[arg(
        long,
        conflicts_with_all = ["film", "film_validate", "stage_session", "stage_session_schema"]
    )]
    pub film_schema: bool,

    /// Run an interactive headless freeze-think-step & time-travel stage session over JSON-lines stdio.
    #[arg(
        long,
        conflicts_with_all = ["film", "film_validate", "film_schema", "stage_session_schema"]
    )]
    pub stage_session: bool,

    /// Print the interactive `--stage-session` v1 JSON-lines protocol schema guide.
    #[arg(
        long,
        conflicts_with_all = ["film", "film_validate", "film_schema", "stage_session"]
    )]
    pub stage_session_schema: bool,
}

impl Options {
    pub(crate) fn is_active(&self) -> bool {
        self.film.is_some()
            || self.film_validate.is_some()
            || self.film_schema
            || self.stage_session
            || self.stage_session_schema
    }
}

fn parse_film_fps(raw: &str) -> Result<u32, String> {
    let fps: u32 = raw
        .trim()
        .parse()
        .map_err(|_| format!("invalid --film-fps {raw:?}; expected 15, 20, 30, or 60"))?;
    if STAGE_SUPPORTED_FPS.contains(&fps) {
        Ok(fps)
    } else {
        Err(format!(
            "unsupported --film-fps {fps}; choose from 15, 20, 30, or 60"
        ))
    }
}

fn parse_film_tts(raw: &str) -> Result<audio::FilmTtsBackend, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto" => Ok(audio::FilmTtsBackend::Auto),
        "piper" => Ok(audio::FilmTtsBackend::Piper),
        "espeak" | "espeak-ng" => Ok(audio::FilmTtsBackend::Espeak),
        other => Err(format!(
            "unsupported --film-tts {other:?}; choose from auto, piper, or espeak-ng"
        )),
    }
}

fn build_film_schema_json(options: &Options) -> serde_json::Value {
    let mut guide = StagePlayScript::schema_guide();
    let tts_cfg = audio::TtsConfig::from_env_and_args(
        options.film_tts.unwrap_or_default(),
        options.film_piper_bin.clone(),
        options.film_piper_model.clone(),
    );
    let avail = audio::discover_tts(&tts_cfg);
    let piper_voices: Vec<&str> = avail.piper_voices.iter().map(|m| m.name.as_str()).collect();
    if let Some(obj) = guide.as_object_mut() {
        obj.insert(
            "available_tts".into(),
            serde_json::json!({
                "default_backend": avail.default_backend,
                "piper_available": avail.piper_binary.is_some() && !piper_voices.is_empty(),
                "piper_voices": piper_voices,
                "espeak_prefix_example": "espeak:en-us+f3",
            }),
        );
    }
    guide
}

const STAGE_SESSION_SCHEMA_MAX_PIPER_VOICES: usize = 6;
const STAGE_SESSION_SCHEMA_MAX_BYTES: usize = 6800;

fn set_stage_session_schema_tts(
    guide: &mut serde_json::Value,
    default_backend: &str,
    piper_available: bool,
    shown_voices: &[&str],
    total_voices: usize,
) {
    let mut tts = serde_json::json!({
        "default_backend": default_backend,
        "piper_available": piper_available,
        "piper_voices": shown_voices,
        "espeak_prefix_example": "espeak:en-us+f3",
    });
    if total_voices > shown_voices.len() {
        tts["piper_voices_total"] = serde_json::json!(total_voices);
        tts["note"] = serde_json::json!("full voice list returned in start.available_tts");
    }
    if let Some(obj) = guide.as_object_mut() {
        obj.insert("available_tts".into(), tts);
    }
}

fn build_stage_session_schema_with_tts(
    default_backend: &str,
    piper_available: bool,
    piper_voices: &[&str],
) -> serde_json::Value {
    let mut guide = StageSessionRequest::schema_guide();
    let film_guide = StagePlayScript::schema_guide();
    if let Some(obj) = guide.as_object_mut() {
        for key in [
            "beats",
            "directives",
            "emotes",
            "director_targets",
            "valid_lease_statuses",
            "pacing_rules",
            "scenario_guides",
        ] {
            if let Some(value) = film_guide.get(key) {
                obj.insert(key.into(), value.clone());
            }
        }
    }

    let max_count = piper_voices
        .len()
        .min(STAGE_SESSION_SCHEMA_MAX_PIPER_VOICES);
    for count in (0..=max_count).rev() {
        set_stage_session_schema_tts(
            &mut guide,
            default_backend,
            piper_available,
            &piper_voices[..count],
            piper_voices.len(),
        );
        if serialize_stage_session_schema(&guide)
            .is_ok_and(|json| json.len() <= STAGE_SESSION_SCHEMA_MAX_BYTES)
        {
            break;
        }
    }
    guide
}

fn build_stage_session_schema_json(options: &Options) -> serde_json::Value {
    let tts_cfg = audio::TtsConfig::from_env_and_args(
        options.film_tts.unwrap_or_default(),
        options.film_piper_bin.clone(),
        options.film_piper_model.clone(),
    );
    let avail = audio::discover_tts(&tts_cfg);
    let piper_voices: Vec<&str> = avail.piper_voices.iter().map(|m| m.name.as_str()).collect();
    build_stage_session_schema_with_tts(
        avail.default_backend,
        avail.piper_binary.is_some() && !piper_voices.is_empty(),
        &piper_voices,
    )
}

fn serialize_stage_session_schema(guide: &serde_json::Value) -> Result<String, serde_json::Error> {
    serde_json::to_string(guide)
}

pub(crate) fn run(options: &Options) -> Result<(), Box<dyn std::error::Error>> {
    if options.film_schema {
        let guide = build_film_schema_json(options);
        println!("{}", serde_json::to_string_pretty(&guide)?);
        return Ok(());
    }

    if options.stage_session_schema {
        let guide = build_stage_session_schema_json(options);
        println!("{}", serialize_stage_session_schema(&guide)?);
        return Ok(());
    }

    if options.stage_session {
        let tts_cfg = audio::TtsConfig::from_env_and_args(
            options.film_tts.unwrap_or_default(),
            options.film_piper_bin.clone(),
            options.film_piper_model.clone(),
        );
        return session::run_stdio(tts_cfg, options.film_no_narration, options.film_dir.clone());
    }

    if let Some(path) = &options.film_validate {
        let script = load_script(path)?;
        println!(
            "OK: {} (scenario={}, {}x{} @ {}fps, {} beats, narrated={})",
            script.title,
            script.scenario,
            script.width,
            script.height,
            script.fps,
            script.beats.len(),
            script.narration.enabled
        );
        return Ok(());
    }

    let Some(script_path) = &options.film else {
        return Err("no film command specified".into());
    };

    match run_film_pipeline(script_path, options) {
        Ok(result) => {
            print_outcome(&result, options.film_json)?;
            Ok(())
        }
        Err(FilmPipelineError::Structured { result, summary }) => {
            print_outcome(&result, options.film_json)?;
            Err(summary.into())
        }
        Err(FilmPipelineError::Early(message)) => {
            if options.film_json {
                let envelope = serde_json::json!({
                    "schema_version": STAGE_PLAY_SCHEMA_VERSION,
                    "ok": false,
                    "error": message,
                });
                println!("{}", serde_json::to_string_pretty(&envelope)?);
            }
            Err(message.into())
        }
    }
}

enum FilmPipelineError {
    Structured { result: FilmResult, summary: String },
    Early(String),
}

fn run_film_pipeline(
    script_path: &PathBuf,
    options: &Options,
) -> Result<FilmResult, FilmPipelineError> {
    let mut script =
        load_script(script_path).map_err(|e| FilmPipelineError::Early(e.to_string()))?;
    if let Some(fps) = options.film_fps {
        script.fps = fps;
    }
    if options.film_no_narration {
        script.narration.enabled = false;
    }
    script
        .validate()
        .map_err(|e| FilmPipelineError::Early(e.to_string()))?;

    let env_dir = env::var_os(encode::FILM_DIR_ENV);
    let resolved = encode::resolve_output_path(
        options.film_output.as_deref(),
        options.film_dir.as_deref(),
        env_dir.as_deref(),
        &script.title,
        options.film_overwrite,
    )
    .map_err(FilmPipelineError::Early)?;

    let tts_cfg = audio::TtsConfig::from_env_and_args(
        options.film_tts.unwrap_or_default(),
        options.film_piper_bin.clone(),
        options.film_piper_model.clone(),
    );
    let mut narrator = if script.narration.enabled {
        audio::SystemNarrator::new(resolved.temp_dir.path(), tts_cfg)
            .map_err(FilmPipelineError::Early)?
    } else {
        audio::SystemNarrator::new(
            resolved.temp_dir.path(),
            audio::TtsConfig {
                backend: audio::FilmTtsBackend::Espeak,
                ..Default::default()
            },
        )
        .map_err(FilmPipelineError::Early)?
    };
    let encoder = encode::VideoEncoder::spawn(
        script.width,
        script.height,
        script.fps,
        resolved.temp_dir.path(),
    )
    .map_err(FilmPipelineError::Early)?;
    let mut sink = runner::SlintFilmSink::new(script.width, script.height, encoder)
        .map_err(FilmPipelineError::Early)?;

    let mut outcome = runner::run_stage_script(&script, &mut sink, &mut narrator)
        .map_err(FilmPipelineError::Early)?;
    let encoder = sink.take_encoder();

    if outcome.result.ok {
        let audio_wav = if outcome.timeline.has_audio() {
            let wav_path = resolved.temp_dir.path().join("narration-mix.wav");
            if let Err(error) =
                outcome
                    .timeline
                    .write_mixed_wav(&wav_path, outcome.result.total_frames, script.fps)
            {
                encoder.abort();
                return Err(stage_failure(outcome.result, "audio_mix", error));
            }
            Some(wav_path)
        } else {
            None
        };
        if let Err(error) = encoder.finish(
            audio_wav.as_deref(),
            &resolved.final_path,
            options.film_overwrite,
        ) {
            return Err(stage_failure(outcome.result, "encode", error));
        }
        outcome.result.output_path = Some(resolved.final_path.display().to_string());
        Ok(outcome.result)
    } else {
        let mut partial_warning: Option<String> = None;
        if options.film_keep_partial && encoder.frames_written() > 0 {
            match encode::allocate_partial_output_path(&resolved.final_path) {
                Ok(partial_path) => {
                    let partial_wav = if outcome.timeline.has_audio() {
                        let wav_path = resolved.temp_dir.path().join("narration-partial.wav");
                        outcome
                            .timeline
                            .write_mixed_wav(&wav_path, encoder.frames_written(), script.fps)
                            .ok()
                            .map(|_| wav_path)
                    } else {
                        None
                    };
                    // Partial outputs NEVER overwrite an existing file.
                    match encoder.finish(partial_wav.as_deref(), &partial_path, false) {
                        Ok(_) => {
                            outcome.result.partial_output_path =
                                Some(partial_path.display().to_string());
                        }
                        Err(error) => {
                            partial_warning = Some(format!("failed saving partial MP4: {error}"));
                        }
                    }
                }
                Err(error) => {
                    encoder.abort();
                    partial_warning = Some(error);
                }
            }
        } else {
            encoder.abort();
        }
        if let Some(warning) = partial_warning {
            if let Some(failure) = outcome.result.failure.as_mut() {
                failure.message = format!("{}; {warning}", failure.message);
            }
            if !options.film_json {
                eprintln!("Warning: {warning}");
            }
        }
        let summary = outcome.result.failure.as_ref().map_or_else(
            || "stage filming failed".to_owned(),
            |f| {
                format!(
                    "beat {} ({}) failed: {}",
                    f.beat_index, f.beat_type, f.message
                )
            },
        );
        Err(FilmPipelineError::Structured {
            result: outcome.result,
            summary,
        })
    }
}

fn stage_failure(mut result: FilmResult, stage: &str, message: String) -> FilmPipelineError {
    result.ok = false;
    result.failure = Some(FilmBeatFailure {
        beat_index: result.beats_completed,
        beat_type: stage.into(),
        label: None,
        message: message.clone(),
        tick: result.sim_ticks,
        elapsed_ms: (result.duration_seconds * 1000.0).round() as u64,
    });
    FilmPipelineError::Structured {
        result,
        summary: format!("{stage} failed: {message}"),
    }
}

fn load_script(path: &PathBuf) -> Result<StagePlayScript, Box<dyn std::error::Error>> {
    let raw = fs::read_to_string(path)
        .map_err(|error| format!("failed to read stage play {}: {error}", path.display()))?;
    let script = StagePlayScript::from_json(&raw)
        .map_err(|error| format!("invalid stage play {}: {error}", path.display()))?;
    Ok(script)
}

fn print_outcome(
    result: &spacewars_control::FilmResult,
    as_json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if as_json {
        println!("{}", result.to_pretty_json()?);
        return Ok(());
    }
    if result.ok {
        println!(
            "Filmed {:?} ({}, {}x{} @ {}fps, {:.2}s, {} frames, narrated={}) -> {}",
            result.title,
            result.scenario,
            result.width,
            result.height,
            result.fps,
            result.duration_seconds,
            result.total_frames,
            result.narrated,
            result.output_path.as_deref().unwrap_or("<none>"),
        );
    } else if let Some(failure) = &result.failure {
        eprintln!(
            "Film failed at beat {} ({}) tick {}: {}",
            failure.beat_index, failure.beat_type, failure.tick, failure.message
        );
        if let Some(partial) = &result.partial_output_path {
            eprintln!("Partial MP4 saved to {partial}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn film_schema_includes_available_tts_and_pacing_rules() {
        let opts = Options {
            film_tts: Some(audio::FilmTtsBackend::Espeak),
            ..Default::default()
        };
        let schema = build_film_schema_json(&opts);
        assert!(schema["pacing_rules"].is_array());
        let tts = &schema["available_tts"];
        assert_eq!(tts["default_backend"], "espeak-ng");
        assert!(tts["piper_available"].is_boolean());
        assert!(tts["piper_voices"].is_array());
        assert_eq!(tts["espeak_prefix_example"], "espeak:en-us+f3");
    }

    #[test]
    fn stage_session_schema_includes_targets_guides_and_stays_compact() {
        let opts = Options {
            film_tts: Some(audio::FilmTtsBackend::Espeak),
            ..Default::default()
        };
        let schema = build_stage_session_schema_json(&opts);
        for key in [
            "ops",
            "beats",
            "directives",
            "emotes",
            "director_targets",
            "valid_lease_statuses",
            "clock_config",
            "pacing_rules",
            "scenario_guides",
            "example_cues",
            "available_tts",
        ] {
            assert!(
                schema.get(key).is_some(),
                "stage session schema missing key {key:?}"
            );
        }
        let compact = serialize_stage_session_schema(&schema).unwrap();
        assert!(
            compact.len() <= 6800,
            "stage session CLI schema grew too large ({} bytes > 6800); keep under single-call LLM tool budget",
            compact.len()
        );

        // N2: Even with a large Piper voice inventory (12 voices), CLI output stays bounded <= 6800 B.
        let many_voices = [
            "en_GB-northern_english_male-medium",
            "en_US-lessac-medium",
            "en_US-ryan-high",
            "en_US-amy-medium",
            "en_GB-alba-medium",
            "en_GB-cori-high",
            "en_US-joe-medium",
            "en_US-kristin-medium",
            "en_US-ljspeech-high",
            "en_GB-aru-medium",
            "en_GB-jenny_dioco-medium",
            "en_US-arctic-medium",
        ];
        let bounded = build_stage_session_schema_with_tts("piper", true, &many_voices);
        assert_eq!(
            bounded["available_tts"]["piper_voices"]
                .as_array()
                .unwrap()
                .len(),
            6
        );
        assert_eq!(bounded["available_tts"]["piper_voices_total"], 12);
        let bounded_cli = serialize_stage_session_schema(&bounded).unwrap();
        assert!(
            bounded_cli.len() <= STAGE_SESSION_SCHEMA_MAX_BYTES,
            "bounded multi-voice stage session CLI schema grew too large ({} bytes > {STAGE_SESSION_SCHEMA_MAX_BYTES})",
            bounded_cli.len()
        );

        // N4: Even with maximum-length (64-char) Piper voice names, the
        // byte-budgeted voice preview keeps CLI output <= 6800 B.
        let long_names: Vec<String> = (0..9)
            .map(|i| format!("en_US-custom_voice_model_{i:02}_{}", "x".repeat(36)))
            .collect();
        assert!(long_names.iter().all(|name| name.len() == 64));
        let long_refs: Vec<&str> = long_names.iter().map(String::as_str).collect();
        let bounded_long = build_stage_session_schema_with_tts("piper", true, &long_refs);
        let bounded_long_cli = serialize_stage_session_schema(&bounded_long).unwrap();
        assert!(
            bounded_long_cli.len() <= STAGE_SESSION_SCHEMA_MAX_BYTES,
            "max-length-voice stage session CLI schema grew too large ({} bytes > {STAGE_SESSION_SCHEMA_MAX_BYTES})",
            bounded_long_cli.len()
        );
        let shown_long = bounded_long["available_tts"]["piper_voices"]
            .as_array()
            .unwrap()
            .len();
        assert!(shown_long < long_names.len());
        assert_eq!(bounded_long["available_tts"]["piper_voices_total"], 9);
        assert!(bounded_long["available_tts"]["note"].is_string());
    }
}
