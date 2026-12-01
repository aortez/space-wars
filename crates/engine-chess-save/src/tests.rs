use engine_chess::search::Level;
use engine_chess::{
    Action, Color, DrawClaim, DrawReason, Game, Move, Outcome, Position, SnapshotError,
};

use crate::{Checkpoint, GameId, MAX_BYTES, NoHuman, Player, Players, Unreadable};

const HUMAN_AND_COMPUTER: Players = Players {
    white: Player::Human,
    black: Player::Computer(Level::Normal),
};
const COMPUTER_AND_HUMAN: Players = Players {
    white: Player::Computer(Level::Hard),
    black: Player::Human,
};
const TWO_HUMANS: Players = Players {
    white: Player::Human,
    black: Player::Human,
};

fn mv(text: &str) -> Move {
    Move::parse(text).unwrap()
}

/// Plays `moves`, in coordinate notation, from the position `fen`.
fn played_from(fen: &str, moves: &str) -> Game {
    let mut game = Game::new(3, Position::from_fen(fen).unwrap());
    for text in moves.split_whitespace() {
        let player = game.position().side_to_move();
        if let Err(error) = game.apply(game.revision(), player, Action::Move(mv(text))) {
            panic!("{text}: {error}");
        }
    }
    game
}

fn played(moves: &str) -> Game {
    played_from(&Position::initial().to_string(), moves)
}

fn ended(mut game: Game, player: Color, action: Action) -> Game {
    game.apply(game.revision(), player, action).unwrap();
    game
}

/// Keeps `game`, reads it back and rebuilds it. The rebuilt game is equal to
/// `game` in every field, so it allows the same moves and claims and has the
/// same result.
fn kept_and_restored(players: Players, game: &Game) -> Game {
    let checkpoint = Checkpoint::new(GameId(7), players, 99, game).unwrap();
    let read = Checkpoint::decode(checkpoint.encode().as_bytes()).unwrap();
    assert_eq!(read, checkpoint);
    assert_eq!(read.actions(), game.revision().actions);
    let restored = read.restore(game.revision().session);
    assert_eq!(&restored, game);
    restored
}

/// The document of 1. e4 e5 between a person and the normal computer.
fn example() -> String {
    let game = played("e2e4 e7e5");
    Checkpoint::new(
        GameId(0x1a4),
        HUMAN_AND_COMPUTER,
        0x0123_4567_89ab_cdef,
        &game,
    )
    .unwrap()
    .encode()
}

/// The example with `from`, which it holds once, changed to `to`.
fn edited(from: &str, to: &str) -> Vec<u8> {
    let text = example();
    assert_eq!(text.matches(from).count(), 1, "{from}");
    text.replace(from, to).into_bytes()
}

#[test]
fn the_document_is_written_as_the_crate_documents_it() {
    let docs: Vec<&str> = include_str!("lib.rs")
        .lines()
        .filter_map(|line| line.strip_prefix("//!"))
        .map(|line| line.strip_prefix(' ').unwrap_or(line))
        .collect();
    let docs = docs.join("\n");
    let documented = docs.split("```json\n").nth(1).unwrap();
    let documented = documented.split("```").next().unwrap();
    assert_eq!(example(), documented);
}

#[test]
fn castling_rights_come_back_as_they_were() {
    // White's king's rook has been away and back, so only Black may castle
    // on the king's side.
    let game = played("e2e4 e7e5 g1f3 b8c6 f1c4 f8c5 h1g1 g8f6 g1h1 d7d6");
    let restored = kept_and_restored(HUMAN_AND_COMPUTER, &game);
    assert!(restored.position().to_string().contains(" Qkq "));
    assert!(!restored.legal_moves().contains(&mv("e1g1")));
    let restored = ended(restored, Color::White, Action::Move(mv("a2a3")));
    assert!(restored.legal_moves().contains(&mv("e8g8")));
}

#[test]
fn en_passant_comes_back_as_it_was() {
    let game = played("e2e4 a7a6 e4e5 d7d5");
    let restored = kept_and_restored(COMPUTER_AND_HUMAN, &game);
    assert!(restored.legal_moves().contains(&mv("e5d6")));
}

#[test]
fn promotions_come_back_as_they_were() {
    // White takes the rook and becomes a knight, then Black's pawn becomes a
    // queen with check.
    let game = played_from("r6k/1P6/8/8/8/8/6p1/K7 w - - 0 1", "b7a8n g2g1q a1a2");
    let restored = kept_and_restored(TWO_HUMANS, &game);
    assert_eq!(restored.moves()[..2], [mv("b7a8n"), mv("g2g1q")]);
    assert!(restored.position().to_string().starts_with("N6k/"));
}

#[test]
fn repetitions_come_back_as_they_were() {
    // The knights have gone out and back once and out again, so Black's
    // knight going back would repeat the starting position a third time.
    let game = played("g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1");
    let restored = kept_and_restored(HUMAN_AND_COMPUTER, &game);
    assert!(!restored.can_claim(DrawClaim::Threefold));
    assert!(restored.can_claim_with(DrawClaim::Threefold, mv("f6g8")));
    let restored = ended(restored, Color::Black, Action::Move(mv("f6g8")));
    assert!(restored.can_claim(DrawClaim::Threefold));
}

