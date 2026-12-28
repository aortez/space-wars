//! Safe output-path resolution (refusing Git checkouts), destination-filesystem
//! temp directory management, and atomic two-stage `ffmpeg` H.264/AAC encoding.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};

use chrono::Local;

pub(crate) const FILM_DIR_ENV: &str = "SPACEWARS_FILM_DIR";
const MAX_STDERR_BYTES: usize = 32 * 1024;
const MAX_SLUG_LEN: usize = 48;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Resolved MP4 output path alongside a RAII-guarded temporary working directory
/// created on the same filesystem so final renames are atomic.
pub(crate) struct ResolvedOutput {
    pub(crate) final_path: PathBuf,
    pub(crate) temp_dir: TempFilmDir,
}

pub(crate) struct TempFilmDir {
    path: PathBuf,
}

impl TempFilmDir {
    fn create_in(parent: &Path) -> Result<Self, String> {
        let pid = std::process::id();
        for _ in 0..32 {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".spacewars-film-tmp-{pid}-{seq}"));
            match fs::create_dir(&candidate) {
                Ok(()) => return Ok(Self { path: candidate }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "failed to create temp film directory in {}: {error}",
                        parent.display()
                    ));
                }
            }
        }
        Err(format!(
            "failed to allocate unique temp film directory in {}",
            parent.display()
        ))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFilmDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Resolves and validates the MP4 output path and allocates a same-filesystem
/// temp directory, strictly refusing any output path inside a Git repository
/// (following symlinks) and refusing to clobber existing files unless
/// `overwrite` is set.
pub(crate) fn resolve_output_path(
    explicit_output: Option<&Path>,
    explicit_dir: Option<&Path>,
    env_dir: Option<&OsStr>,
    title: &str,
    overwrite: bool,
) -> Result<ResolvedOutput, String> {
    let final_path = if let Some(output) = explicit_output {
        if output.as_os_str().is_empty() {
            return Err("--film-output path must not be empty".into());
        }
        if output.file_name().is_none() {
            return Err(format!(
                "--film-output {} must name a file, not a directory",
                output.display()
            ));
        }
        let abs = absolutize(output)?;
        ensure_outside_git_repo(&abs)?;
        if abs.exists() {
            if abs.is_dir() {
                return Err(format!(
                    "--film-output {} is an existing directory",
                    abs.display()
                ));
            }
            if !overwrite {
                return Err(format!(
                    "refusing to overwrite existing output {}; pass --film-overwrite to replace it",
                    abs.display()
                ));
            }
        }
        let parent = abs
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| format!("invalid output parent for {}", abs.display()))?;
        fs::create_dir_all(parent).map_err(|error| {
            format!(
                "failed to create output directory {}: {error}",
                parent.display()
            )
        })?;
        // Re-verify canonicalized parent after directory creation to defeat symlink escapes.
        let canonical_parent = fs::canonicalize(parent).map_err(|error| {
            format!(
                "failed to canonicalize output directory {}: {error}",
                parent.display()
            )
        })?;
        ensure_canonical_outside_git_repo(&canonical_parent)?;
        canonical_parent.join(abs.file_name().unwrap())
    } else {
        let base_dir = if let Some(dir) = explicit_dir {
            dir.to_path_buf()
        } else if let Some(raw) = env_dir.filter(|s| !s.is_empty()) {
            PathBuf::from(raw)
        } else {
            return Err(format!(
                "no film output destination provided; pass --film-output <MP4>, --film-dir <DIR>, or set {FILM_DIR_ENV}"
            ));
        };
        let abs_dir = absolutize(&base_dir)?;
        ensure_outside_git_repo(&abs_dir)?;
        fs::create_dir_all(&abs_dir).map_err(|error| {
            format!(
                "failed to create film output directory {}: {error}",
                abs_dir.display()
            )
        })?;
        let canonical_dir = fs::canonicalize(&abs_dir).map_err(|error| {
            format!(
                "failed to canonicalize film output directory {}: {error}",
                abs_dir.display()
            )
        })?;
        ensure_canonical_outside_git_repo(&canonical_dir)?;
        unique_mp4_in_dir(&canonical_dir, title)?
    };

    let parent = final_path
        .parent()
        .ok_or_else(|| format!("missing parent directory for {}", final_path.display()))?;
    let temp_dir = TempFilmDir::create_in(parent)?;
    Ok(ResolvedOutput {
        final_path,
        temp_dir,
    })
}

