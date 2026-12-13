//! The file that keeps the one human game, and the thread that writes it.

#[cfg(test)]
mod tests;

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use crate::{Checkpoint, GameId, MAX_BYTES, Unreadable};

/// The name of the slot's file in the directory it is opened in.
pub const FILE_NAME: &str = "chess-game.json";

/// What the slot holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// There is no file, so no game.
    Empty,
    /// A game, which may have finished. It owns the slot.
    Kept(Checkpoint),
    /// The file could not be read, or its document was refused, for this
    /// reason.
    Unreadable(String),
}

/// How the writing stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The game and the number of actions of the newest checkpoint on disk.
    pub saved: Option<(GameId, u32)>,
    /// Whether a checkpoint taken is still to reach the disk.
    pub pending: bool,
    /// Why the last write failed, until a write succeeds.
    pub error: Option<String>,
    /// Where an unreadable file was copied before a new game replaced it.
    pub set_aside: Option<PathBuf>,
}

/// Why a checkpoint was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Another game owns the slot, or none does.
    NotOwner,
    /// A newer checkpoint of the game has been taken already.
    Older,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotOwner => "the game does not own the slot",
            Self::Older => "a newer checkpoint of the game has been taken already",
        })
    }
}

impl std::error::Error for Refused {}

/// The one file that keeps a human game, and its writer.
///
/// [`Slot::open`] reads the file and starts the writer on a thread of its
/// own. The game that the file holds owns the slot until [`Slot::begin`]
/// gives it to a new game. Only the owner's checkpoints are taken, each at
/// least as new as the last, so a late checkpoint from a game that has since
/// been replaced never reaches the file. Checkpoints that arrive while a
/// write is under way wait as one: only the newest of them is written next.
///
/// Each write goes to a file of its own beside the slot's, reaches the disk,
/// and only then takes the slot's name. So whenever the writing stops, the
/// file holds a whole checkpoint, the old one or the new. [`Status::saved`]
/// names a checkpoint only once it is on disk. A failed write leaves the last
/// good checkpoint in place, and waits for [`Slot::retry`] or a newer
/// checkpoint to try again.
///
/// A file that cannot be read is left as it is. Only a new game replaces it,
/// and the writer first copies it to a name of its own beside the slot's, so
/// that it can still be recovered.
pub struct Slot {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    /// Woken whenever the state changes.
    changed: Condvar,
}

struct State {
    /// The newest checkpoint taken, or what the file held when the slot was
    /// opened.
    kept: Found,
    /// Whether the kept checkpoint is still to be written.
    queued: bool,
    /// Whether the last write of the kept checkpoint failed, so that the
    /// writer waits for a retry or a newer checkpoint.
    stalled: bool,
    /// Whether the file is to be copied aside before it is replaced.
    unreadable: bool,
    closing: bool,
    status: Status,
}

impl State {
    fn take(&mut self, checkpoint: Checkpoint) {
        self.kept = Found::Kept(checkpoint);
        self.queued = true;
        self.stalled = false;
        self.status.pending = true;
    }

    /// The checkpoint for the writer to write next, if there is one.
    fn work(&self) -> Option<&Checkpoint> {
        match &self.kept {
            Found::Kept(checkpoint) if self.queued && !self.stalled => Some(checkpoint),
            _ => None,
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}

/// What the writer does to the files. Tests stand in for it.
pub(crate) trait Disk: Send {
    /// Replaces the file at `path` with `bytes`, all at once.
    fn replace(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    /// Copies the file at `path` to a new name beside it, and says which.
    fn set_aside(&mut self, path: &Path) -> io::Result<PathBuf>;
}

impl Slot {
    /// Reads the slot's file in `directory`, which need not exist yet, and
    /// starts the writer.
    pub fn open(directory: &Path) -> io::Result<(Self, Found)> {
        Self::open_with(directory, Box::new(Files))
    }

    pub(crate) fn open_with(directory: &Path, disk: Box<dyn Disk>) -> io::Result<(Self, Found)> {
        let path = directory.join(FILE_NAME);
        let found = read(&path);
        let saved = match &found {
            Found::Kept(checkpoint) => Some((checkpoint.id(), checkpoint.actions())),
            _ => None,
        };
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                kept: found.clone(),
                queued: false,
                stalled: false,
                unreadable: matches!(found, Found::Unreadable(_)),
                closing: false,
                status: Status {
                    saved,
                    ..Status::default()
                },
            }),
            changed: Condvar::new(),
        });
        let writer = Arc::clone(&shared);
        thread::Builder::new()
            .name("spacewars-chess-save".into())
            .spawn(move || run_writer(&writer, &path, disk))?;
        Ok((Self { shared }, found))
    }

    /// Gives the slot to a new game, whose first checkpoint replaces whatever
    /// the file held. Only a person's choice to replace it should call this.
    pub fn begin(&self, checkpoint: Checkpoint) {
        self.shared.lock().take(checkpoint);
        self.shared.changed.notify_all();
    }

    /// Takes a checkpoint of the game that owns the slot, to be written.
    pub fn save(&self, checkpoint: Checkpoint) -> Result<(), Refused> {
        let mut state = self.shared.lock();
        let Found::Kept(kept) = &state.kept else {
            return Err(Refused::NotOwner);
        };
        if kept.id() != checkpoint.id() {
            return Err(Refused::NotOwner);
        }
        if checkpoint.actions() < kept.actions() {
            return Err(Refused::Older);
        }
        state.take(checkpoint);
        self.shared.changed.notify_all();
        Ok(())
    }

    /// What the slot holds now: the newest checkpoint taken, whether or not
    /// it is on disk yet, or what the file held when the slot was opened.
    pub fn kept(&self) -> Found {
        self.shared.lock().kept.clone()
    }

    /// Tries again to write the checkpoint whose write failed.
    pub fn retry(&self) {
        self.shared.lock().stalled = false;
        self.shared.changed.notify_all();
    }

    pub fn status(&self) -> Status {
        self.shared.lock().status.clone()
    }

    /// Waits until every checkpoint taken is on disk, a write fails or
    /// `timeout` passes, and says how the writing stands.
    pub fn flush(&self, timeout: Duration) -> Status {
        let deadline = Instant::now() + timeout;
        let mut state = self.shared.lock();
        while state.work().is_some() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self.shared.changed.wait_timeout(state, left).unwrap().0;
        }
        state.status.clone()
    }
}

