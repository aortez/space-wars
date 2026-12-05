use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use engine_chess::search::Level;
use engine_chess::{Action, Game, Move, Position};

use super::{Disk, FILE_NAME, Files, Found, Refused, Slot, Status, read};
use crate::{Checkpoint, GameId, Player, Players};

/// Longer than anything that a test waits for, so that a failing test ends
/// rather than hangs.
const PATIENCE: Duration = Duration::from_secs(10);

const PLAYERS: Players = Players {
    white: Player::Human,
    black: Player::Computer(Level::Easy),
};

const LINE: [&str; 8] = [
    "e2e4", "e7e5", "g1f3", "b8c6", "f1c4", "g8f6", "d2d3", "f8c5",
];

/// Game `id` after its first `actions` moves.
fn checkpoint(id: u64, actions: usize) -> Checkpoint {
    let mut game = Game::new(1, Position::initial());
    for text in &LINE[..actions] {
        let action = Action::Move(Move::parse(text).unwrap());
        let player = game.position().side_to_move();
        game.apply(game.revision(), player, action).unwrap();
    }
    Checkpoint::new(GameId(id), PLAYERS, 5, &game).unwrap()
}

fn saved(id: u64, actions: u32) -> Option<(GameId, u32)> {
    Some((GameId(id), actions))
}

/// What a slot opened afresh on `directory` finds, as one would after a
/// restart.
fn reopened(directory: &Path) -> Found {
    Slot::open(directory).unwrap().1
}

/// Writes the real files, but first tells the test what it is about to do,
/// and waits for the test's word to go on or to fail.
struct Held {
    calls: Sender<String>,
    words: Receiver<bool>,
}

impl Held {
    fn ask(&self, call: String) -> io::Result<()> {
        self.calls.send(call).unwrap();
        let word = self.words.recv_timeout(PATIENCE);
        match word.expect("the test answers each call") {
            true => Ok(()),
            false => Err(io::Error::other("the disk is full")),
        }
    }
}

impl Disk for Held {
    fn replace(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let checkpoint = Checkpoint::decode(bytes).unwrap();
        let (id, actions) = (checkpoint.id().0, checkpoint.actions());
        self.ask(format!("replace with {id:x} at {actions}"))?;
        Files.replace(path, bytes)
    }

    fn set_aside(&mut self, path: &Path) -> io::Result<PathBuf> {
        self.ask("set aside".into())?;
        Files.set_aside(path)
    }
}

/// The test's side of a [`Held`] disk.
struct Control {
    calls: Receiver<String>,
    words: Sender<bool>,
}

impl Control {
    /// Waits for the writer's next call, which then waits for an answer.
    fn expect(&self, expected: &str) {
        let call = self.calls.recv_timeout(PATIENCE).expect("the writer calls");
        assert_eq!(call, expected);
    }

    fn answer(&self, go_on: bool) {
        self.words.send(go_on).unwrap();
    }

    fn allow(&self, expected: &str) {
        self.expect(expected);
        self.answer(true);
    }

    fn fail(&self, expected: &str) {
        self.expect(expected);
        self.answer(false);
    }
}

fn held(directory: &Path) -> (Slot, Found, Control) {
    let (calls, call_receiver) = mpsc::channel();
    let (words, word_receiver) = mpsc::channel();
    let disk = Held {
        calls,
        words: word_receiver,
    };
    let (slot, found) = Slot::open_with(directory, Box::new(disk)).unwrap();
    let control = Control {
        calls: call_receiver,
        words,
    };
    (slot, found, control)
}

#[test]
fn a_checkpoint_counts_as_saved_only_once_it_is_on_disk() {
    let directory = tempfile::tempdir().unwrap();
    let (slot, found, disk) = held(directory.path());
    assert_eq!(found, Found::Empty);
    slot.begin(checkpoint(0xa, 0));
    disk.expect("replace with a at 0");
    let writing = Status {
        pending: true,
        ..Status::default()
    };
    assert_eq!(slot.status(), writing);
    disk.answer(true);
    let written = Status {
        saved: saved(0xa, 0),
        ..Status::default()
    };
    assert_eq!(slot.flush(PATIENCE), written);
    slot.save(checkpoint(0xa, 1)).unwrap();
    disk.allow("replace with a at 1");
    assert_eq!(slot.flush(PATIENCE).saved, saved(0xa, 1));
    assert_eq!(reopened(directory.path()), Found::Kept(checkpoint(0xa, 1)));
}

