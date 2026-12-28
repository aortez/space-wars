//! Native headless stage-play filming (`engine-client --film`).
//!
//! Steps any supported Spacewars scenario deterministically at 60 Hz in-process
//! without Xvfb or desktop display servers, composites full-window title cards
//! and bottom narrator subtitles through Slint's `MinimalSoftwareWindow`, mixes
//! `espeak-ng` narration audio on an exact-duration 22,050 Hz PCM16 timeline,
//! and writes an atomic H.264/AAC MP4 outside Git repositories.

use std::env;
use std::fs;
use std::path::PathBuf;

use clap::Args;
use spacewars_control::{STAGE_SUPPORTED_FPS, StagePlayScript};

mod audio;
mod encode;
mod runner;

#[derive(Args, Debug, Clone, Default)]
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
    #[arg(long, value_name = "DIR", requires = "film")]
    pub film_dir: Option<PathBuf>,

    /// Override the script's export framerate (15, 20, 30, or 60).
    #[arg(long, value_name = "FPS", requires = "film", value_parser = parse_film_fps)]
    pub film_fps: Option<u32>,

    /// Disable spoken espeak-ng narration (retaining subtitle bar & readable holds).
    #[arg(long, requires = "film")]
    pub film_no_narration: bool,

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
        conflicts_with_all = ["film", "film_schema"]
    )]
    pub film_validate: Option<PathBuf>,

    /// Print the stage-play v1 JSON schema guide and reference example.
    #[arg(long, conflicts_with_all = ["film", "film_validate"])]
    pub film_schema: bool,
}

impl Options {
    pub(crate) fn is_active(&self) -> bool {
        self.film.is_some() || self.film_validate.is_some() || self.film_schema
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

pub(crate) fn run(options: &Options) -> Result<(), Box<dyn std::error::Error>> {
    if options.film_schema {
        let guide = StagePlayScript::schema_guide();
        println!("{}", serde_json::to_string_pretty(&guide)?);
        return Ok(());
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

    let mut script = load_script(script_path)?;
    if let Some(fps) = options.film_fps {
        script.fps = fps;
    }
    if options.film_no_narration {
        script.narration.enabled = false;
    }
    script.validate()?;

    let env_dir = env::var_os(encode::FILM_DIR_ENV);
    let resolved = encode::resolve_output_path(
        options.film_output.as_deref(),
        options.film_dir.as_deref(),
        env_dir.as_deref(),
        &script.title,
        options.film_overwrite,
    )?;

    let encoder = encode::VideoEncoder::spawn(
        script.width,
        script.height,
        script.fps,
        resolved.temp_dir.path(),
    )?;
    let mut sink = runner::SlintFilmSink::new(script.width, script.height, encoder)?;
    let mut narrator = audio::EspeakNarrator::new(resolved.temp_dir.path());

    let mut outcome = runner::run_stage_script(&script, &mut sink, &mut narrator)?;
    let encoder = sink.take_encoder();

    if outcome.result.ok {
        let audio_wav = if outcome.timeline.has_audio() {
            let wav_path = resolved.temp_dir.path().join("narration-mix.wav");
            outcome
                .timeline
                .write_mixed_wav(&wav_path, outcome.result.total_frames, script.fps)?;
            Some(wav_path)
        } else {
            None
        };
        encoder.finish(audio_wav.as_deref(), &resolved.final_path)?;
        outcome.result.output_path = Some(resolved.final_path.display().to_string());
        print_outcome(&outcome.result, options.film_json)?;
        Ok(())
    } else {
        if options.film_keep_partial && encoder.frames_written() > 0 {
            let partial_path = encode::partial_output_path(&resolved.final_path);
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
            if encoder
                .finish(partial_wav.as_deref(), &partial_path)
                .is_ok()
            {
                outcome.result.partial_output_path = Some(partial_path.display().to_string());
            }
        } else {
            encoder.abort();
        }
        print_outcome(&outcome.result, options.film_json)?;
        let summary = outcome.result.failure.as_ref().map_or_else(
            || "stage filming failed".to_owned(),
            |f| {
                format!(
                    "beat {} ({}) failed: {}",
                    f.beat_index, f.beat_type, f.message
                )
            },
        );
        Err(summary.into())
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
