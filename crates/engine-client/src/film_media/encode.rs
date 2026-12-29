//! Safe output-path resolution (refusing Git checkouts), destination-filesystem
//! temp directory management, and atomic two-stage `ffmpeg` H.264/AAC encoding.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};

use chrono::Local;

pub const FILM_DIR_ENV: &str = "SPACEWARS_FILM_DIR";
const MAX_STDERR_BYTES: usize = 32 * 1024;
const MAX_SLUG_LEN: usize = 48;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Resolved MP4 output path alongside a RAII-guarded temporary working directory
/// created on the same filesystem so final renames are atomic.
pub struct ResolvedOutput {
    pub final_path: PathBuf,
    pub temp_dir: TempFilmDir,
}

pub struct TempFilmDir {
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

    pub fn create_private_session_dir() -> Result<Self, String> {
        let base = std::env::temp_dir();
        let canonical_base = fs::canonicalize(&base).map_err(|error| {
            format!(
                "failed to canonicalize temporary directory {}: {error}",
                base.display()
            )
        })?;
        ensure_canonical_outside_git_repo(&canonical_base)?;
        let pid = std::process::id();
        for _ in 0..32 {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = canonical_base.join(format!("spacewars-stage-session-{pid}-{seq}"));
            let res = {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    fs::DirBuilder::new().mode(0o700).create(&candidate)
                }
                #[cfg(not(unix))]
                {
                    fs::create_dir(&candidate)
                }
            };
            match res {
                Ok(()) => return Ok(Self { path: candidate }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "failed to create private stage session dir in {}: {error}",
                        canonical_base.display()
                    ));
                }
            }
        }
        Err(format!(
            "failed to allocate unique private stage session dir in {}",
            canonical_base.display()
        ))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Rejects any destination path that lies inside `forbidden_root` (e.g. saving
/// a permanent MP4 or exported script inside a session's ephemeral temp dir).
pub fn ensure_outside_dir(
    destination: &Path,
    forbidden_root: &Path,
    label: &str,
) -> Result<(), String> {
    let canonical_root =
        fs::canonicalize(forbidden_root).unwrap_or_else(|_| forbidden_root.to_path_buf());
    let candidate = if let Some(parent) = destination.parent() {
        let canonical_parent = fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
        match destination.file_name() {
            Some(name) => canonical_parent.join(name),
            None => canonical_parent,
        }
    } else {
        destination.to_path_buf()
    };
    if candidate.starts_with(&canonical_root) {
        return Err(format!(
            "refusing to write permanent {label} {} inside ephemeral session temp directory {} (it would be deleted on close)",
            destination.display(),
            canonical_root.display()
        ));
    }
    Ok(())
}

/// Re-verifies that `dir` is still outside any Git repository and atomically
/// creates a unique, non-symlink PNG file via `create_new(true)` so snapshots
/// can never follow pre-existing symlinks or overwrite earlier sessions' PNGs.
pub fn create_exclusive_png_in_dir(
    dir: &Path,
    sim_tick: u64,
) -> Result<(PathBuf, fs::File), String> {
    let canonical_dir = fs::canonicalize(dir).map_err(|error| {
        format!(
            "failed to canonicalize snapshot directory {}: {error}",
            dir.display()
        )
    })?;
    ensure_canonical_outside_git_repo(&canonical_dir)?;
    let pid = std::process::id();
    for _ in 0..64 {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = canonical_dir.join(format!("snap-{pid}-{seq:04}-t{sim_tick:06}.png"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!(
                    "failed creating snapshot PNG {}: {error}",
                    candidate.display()
                ));
            }
        }
    }
    Err(format!(
        "failed allocating unique snapshot PNG filename in {}",
        canonical_dir.display()
    ))
}