#[test]
fn a_failed_write_keeps_the_last_good_checkpoint_until_one_succeeds() {
    let directory = tempfile::tempdir().unwrap();
    let (slot, _, disk) = held(directory.path());
    slot.begin(checkpoint(0xa, 0));
    disk.allow("replace with a at 0");
    slot.save(checkpoint(0xa, 1)).unwrap();
    disk.fail("replace with a at 1");
    let failed = Status {
        saved: saved(0xa, 0),
        pending: true,
        error: Some("the disk is full".into()),
        set_aside: None,
    };
    assert_eq!(slot.flush(PATIENCE), failed);
    // The game goes on from its newest checkpoint, but a restart would find
    // the last one on disk.
    assert_eq!(slot.kept(), Found::Kept(checkpoint(0xa, 1)));
    assert_eq!(reopened(directory.path()), Found::Kept(checkpoint(0xa, 0)));
    // A retry tries again, and so does a newer checkpoint.
    slot.retry();
    disk.fail("replace with a at 1");
    assert_eq!(slot.flush(PATIENCE), failed);
    slot.save(checkpoint(0xa, 2)).unwrap();
    disk.allow("replace with a at 2");
    let written = Status {
        saved: saved(0xa, 2),
        ..Status::default()
    };
    assert_eq!(slot.flush(PATIENCE), written);
}

#[test]
fn checkpoints_that_wait_behind_a_write_are_written_as_the_newest_alone() {
    let directory = tempfile::tempdir().unwrap();
    let (slot, _, disk) = held(directory.path());
    slot.begin(checkpoint(0xa, 0));
    disk.expect("replace with a at 0");
    for actions in 1..=3 {
        slot.save(checkpoint(0xa, actions)).unwrap();
    }
    disk.answer(true);
    disk.allow("replace with a at 3");
    assert_eq!(slot.flush(PATIENCE).saved, saved(0xa, 3));
}

#[test]
fn a_game_that_has_been_replaced_never_reaches_the_file() {
    let directory = tempfile::tempdir().unwrap();
    let (slot, _, disk) = held(directory.path());
    slot.begin(checkpoint(0xa, 0));
    disk.expect("replace with a at 0");
    slot.save(checkpoint(0xa, 1)).unwrap();
    slot.begin(checkpoint(0xb, 0));
    assert_eq!(slot.save(checkpoint(0xa, 2)), Err(Refused::NotOwner));
    assert_eq!(slot.kept(), Found::Kept(checkpoint(0xb, 0)));
    disk.answer(true);
    disk.allow("replace with b at 0");
    assert_eq!(slot.flush(PATIENCE).saved, saved(0xb, 0));
    assert_eq!(reopened(directory.path()), Found::Kept(checkpoint(0xb, 0)));
}

#[test]
fn only_the_game_that_owns_the_slot_saves_and_only_forwards() {
    let directory = tempfile::tempdir().unwrap();
    let (slot, _) = Slot::open(directory.path()).unwrap();
    assert_eq!(slot.save(checkpoint(0xa, 1)), Err(Refused::NotOwner));
    slot.begin(checkpoint(0xa, 3));
    assert_eq!(slot.flush(PATIENCE).saved, saved(0xa, 3));
    drop(slot);
    // After a restart the kept game owns the slot.
    let (slot, found) = Slot::open(directory.path()).unwrap();
    assert_eq!(found, Found::Kept(checkpoint(0xa, 3)));
    assert_eq!(slot.status().saved, saved(0xa, 3));
    assert_eq!(slot.save(checkpoint(0xa, 2)), Err(Refused::Older));
    assert_eq!(slot.save(checkpoint(0xb, 4)), Err(Refused::NotOwner));
    slot.save(checkpoint(0xa, 4)).unwrap();
    assert_eq!(slot.flush(PATIENCE).saved, saved(0xa, 4));
}