impl Drop for Slot {
    /// The writer still writes the checkpoint it has, then ends.
    fn drop(&mut self) {
        self.shared.lock().closing = true;
        self.shared.changed.notify_all();
    }
}

fn run_writer(shared: &Shared, path: &Path, mut disk: Box<dyn Disk>) {
    let mut state = shared.lock();
    loop {
        while !state.closing && state.work().is_none() {
            state = shared.changed.wait(state).unwrap();
        }
        let Some(checkpoint) = state.work().cloned() else {
            return;
        };
        let unreadable = state.unreadable;
        drop(state);

        let (copy, written) = match unreadable.then(|| disk.set_aside(path)).transpose() {
            Err(error) => (None, Err(error)),
            Ok(copy) => (copy, disk.replace(path, checkpoint.encode().as_bytes())),
        };

        state = shared.lock();
        if let Some(copy) = copy {
            state.unreadable = false;
            state.status.set_aside = Some(copy);
        }
        let newest = matches!(&state.kept, Found::Kept(kept) if *kept == checkpoint);
        match written {
            Ok(()) => {
                state.status.saved = Some((checkpoint.id(), checkpoint.actions()));
                state.status.error = None;
                state.queued &= !newest;
            }
            Err(error) => {
                state.status.error = Some(error.to_string());
                state.stalled |= newest;
            }
        }
        state.status.pending = state.queued;
        shared.changed.notify_all();
    }
}

fn read(path: &Path) -> Found {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Found::Empty,
        Err(error) => return Found::Unreadable(error.to_string()),
    };
    if let Ok(metadata) = file.metadata()
        && metadata.len() > MAX_BYTES as u64
    {
        return Found::Unreadable(Unreadable::TooLarge(metadata.len() as usize).to_string());
    }
    // A file that grew since is read no further than one byte too many.
    let mut bytes = Vec::new();
    if let Err(error) = file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes) {
        return Found::Unreadable(error.to_string());
    }
    match Checkpoint::decode(&bytes) {
        Ok(checkpoint) => Found::Kept(checkpoint),
        Err(refusal) => Found::Unreadable(refusal.to_string()),
    }
}

pub(crate) fn replace_file(path: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let directory = directory_of(path);
    fs::create_dir_all(directory)?;
    let mut temporary = tempfile::Builder::new()
        .prefix(&format!(".{name}."))
        .suffix(".tmp")
        .tempfile_in(directory)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    sync(directory)
}

/// The files themselves.
struct Files;

impl Disk for Files {
    fn replace(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        replace_file(path, FILE_NAME, bytes)
    }

    fn set_aside(&mut self, path: &Path) -> io::Result<PathBuf> {
        let mut original = File::open(path)?;
        for attempt in 0..1000 {
            let copy_path = aside(path, attempt);
            let mut copy = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&copy_path)
            {
                Ok(copy) => copy,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            io::copy(&mut original, &mut copy)?;
            copy.sync_all()?;
            sync(directory_of(path))?;
            return Ok(copy_path);
        }
        Err(io::Error::other(
            "every name to copy the unreadable file to is taken",
        ))
    }
}

/// `chess-game.json.bad`, then `chess-game.json.bad.1` and so on.
fn aside(path: &Path, attempt: usize) -> PathBuf {
    let name = match attempt {
        0 => format!("{FILE_NAME}.bad"),
        _ => format!("{FILE_NAME}.bad.{attempt}"),
    };
    path.with_file_name(name)
}

fn directory_of(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Makes the directory's new and renamed entries last through a power cut.
#[cfg(unix)]
fn sync(directory: &Path) -> io::Result<()> {
    File::open(directory)?.sync_all()
}

#[cfg(not(unix))]
fn sync(_directory: &Path) -> io::Result<()> {
    Ok(())
}