/// Atomically writes `bytes` to `destination` via a same-filesystem sibling
/// staging file, re-verifying Git-repo exclusion and refusing to follow
/// symlinks or overwrite existing destinations when `overwrite` is `false`.
pub fn write_file_atomic_outside_git(
    destination: &Path,
    bytes: &[u8],
    overwrite: bool,
) -> Result<(), String> {
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| format!("invalid destination parent for {}", destination.display()))?;
    let canonical_parent = fs::canonicalize(parent).map_err(|error| {
        format!(
            "failed to canonicalize destination directory {}: {error}",
            parent.display()
        )
    })?;
    ensure_canonical_outside_git_repo(&canonical_parent)?;
    let file_name = destination
        .file_name()
        .ok_or_else(|| format!("destination {} must name a file", destination.display()))?;
    let final_path = canonical_parent.join(file_name);

    let pid = std::process::id();
    let mut staged_path = None;
    for _ in 0..64 {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = canonical_parent.join(format!(".spacewars-stage-tmp-{pid}-{seq}.json"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                    let _ = fs::remove_file(&candidate);
                    return Err(format!(
                        "failed writing staged file {}: {error}",
                        candidate.display()
                    ));
                }
                staged_path = Some(candidate);
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!(
                    "failed creating staged file in {}: {error}",
                    canonical_parent.display()
                ));
            }
        }
    }
    let Some(staged) = staged_path else {
        return Err(format!(
            "failed allocating unique staging filename in {}",
            canonical_parent.display()
        ));
    };

    let publish_res = publish_mp4(&staged, &final_path, overwrite);
    if publish_res.is_err() {
        let _ = fs::remove_file(&staged);
    }
    publish_res
}

/// Validates and creates a directory strictly outside any Git repository (e.g.
/// for interactive stage-session PNG snapshots).
pub fn resolve_outside_git_dir(dir: &Path, label: &str) -> Result<PathBuf, String> {
    if dir.as_os_str().is_empty() {
        return Err(format!("{label} directory must not be empty"));
    }
    let abs = absolutize(dir)?;
    let normalized = validate_path_before_mkdir(&abs)?;
    fs::create_dir_all(&normalized).map_err(|error| {
        format!(
            "failed to create {label} directory {}: {error}",
            normalized.display()
        )
    })?;
    let canonical = fs::canonicalize(&normalized).map_err(|error| {
        format!(
            "failed to canonicalize {label} directory {}: {error}",
            normalized.display()
        )
    })?;
    ensure_canonical_outside_git_repo(&canonical)?;
    Ok(canonical)
}

/// Validates a file destination strictly outside any Git repository (e.g. for
/// saving an exported stage-play script JSON), refusing to clobber existing
/// files unless `overwrite` is set.
pub fn resolve_outside_git_file(
    path: &Path,
    label: &str,
    overwrite: bool,
) -> Result<PathBuf, String> {
    validate_file_path_syntax(path, label)?;
    let abs = absolutize(path)?;
    let normalized = validate_path_before_mkdir(&abs)?;
    let file_name = normalized
        .file_name()
        .ok_or_else(|| format!("{label} {} must name a file", path.display()))?;
    let parent = normalized
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| format!("invalid parent for {label} {}", normalized.display()))?;
    fs::create_dir_all(parent).map_err(|error| {
        format!(
            "failed to create parent directory {}: {error}",
            parent.display()
        )
    })?;
    let canonical_parent = fs::canonicalize(parent).map_err(|error| {
        format!(
            "failed to canonicalize parent directory {}: {error}",
            parent.display()
        )
    })?;
    ensure_canonical_outside_git_repo(&canonical_parent)?;
    let candidate = canonical_parent.join(file_name);
    check_destination_clobber(&candidate, overwrite)?;
    Ok(candidate)
}