#[test]
fn finished_games_come_back_finished() {
    let claimed = Action::ClaimDraw {
        claim: DrawClaim::Threefold,
        intended: Some(mv("f6g8")),
    };
    let games = [
        (
            HUMAN_AND_COMPUTER,
            played("f2f3 e7e5 g2g4 d8h4"),
            Outcome::Checkmate {
                winner: Color::Black,
            },
        ),
        (
            COMPUTER_AND_HUMAN,
            ended(played("e2e4 e7e5"), Color::Black, Action::Resign),
            Outcome::Resignation {
                winner: Color::White,
            },
        ),
        (
            HUMAN_AND_COMPUTER,
            ended(
                played("g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1"),
                Color::Black,
                claimed,
            ),
            Outcome::Draw(DrawReason::ThreefoldClaim),
        ),
        (
            TWO_HUMANS,
            played_from("k7/8/8/1Q6/8/8/8/7K w - - 0 1", "b5b6"),
            Outcome::Draw(DrawReason::Stalemate),
        ),
    ];
    for (players, game, outcome) in games {
        let restored = kept_and_restored(players, &game);
        assert_eq!(restored.outcome(), Some(outcome));
    }
}

#[test]
fn a_game_between_two_computers_is_never_kept() {
    let computers = Players {
        white: Player::Computer(Level::Easy),
        black: Player::Computer(Level::Hard),
    };
    let game = played("e2e4");
    assert_eq!(
        Checkpoint::new(GameId(1), computers, 0, &game),
        Err(NoHuman)
    );
    let edited = edited(r#""white": "human""#, r#""white": "easy computer""#);
    assert_eq!(Checkpoint::decode(&edited), Err(Unreadable::NoHuman));
}

#[test]
fn a_document_cut_short_anywhere_is_refused() {
    let text = example();
    // Without its last newline the document is whole.
    for end in 0..text.len() - 1 {
        let read = Checkpoint::decode(&text.as_bytes()[..end]);
        assert!(
            matches!(read, Err(Unreadable::Malformed(_))),
            "{end}: {read:?}"
        );
    }
}

#[test]
fn a_document_of_another_version_is_refused_for_its_version() {
    let newer = edited(r#""version": 1,"#, r#""version": 2, "board": "wooden","#);
    assert_eq!(Checkpoint::decode(&newer), Err(Unreadable::Version(2)));
    let older = edited(r#""version": 1,"#, r#""version": 0,"#);
    assert_eq!(Checkpoint::decode(&older), Err(Unreadable::Version(0)));
}

#[test]
fn a_document_with_a_field_missing_unknown_or_out_of_form_is_refused() {
    for (from, to) in [
        (r#""seed": "0123456789abcdef","#, ""),
        (
            r#""seed": "0123456789abcdef","#,
            r#""seed": "0123456789abcdef", "clock": 5,"#,
        ),
        (
            r#""seed": "0123456789abcdef""#,
            r#""seed": "0123456789ABCDEF""#,
        ),
        (r#""game": "00000000000001a4""#, r#""game": "1a4""#),
        (
            r#""black": "normal computer""#,
            r#""black": "strong computer""#,
        ),
        (
            r#""ending": null"#,
            r#""ending": {"resigned": "white", "claimed": "threefold"}"#,
        ),
        (
            r#""ending": null"#,
            r#""ending": {"claimed": "threefold", "intended": "e9"}"#,
        ),
    ] {
        let read = Checkpoint::decode(&edited(from, to));
        assert!(
            matches!(read, Err(Unreadable::Malformed(_))),
            "{to}: {read:?}"
        );
    }
}

#[test]
fn a_game_that_could_not_have_been_played_is_refused() {
    let moves = r#""moves": "e2e4 e7e5""#;
    for (to, refusal) in [
        (r#""moves": "e2e4 e7e9""#, Unreadable::MoveText(1)),
        (r#""moves": "e2e4  e7e5""#, Unreadable::MoveText(1)),
        (
            r#""moves": "e2e4 e2e4""#,
            Unreadable::Replay(SnapshotError::Move(1)),
        ),
    ] {
        assert_eq!(Checkpoint::decode(&edited(moves, to)), Err(refusal), "{to}");
    }
    let start = r#""start": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1""#;
    let read = Checkpoint::decode(&edited(start, r#""start": "a board""#));
    assert!(matches!(
        read,
        Err(Unreadable::Replay(SnapshotError::Start(_)))
    ));
    // Nothing has repeated, so there is no draw to claim.
    let claimed = edited(r#""ending": null"#, r#""ending": {"claimed": "threefold"}"#);
    assert_eq!(
        Checkpoint::decode(&claimed),
        Err(Unreadable::Replay(SnapshotError::Ending))
    );
}

#[test]
fn a_position_or_result_that_the_moves_do_not_lead_to_is_refused() {
    for (from, to) in [
        (" KQkq - 0 2", " KQkq - 0 3"),
        (
            r#""result": "unfinished""#,
            r#""result": "white won by resignation""#,
        ),
    ] {
        let read = Checkpoint::decode(&edited(from, to));
        assert_eq!(read, Err(Unreadable::Inconsistent), "{to}");
    }
}

#[test]
fn a_document_too_large_is_refused_unread() {
    let large = vec![b' '; MAX_BYTES + 1];
    assert_eq!(
        Checkpoint::decode(&large),
        Err(Unreadable::TooLarge(MAX_BYTES + 1))
    );
}