/// Derives a sibling `.partial.mp4` path alongside `final_path` when
/// `--film-keep-partial` is requested.
pub(crate) fn partial_output_path(final_path: &Path) -> PathBuf {
    let stem = final_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("stage-play");
    final_path.with_file_name(format!("{stem}.partial.mp4"))
}

fn absolutize(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        let cwd = std::env::current_dir()
            .map_err(|error| format!("failed to read current directory: {error}"))?;
        Ok(cwd.join(path))
    }
}

fn ensure_outside_git_repo(path: &Path) -> Result<(), String> {
    let mut probe = path;
    while !probe.exists() {
        let Some(parent) = probe.parent() else {
            break;
        };
        if parent.as_os_str().is_empty() {
            break;
        }
        probe = parent;
    }
    if probe.exists() {
        let canonical = fs::canonicalize(probe).map_err(|error| {
            format!(
                "failed to canonicalize ancestor {}: {error}",
                probe.display()
            )
        })?;
        ensure_canonical_outside_git_repo(&canonical)?;
    }
    Ok(())
}

fn ensure_canonical_outside_git_repo(canonical_dir: &Path) -> Result<(), String> {
    for ancestor in canonical_dir.ancestors() {
        if ancestor.join(".git").exists() {
            return Err(format!(
                "refusing to write film output inside Git repository {} (choose a directory outside Git, e.g. via --film-dir or {FILM_DIR_ENV})",
                ancestor.display()
            ));
        }
    }
    Ok(())
}

fn slugify_title(title: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= MAX_SLUG_LEN {
            break;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "stage-play".into()
    } else {
        trimmed.to_owned()
    }
}