#[test]
fn an_unreadable_file_stays_until_a_new_game_copies_it_aside() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(FILE_NAME);
    let newer = r#"{"version": 3, "board": "wooden"}"#;
    fs::write(&path, newer).unwrap();
    // A copy from before has the first name.
    let earlier = directory.path().join("chess-game.json.bad");
    fs::write(&earlier, "earlier").unwrap();
    let (slot, found) = Slot::open(directory.path()).unwrap();
    let reason = "the saved game is of version 3, which this version cannot read";
    assert_eq!(found, Found::Unreadable(reason.into()));
    assert_eq!(slot.save(checkpoint(0xa, 0)), Err(Refused::NotOwner));
    assert_eq!(slot.kept(), Found::Unreadable(reason.into()));
    assert_eq!(fs::read_to_string(&path).unwrap(), newer);
    slot.begin(checkpoint(0xa, 0));
    let copy = directory.path().join("chess-game.json.bad.1");
    let written = Status {
        saved: saved(0xa, 0),
        set_aside: Some(copy.clone()),
        ..Status::default()
    };
    assert_eq!(slot.flush(PATIENCE), written);
    assert_eq!(fs::read_to_string(copy).unwrap(), newer);
    assert_eq!(fs::read_to_string(earlier).unwrap(), "earlier");
    assert_eq!(reopened(directory.path()), Found::Kept(checkpoint(0xa, 0)));
}

#[test]
fn a_failed_copy_leaves_the_unreadable_file_where_it_was() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(FILE_NAME);
    fs::write(&path, "{").unwrap();
    let (slot, found, disk) = held(directory.path());
    assert!(matches!(found, Found::Unreadable(_)));
    slot.begin(checkpoint(0xa, 0));
    disk.fail("set aside");
    let status = slot.flush(PATIENCE);
    assert_eq!(status.saved, None);
    assert_eq!(status.error.as_deref(), Some("the disk is full"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "{");
    // Once copied, the file is not copied again for the write's retry.
    slot.retry();
    disk.allow("set aside");
    disk.fail("replace with a at 0");
    assert_eq!(slot.flush(PATIENCE).saved, None);
    assert_eq!(fs::read_to_string(&path).unwrap(), "{");
    slot.retry();
    disk.allow("replace with a at 0");
    let copy = directory.path().join("chess-game.json.bad");
    let written = Status {
        saved: saved(0xa, 0),
        set_aside: Some(copy.clone()),
        ..Status::default()
    };
    assert_eq!(slot.flush(PATIENCE), written);
    assert_eq!(fs::read_to_string(copy).unwrap(), "{");
}

#[test]
fn the_file_holds_a_whole_checkpoint_whenever_it_is_read() {
    // Each read stands for a moment at which a crash or a power cut could
    // stop the writing.
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(FILE_NAME);
    let checkpoints = [checkpoint(0xa, 1), checkpoint(0xa, 8)];
    let documents = checkpoints.each_ref().map(Checkpoint::encode);
    Files.replace(&path, documents[0].as_bytes()).unwrap();
    let reads = thread::scope(|scope| {
        let writer = scope.spawn(|| {
            for round in 0..200 {
                Files
                    .replace(&path, documents[round % 2].as_bytes())
                    .unwrap();
            }
        });
        let mut reads = 0;
        while !writer.is_finished() {
            match read(&path) {
                Found::Kept(kept) => assert!(checkpoints.contains(&kept)),
                other => panic!("{other:?}"),
            }
            reads += 1;
        }
        reads
    });
    assert!(reads > 0);
    // No write left a file of its own behind.
    let names: Vec<_> = fs::read_dir(directory.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, [FILE_NAME]);
}

#[test]
fn flush_gives_up_when_its_time_is_up() {
    let directory = tempfile::tempdir().unwrap();
    let (slot, _, disk) = held(directory.path());
    slot.begin(checkpoint(0xa, 0));
    disk.expect("replace with a at 0");
    let started = Instant::now();
    let status = slot.flush(Duration::from_millis(50));
    assert!(started.elapsed() >= Duration::from_millis(50));
    assert!(status.pending);
    assert_eq!(status.saved, None);
    disk.answer(true);
    assert_eq!(slot.flush(PATIENCE).saved, saved(0xa, 0));
}

#[test]
fn a_dropped_slot_still_writes_the_checkpoint_it_took_then_ends() {
    let directory = tempfile::tempdir().unwrap();
    let (slot, _, disk) = held(directory.path());
    slot.begin(checkpoint(0xa, 0));
    disk.expect("replace with a at 0");
    slot.save(checkpoint(0xa, 1)).unwrap();
    drop(slot);
    disk.answer(true);
    disk.allow("replace with a at 1");
    // The writer has ended once its disk is gone.
    let ended = disk.calls.recv_timeout(PATIENCE);
    assert_eq!(ended, Err(RecvTimeoutError::Disconnected));
    assert_eq!(reopened(directory.path()), Found::Kept(checkpoint(0xa, 1)));
}