impl Drop for TempFilmDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Resolves and validates the MP4 output path and allocates a same-filesystem
/// temp directory, strictly refusing any output path inside a Git repository
/// (following symlinks, without creating directories inside rejected repos)
/// and refusing to clobber existing files or dangling symlinks unless
/// `overwrite` is set.
pub fn resolve_output_path(
    explicit_output: Option<&Path>,
    explicit_dir: Option<&Path>,
    env_dir: Option<&OsStr>,
    title: &str,
    overwrite: bool,
) -> Result<ResolvedOutput, String> {
    let final_path = if let Some(output) = explicit_output {
        validate_file_path_syntax(output, "--film-output")?;
        let abs = absolutize(output)?;
        let normalized = validate_path_before_mkdir(&abs)?;
        let file_name = normalized
            .file_name()
            .ok_or_else(|| format!("--film-output {} must name a file", output.display()))?;
        let parent = normalized
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| format!("invalid output parent for {}", normalized.display()))?;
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
        let candidate = canonical_parent.join(file_name);
        check_destination_clobber(&candidate, overwrite)?;
        candidate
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
        if base_dir.as_os_str().is_empty() {
            return Err("film output directory must not be empty".into());
        }
        let abs_dir = absolutize(&base_dir)?;
        let normalized_dir = validate_path_before_mkdir(&abs_dir)?;
        fs::create_dir_all(&normalized_dir).map_err(|error| {
            format!(
                "failed to create film output directory {}: {error}",
                normalized_dir.display()
            )
        })?;
        let canonical_dir = fs::canonicalize(&normalized_dir).map_err(|error| {
            format!(
                "failed to canonicalize film output directory {}: {error}",
                normalized_dir.display()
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

/// Allocates a non-colliding sibling `.partial.mp4` path alongside `final_path`
/// when `--film-keep-partial` is requested, never reusing an existing file or
/// dangling symlink.
pub fn allocate_partial_output_path(final_path: &Path) -> Result<PathBuf, String> {
    let stem = final_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("stage-play");
    let first = final_path.with_file_name(format!("{stem}.partial.mp4"));
    if fs::symlink_metadata(&first).is_err() {
        return Ok(first);
    }
    for suffix in 2..=999u32 {
        let candidate = final_path.with_file_name(format!("{stem}.partial-{suffix}.mp4"));
        if fs::symlink_metadata(&candidate).is_err() {
            return Ok(candidate);
        }
    }
    Err(format!(
        "could not allocate unique partial MP4 filename next to {}",
        final_path.display()
    ))
}

fn validate_file_path_syntax(path: &Path, flag: &str) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err(format!("{flag} path must not be empty"));
    }
    let raw = path.to_string_lossy();
    if raw.ends_with('/') || raw.ends_with(std::path::MAIN_SEPARATOR) {
        return Err(format!(
            "{flag} {} must name a file, not a directory (trailing path separator)",
            path.display()
        ));
    }
    match path.components().next_back() {
        Some(Component::Normal(_)) => Ok(()),
        _ => Err(format!(
            "{flag} {} must end with an ordinary filename",
            path.display()
        )),
    }
}

fn check_destination_clobber(path: &Path, overwrite: bool) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.is_dir() {
                return Err(format!(
                    "--film-output {} is an existing directory",
                    path.display()
                ));
            }
            if !overwrite {
                let kind = if meta.file_type().is_symlink() {
                    "existing symlink"
                } else {
                    "existing file"
                };
                return Err(format!(
                    "refusing to overwrite {kind} {}; pass --film-overwrite to replace it",
                    path.display()
                ));
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "failed inspecting output destination {}: {error}",
            path.display()
        )),
    }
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

/// Validates and lexically resolves an absolute path BEFORE creating any
/// directories: resolves existing prefixes via `canonicalize`, rejects
/// unresolved `..` traversal past non-existent segments (so `missing/../repo/new`
/// can never create directories inside a Git checkout), and verifies no existing
/// ancestor is inside a Git repository.
fn validate_path_before_mkdir(abs: &Path) -> Result<PathBuf, String> {
    let mut resolved = PathBuf::new();
    let mut missing_seen = false;

    for comp in abs.components() {
        match comp {
            Component::Prefix(prefix) => resolved.push(prefix.as_os_str()),
            Component::RootDir => resolved.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if missing_seen {
                    return Err(format!(
                        "refusing unresolved '..' component in path {}; supply a clean output path",
                        abs.display()
                    ));
                }
                if !resolved.pop() {
                    return Err(format!(
                        "invalid parent traversal in path {}",
                        abs.display()
                    ));
                }
                if fs::symlink_metadata(&resolved).is_ok() {
                    let canonical = fs::canonicalize(&resolved).map_err(|error| {
                        format!(
                            "failed to canonicalize ancestor {}: {error}",
                            resolved.display()
                        )
                    })?;
                    ensure_canonical_outside_git_repo(&canonical)?;
                    resolved = canonical;
                }
            }
            Component::Normal(part) => {
                resolved.push(part);
                if !missing_seen {
                    match fs::symlink_metadata(&resolved) {
                        Ok(meta) => {
                            if meta.file_type().is_symlink() {
                                // Follow existing symlinks when resolvable; dangling leaf symlinks
                                // stay intact so check_destination_clobber can reject them explicitly.
                                if let Ok(canonical) = fs::canonicalize(&resolved) {
                                    ensure_canonical_outside_git_repo(&canonical)?;
                                    resolved = canonical;
                                } else {
                                    missing_seen = true;
                                }
                            } else {
                                let canonical = fs::canonicalize(&resolved).map_err(|error| {
                                    format!(
                                        "failed to canonicalize ancestor {}: {error}",
                                        resolved.display()
                                    )
                                })?;
                                ensure_canonical_outside_git_repo(&canonical)?;
                                resolved = canonical;
                            }
                        }
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {
                            missing_seen = true;
                        }
                        Err(error) => {
                            return Err(format!(
                                "failed inspecting path component {}: {error}",
                                resolved.display()
                            ));
                        }
                    }
                }
            }
        }
    }

    // Also guard any existing prefix of the final resolved path.
    let mut probe = resolved.as_path();
    while fs::symlink_metadata(probe).is_err() {
        let Some(parent) = probe.parent() else {
            break;
        };
        if parent.as_os_str().is_empty() {
            break;
        }
        probe = parent;
    }
    if let Ok(canonical) = fs::canonicalize(probe) {
        ensure_canonical_outside_git_repo(&canonical)?;
    }
    Ok(resolved)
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