fn unique_mp4_in_dir(dir: &Path, title: &str) -> Result<PathBuf, String> {
    let slug = slugify_title(title);
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let pid = std::process::id();
    let base = format!("{slug}-{stamp}-{pid}");
    let first = dir.join(format!("{base}.mp4"));
    if !first.exists() {
        return Ok(first);
    }
    for suffix in 2..=999u32 {
        let candidate = dir.join(format!("{base}-{suffix}.mp4"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(format!(
        "could not allocate unique MP4 filename in {}",
        dir.display()
    ))
}

/// Streaming Stage 1 raw RGB24 -> H.264 encoder with Stage 2 stream-copy AAC
/// audio muxing and atomic rename.
pub(crate) struct VideoEncoder {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    stderr_thread: Option<JoinHandle<String>>,
    temp_video_path: PathBuf,
    temp_muxed_path: PathBuf,
    expected_frame_bytes: usize,
    frames_written: u64,
}

impl VideoEncoder {
    pub(crate) fn spawn(
        width: u32,
        height: u32,
        fps: u32,
        temp_dir: &Path,
    ) -> Result<Self, String> {
        let expected_frame_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(3))
            .ok_or_else(|| format!("frame size overflow for {width}x{height}"))?;

        let temp_video_path = temp_dir.join("stage1-video.mp4");
        let temp_muxed_path = temp_dir.join("stage2-muxed.mp4");
        let size_arg = format!("{width}x{height}");
        let fps_arg = fps.to_string();

        let mut child = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-xerror",
                "-abort_on",
                "empty_output",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "-s",
                &size_arg,
                "-r",
                &fps_arg,
                "-i",
                "pipe:0",
                "-an",
                "-c:v",
                "libx264",
                "-preset",
                "medium",
                "-crf",
                "20",
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
            ])
            .arg(&temp_video_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                if error.kind() == io::ErrorKind::NotFound {
                    "ffmpeg not found on PATH; install ffmpeg to render MP4 stage plays".into()
                } else {
                    format!("failed to spawn ffmpeg: {error}")
                }
            })?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "ffmpeg stdin pipe unavailable".to_owned())?;
        let stderr_thread = child.stderr.take().map(spawn_bounded_stderr_reader);

        Ok(Self {
            child: Some(child),
            stdin: Some(stdin),
            stderr_thread,
            temp_video_path,
            temp_muxed_path,
            expected_frame_bytes,
            frames_written: 0,
        })
    }

    pub(crate) fn frames_written(&self) -> u64 {
        self.frames_written
    }

    pub(crate) fn write_frame(&mut self, rgb: &[u8]) -> Result<(), String> {
        if rgb.len() != self.expected_frame_bytes {
            return Err(format!(
                "RGB frame buffer size mismatch: got {} bytes, expected {} bytes",
                rgb.len(),
                self.expected_frame_bytes
            ));
        }
        let Some(stdin) = self.stdin.as_mut() else {
            return Err("ffmpeg stdin already closed".into());
        };
        if let Err(error) = stdin.write_all(rgb) {
            let stderr = self.finish_error_context();
            return Err(format!("ffmpeg frame write failed: {error}{stderr}"));
        }
        self.frames_written += 1;
        Ok(())
    }

    /// Gracefully closes ffmpeg stdin so the `moov` atom finalizes cleanly,
    /// optionally stream-copy muxes `audio_wav` into AAC, and atomically
    /// renames the finished MP4 to `final_path`.
    pub(crate) fn finish(
        mut self,
        audio_wav: Option<&Path>,
        final_path: &Path,
    ) -> Result<u64, String> {
        let frames = self.frames_written;
        if frames == 0 {
            self.abort();
            return Err("refusing to finalize 0-frame MP4 output".into());
        }

        // Flush and close stdin first so libx264 flushes buffered frames and
        // writes a complete moov atom.
        if let Some(mut stdin) = self.stdin.take() {
            let _ = stdin.flush();
            drop(stdin);
        }

        let Some(mut child) = self.child.take() else {
            return Err("ffmpeg process already terminated".into());
        };
        let status = child
            .wait()
            .map_err(|error| format!("failed waiting on ffmpeg Stage 1: {error}"))?;
        let stderr = self.take_stderr();
        if !status.success() {
            return Err(format!(
                "ffmpeg Stage 1 video encoding failed (exit {status}){}",
                format_stderr_suffix(&stderr)
            ));
        }

        let ready_mp4 = if let Some(wav_path) = audio_wav {
            mux_audio_stream_copy(&self.temp_video_path, wav_path, &self.temp_muxed_path)?;
            &self.temp_muxed_path
        } else {
            &self.temp_video_path
        };

        fs::rename(ready_mp4, final_path).map_err(|error| {
            format!(
                "failed atomically renaming {} to {}: {error}",
                ready_mp4.display(),
                final_path.display()
            )
        })?;
        Ok(frames)
    }

    /// Terminates Stage 1 ffmpeg without publishing any output file.
    pub(crate) fn abort(mut self) {
        self.abort_in_place();
    }

    fn abort_in_place(&mut self) {
        self.stdin.take();
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = self.take_stderr();
    }

    fn finish_error_context(&mut self) -> String {
        self.stdin.take();
        if let Some(mut child) = self.child.take() {
            let _ = child.wait();
        }
        let stderr = self.take_stderr();
        format_stderr_suffix(&stderr)
    }

    fn take_stderr(&mut self) -> String {
        self.stderr_thread
            .take()
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default()
    }
}

impl Drop for VideoEncoder {
    fn drop(&mut self) {
        self.abort_in_place();
    }
}

fn mux_audio_stream_copy(
    video_mp4: &Path,
    audio_wav: &Path,
    output_mp4: &Path,
) -> Result<(), String> {
    let mut child = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-xerror",
            "-abort_on",
            "empty_output",
            "-i",
        ])
        .arg(video_mp4)
        .arg("-i")
        .arg(audio_wav)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-movflags",
            "+faststart",
        ])
        .arg(output_mp4)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("failed spawning ffmpeg Stage 2 audio mux: {error}"))?;

    let stderr_thread = child.stderr.take().map(spawn_bounded_stderr_reader);
    let status = child
        .wait()
        .map_err(|error| format!("failed waiting on ffmpeg Stage 2 audio mux: {error}"))?;
    let stderr = stderr_thread
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    if !status.success() {
        return Err(format!(
            "ffmpeg Stage 2 audio mux failed (exit {status}){}",
            format_stderr_suffix(&stderr)
        ));
    }
    Ok(())
}

fn spawn_bounded_stderr_reader(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe
            .by_ref()
            .take(MAX_STDERR_BYTES as u64)
            .read_to_end(&mut buf);
        // Drain any remaining bytes past our cap so ffmpeg never blocks on a full pipe.
        let _ = io::copy(&mut pipe, &mut io::sink());
        String::from_utf8_lossy(&buf).trim().to_owned()
    })
}

fn format_stderr_suffix(stderr: &str) -> String {
    if stderr.is_empty() {
        String::new()
    } else {
        format!(": {stderr}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_output_inside_git_repo_even_via_symlink() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("fake-repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        let sub = repo.join("docs");
        fs::create_dir_all(&sub).unwrap();

        let direct = sub.join("out.mp4");
        let err = resolve_output_path(Some(&direct), None, None, "Test", false)
            .err()
            .expect("must refuse path inside git repo");
        assert!(err.contains("Git repository"), "unexpected error: {err}");

        #[cfg(unix)]
        {
            let link = root.path().join("sneaky-link");
            std::os::unix::fs::symlink(&sub, &link).unwrap();
            let via_link = link.join("out.mp4");
            let err = resolve_output_path(Some(&via_link), None, None, "Test", false)
                .err()
                .expect("must refuse symlink pointing into git repo");
            assert!(err.contains("Git repository"), "unexpected error: {err}");
        }
    }

    #[test]
    fn refuses_overwrite_unless_flag_is_set_and_cleans_temp_dir() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("play.mp4");
        fs::write(&target, b"existing").unwrap();

        assert!(resolve_output_path(Some(&target), None, None, "Play", false).is_err());

        let temp_path = {
            let resolved = resolve_output_path(Some(&target), None, None, "Play", true).unwrap();
            assert_eq!(resolved.final_path, fs::canonicalize(&target).unwrap());
            assert!(resolved.temp_dir.path().is_dir());
            resolved.temp_dir.path().to_path_buf()
        };
        assert!(!temp_path.exists(), "TempFilmDir must clean up on drop");
    }

    #[test]
    fn resolves_unique_path_from_dir_or_env_and_requires_destination() {
        let err = resolve_output_path(None, None, None, "Play", false)
            .err()
            .expect("must require explicit destination or env var");
        assert!(err.contains(FILM_DIR_ENV));

        let root = tempfile::tempdir().unwrap();
        let resolved = resolve_output_path(
            None,
            None,
            Some(root.path().as_os_str()),
            "Midnight on the Clock!",
            false,
        )
        .unwrap();
        let name = resolved.final_path.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with("midnight-on-the-clock-"), "got {name}");
        assert!(name.ends_with(".mp4"), "got {name}");
    }

    #[test]
    fn partial_path_adds_partial_suffix() {
        assert_eq!(
            partial_output_path(Path::new("/tmp/show.mp4")),
            PathBuf::from("/tmp/show.partial.mp4")
        );
    }
}