/// Atomically publishes a finished temporary MP4 to `final_path`.
/// When `overwrite` is `false`, uses POSIX no-replace semantics (`hard_link`
/// on the same filesystem, falling back to `create_new` on filesystems without
/// hard-link support) so concurrent writers or dangling symlinks are never
/// silently replaced.
fn publish_mp4(src: &Path, final_path: &Path, overwrite: bool) -> Result<(), String> {
    if overwrite {
        fs::rename(src, final_path).map_err(|error| {
            format!(
                "failed atomically renaming {} to {}: {error}",
                src.display(),
                final_path.display()
            )
        })
    } else {
        match fs::hard_link(src, final_path) {
            Ok(()) => {
                let _ = fs::remove_file(src);
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(format!(
                "refusing to overwrite existing destination {} (appeared concurrently); pass --film-overwrite to replace it",
                final_path.display()
            )),
            Err(error) if error.kind() == io::ErrorKind::Unsupported => {
                let mut reader = fs::File::open(src)
                    .map_err(|err| format!("failed opening staged MP4 {}: {err}", src.display()))?;
                let mut writer = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(final_path)
                    .map_err(|err| {
                        format!(
                            "failed creating destination MP4 {}: {err}",
                            final_path.display()
                        )
                    })?;
                io::copy(&mut reader, &mut writer).map_err(|err| {
                    let _ = fs::remove_file(final_path);
                    format!(
                        "failed copying staged MP4 to {}: {err}",
                        final_path.display()
                    )
                })?;
                let _ = fs::remove_file(src);
                Ok(())
            }
            Err(error) => Err(format!(
                "failed atomically publishing {} to {}: {error}",
                src.display(),
                final_path.display()
            )),
        }
    }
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
pub struct VideoEncoder {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    stderr_thread: Option<JoinHandle<String>>,
    temp_video_path: PathBuf,
    temp_muxed_path: PathBuf,
    expected_frame_bytes: usize,
    frames_written: u64,
}

impl VideoEncoder {
    pub fn spawn(width: u32, height: u32, fps: u32, temp_dir: &Path) -> Result<Self, String> {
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

    pub fn frames_written(&self) -> u64 {
        self.frames_written
    }

    pub fn write_frame(&mut self, rgb: &[u8]) -> Result<(), String> {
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
    pub fn finish(
        mut self,
        audio_wav: Option<&Path>,
        final_path: &Path,
        overwrite: bool,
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

        publish_mp4(ready_mp4, final_path, overwrite)?;
        Ok(frames)
    }

    /// Terminates Stage 1 ffmpeg without publishing any output file.
    pub fn abort(mut self) {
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
    fn partial_path_allocates_unique_name_and_never_clobbers_existing() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("show.mp4");
        let p1 = allocate_partial_output_path(&target).unwrap();
        assert_eq!(p1, root.path().join("show.partial.mp4"));
        fs::write(&p1, b"keep-me").unwrap();
        let p2 = allocate_partial_output_path(&target).unwrap();
        assert_eq!(p2, root.path().join("show.partial-2.mp4"));
        assert_eq!(fs::read(&p1).unwrap(), b"keep-me");
    }

    #[test]
    fn rejects_trailing_slash_dangling_symlink_concurrent_race_and_parent_traversal() {
        let root = tempfile::tempdir().unwrap();
        let existing = root.path().join("existing.mp4");
        fs::write(&existing, b"prior").unwrap();

        // Trailing slash on existing filename must be rejected without touching the file.
        let trailing = PathBuf::from(format!("{}/", existing.display()));
        assert!(resolve_output_path(Some(&trailing), None, None, "Test", false).is_err());
        assert_eq!(fs::read(&existing).unwrap(), b"prior");

        // Dot suffix must be rejected.
        let dot = existing.join(".");
        assert!(resolve_output_path(Some(&dot), None, None, "Test", false).is_err());

        // Dangling symlink must be rejected when overwrite is false.
        #[cfg(unix)]
        {
            let dangling = root.path().join("dangling.mp4");
            std::os::unix::fs::symlink("does_not_exist", &dangling).unwrap();
            assert!(resolve_output_path(Some(&dangling), None, None, "Test", false).is_err());
            assert!(fs::symlink_metadata(&dangling).is_ok());
        }

        // Concurrent writer race: publish_mp4(..., false) refuses to replace destination.
        let src = root.path().join("staged.mp4");
        let dst = root.path().join("race.mp4");
        fs::write(&src, b"new-video").unwrap();
        fs::write(&dst, b"concurrent-winner").unwrap();
        assert!(publish_mp4(&src, &dst, false).is_err());
        assert_eq!(fs::read(&dst).unwrap(), b"concurrent-winner");

        // N7: unresolved `missing/../fake-repo/newdir/file.mp4` must NOT create `fake-repo/newdir`.
        let repo = root.path().join("fake-repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        let sneaky = root
            .path()
            .join("missing")
            .join("..")
            .join("fake-repo")
            .join("newdir")
            .join("out.mp4");
        assert!(resolve_output_path(Some(&sneaky), None, None, "Test", false).is_err());
        assert!(
            !repo.join("newdir").exists(),
            "rejected traversal path must never create directories inside a Git checkout"
        );

        // Snapshot directory & exported script file guards also refuse Git checkouts.
        let snap_in_repo = repo.join("snaps");
        assert!(resolve_outside_git_dir(&snap_in_repo, "snapshot_dir").is_err());
        assert!(!snap_in_repo.exists());
        let script_in_repo = repo.join("exported.play.json");
        assert!(resolve_outside_git_file(&script_in_repo, "save_script", false).is_err());
        let ok_snap = root.path().join("ok-snaps");
        let resolved_snap = resolve_outside_git_dir(&ok_snap, "snapshot_dir").unwrap();
        let (p1, _f1) = create_exclusive_png_in_dir(&resolved_snap, 0).unwrap();
        let (p2, _f2) = create_exclusive_png_in_dir(&resolved_snap, 0).unwrap();
        assert_ne!(p1, p2, "consecutive snapshots must never collide");
        // Snapshot directory acquiring a `.git` marker post-startup must be rejected.
        fs::create_dir_all(resolved_snap.join(".git")).unwrap();
        assert!(create_exclusive_png_in_dir(&resolved_snap, 1).is_err());

        // Atomic script write with overwrite=true replaces symlink instead of following into Git repo.
        #[cfg(unix)]
        {
            let target_inside_repo = repo.join("escaped.json");
            let link = root.path().join("dangling-script.json");
            std::os::unix::fs::symlink(&target_inside_repo, &link).unwrap();
            write_file_atomic_outside_git(&link, b"{\"ok\":true}", true).unwrap();
            assert!(
                !target_inside_repo.exists(),
                "atomic publish must replace symlink rather than following it into a Git repo"
            );
            assert_eq!(fs::read(&link).unwrap(), b"{\"ok\":true}");
        }

        // Permanent outputs inside an ephemeral session directory must be refused.
        let session_tmp = root.path().join("ephemeral-session");
        fs::create_dir_all(&session_tmp).unwrap();
        assert!(ensure_outside_dir(&session_tmp.join("out.mp4"), &session_tmp, "MP4").is_err());
        assert!(ensure_outside_dir(&root.path().join("out.mp4"), &session_tmp, "MP4").is_ok());

        let ok_script = root.path().join("ok.play.json");
        assert!(resolve_outside_git_file(&ok_script, "save_script", false).is_ok());
    }
}
