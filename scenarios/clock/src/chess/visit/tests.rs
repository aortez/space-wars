use std::time::Duration;

use engine_chess::{Color, Move, Square};
use engine_common::{ClockEventKind, ClockEventProfile, Scenario};
use engine_rapier::world::{
    BodyId, BodyKind, BodyRole, BodySpec, ColliderId, ColliderRole, ColliderSpec, CollisionGroups,
    PhysicsId, PhysicsWorld,
};

use engine_core::Vec2;

use super::*;
use crate::arena;
use crate::chess::Refusal;
use crate::chess::crow;
use crate::chess::duck::{self, Task};
use crate::chess::stage::{self, Scene};
use crate::events::duck::Movement;
use crate::floor::FloorGeometry;
use crate::layout::Layout;
use crate::{ClockAction, ClockConfig, ClockReading, ClockScenario, ClockState};

mod busy;
mod interruptions;
mod scenery;

/// One of the Clock's ticks.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// More ticks than any visit here takes, so that one that never ends fails
/// its test.
const LONGEST: u64 = 10_000;

/// The board's, the duck's and the crow's identities in the arena, in their
/// order there.
const BOARD: PhysicsId = PhysicsId::new(arena::ids::canonical::CHESS_BOARD.start);
const DUCK: PhysicsId = duck::ENTITY;
const CROW: PhysicsId = PhysicsId::new(arena::ids::canonical::CHESS_CROW.start);

/// A visit on its own, on the closed floor of the 800×480 view, with the
/// world it keeps its board and its birds in.
struct Bench {
    exhibition: Exhibition,
    world: PhysicsWorld,
    visit: Visit,
    /// Ticks the bench has taken.
    ticked: u64,
}

impl Bench {
    fn new(seed: u64) -> Self {
        Self::with(seed, |_| {})
    }

    /// A bench whose world `furnish` has put things in before the stage is
    /// looked for, which the stage does not know of.
    fn with(seed: u64, furnish: impl FnOnce(&mut PhysicsWorld)) -> Self {
        let layout = Layout::new(800.0 / 480.0);
        let support: Vec<_> = FloorGeometry::closed(layout).support().collect();
        let scene = Scene {
            layout,
            support: &support,
            worlds: &[],
            plants: &[],
            water: None,
        };
        let stage = Stage::find(&scene, Side::Left).expect("a stage");
        let mut exhibition = Exhibition::new(seed);
        let mut world = PhysicsWorld::new(crate::arena::mechanics_config(layout));
        lay_floor(&mut world, &support);
        furnish(&mut world);
        exhibition.admit();
        let visit = Visit::new(stage, layout, &exhibition, &mut world);
        Self {
            exhibition,
            world,
            visit,
            ticked: 0,
        }
    }

    /// One tick, as the host takes it: the visit drives its board and its
    /// birds, the arena steps, and the visit takes its tick.
    fn tick(&mut self) -> Option<Event> {
        self.ticked += 1;
        self.visit.drive(&mut self.world);
        self.world.step(crate::events::duck::DT);
        self.visit.tick(&mut self.exhibition, &self.world)
    }

    fn show(&self) -> Show {
        self.visit.show(&self.exhibition)
    }

    /// Whether anything in the world takes the middle of `area`, all but a
    /// sliver at its edges.
    fn taken(&self, area: Area) -> bool {
        let half = (area.max - area.min) * 0.45;
        !self
            .world
            .current_cuboid_is_clear(area.center(), 0.0, half, CollisionGroups::ALL, &[])
    }

    /// What the visit has in the world: everything there but the floor and
    /// whatever a test stood on it.
    fn owned(&self) -> Vec<PhysicsId> {
        let mut ids: Vec<_> = self
            .world
            .entity_ids()
            .filter(|id| [BOARD, DUCK, CROW].contains(id))
            .collect();
        ids.sort();
        ids
    }

    /// Which of its board and its duck the visit has in the world. Its crow
    /// comes and goes by its own times.
    fn board_and_duck(&self) -> Vec<PhysicsId> {
        let mut ids = self.owned();
        ids.retain(|id| *id != CROW);
        ids
    }

    /// Ticks the visit through the rest of `phase`, to its next phase or to
    /// its end, and returns what it showed on each of those ticks.
    fn through(&mut self, phase: Phase) -> Vec<Show> {
        assert_eq!(self.visit.phase(), phase);
        let mut shown = vec![self.show()];
        for _ in 0..LONGEST {
            self.tick();
            if self.visit.phase() != phase || self.visit.done() {
                return shown;
            }
            shown.push(self.show());
        }
        panic!("{phase:?} never ended");
    }

    /// Ticks the visit until `reached`, and returns how many ticks that
    /// took.
    fn until(&mut self, what: &str, reached: impl Fn(&Visit) -> bool) -> u64 {
        for ticks in 0..LONGEST {
            if reached(&self.visit) {
                return ticks;
            }
            self.tick();
        }
        panic!("the visit never came to {what}");
    }

    /// Ticks the visit until the duck is at `task`.
    fn to(&mut self, task: Task) -> u64 {
        self.until(&format!("{task:?}"), |visit| visit.duck().task() == task)
    }

    /// Ticks the visit until its birds play.
    fn until_play(&mut self) -> u64 {
        self.until("play", |visit| visit.phase() == Phase::Playing)
    }

    /// Ticks the visit until it is over, and returns how many ticks that
    /// took. Nothing is played on the way.
    fn leave(&mut self) -> u64 {
        for ticks in 0..LONGEST {
            if self.visit.done() {
                return ticks;
            }
            assert_eq!(self.tick(), None);
        }
        panic!("the visit never left");
    }

    /// One tick as the host takes it, with the visit checking its stage
    /// first against the floor's `support`, `plants` and its world.
    fn tick_with(&mut self, support: &[(Vec2, Vec2)], plants: &[Area]) -> Option<Event> {
        let worlds = [&self.world];
        let scene = Scene {
            layout: Layout::new(800.0 / 480.0),
            support,
            worlds: &worlds,
            plants,
            water: None,
        };
        self.visit.recheck(&scene);
        self.tick()
    }
}

/// The closed floor's support in the 800×480 view.
fn closed_floor() -> Vec<(Vec2, Vec2)> {
    FloorGeometry::closed(Layout::new(800.0 / 480.0))
        .support()
        .collect()
}

/// Lays the floor's `support` in `world`, as the arena keeps it under
/// whoever rests on it.
fn lay_floor(world: &mut PhysicsWorld, support: &[(Vec2, Vec2)]) {
    for (index, (min, max)) in support.iter().enumerate() {
        let entity = PhysicsId::new(arena::ids::canonical::ARENA_FLOOR.start + index as u64);
        let half = (*max - *min) * 0.5;
        assert!(world.insert_body(
            BodyId::new(entity, BodyRole::PRIMARY),
            BodySpec {
                kind: BodyKind::Fixed,
                position: (*min + *max) * 0.5,
                ..BodySpec::default()
            },
            &[ColliderSpec::cuboid(
                ColliderId::new(entity, ColliderRole::PRIMARY, 0),
                half.x,
                half.y,
            )],
        ));
    }
}

fn hidden_of(show: &Show) -> Squares {
    match show {
        Show::Board(_, presentation) => presentation.hidden,
        other => panic!("{other:?} is no board"),
    }
}

fn opened_of(show: &Show) -> f32 {
    match show {
        Show::Unfolding { opened } => *opened,
        other => panic!("{other:?} is not unfolding"),
    }
}

/// The squares in the order their pieces show as `shows` go by, from none
/// of them to all.
fn order_shown(shows: &[Show]) -> Vec<Square> {
    let mut order = Vec::new();
    for pair in shows.windows(2) {
        let (before, after) = (hidden_of(&pair[0]), hidden_of(&pair[1]));
        let squares =
            (0..8).flat_map(|rank| (0..8).filter_map(move |file| Square::new(file, rank)));
        let mut came: Vec<_> = squares
            .filter(|&square| before.contains(square) && !after.contains(square))
            .collect();
        assert!(came.len() <= 1, "one piece a tick");
        order.append(&mut came);
    }
    order
}

fn squares(names: &[&str]) -> Vec<Square> {
    names
        .iter()
        .map(|name| Square::from_name(name).expect("a square"))
        .collect()
}

fn case_of(show: &Show) -> Area {
    match show {
        Show::Case(case) => *case,
        other => panic!("{other:?} is no case"),
    }
}

fn game(exhibition: &Exhibition) -> &engine_chess::Game {
    exhibition.current().expect("a match").game()
}

/// The part of the board's place above where its case stands.
fn above_case(stage: &Stage) -> Area {
    let case = stage.case();
    Area::new(
        Vec2::new(case.min.x, case.max.y + room_units(1.0)),
        Vec2::new(case.max.x, stage.board.max.y),
    )
}

#[test]
fn the_duck_brings_the_case_sets_it_down_where_the_board_is_to_stand_and_takes_its_seat() {
    let mut bench = Bench::new(5);
    let stage = *bench.visit.stage();
    let layout = Layout::new(800.0 / 480.0);
    let rest = stage.case();
    assert_eq!(stage.duck, Side::Left);

    // The duck comes from beyond the edge of the view on its side with the
    // case before it, and none of either shows yet. Its body and the crow's
    // are the visit's only bodies.
    assert_eq!(bench.owned(), [DUCK, CROW]);
    assert_eq!(bench.visit.duck().task(), Task::Bringing);
    let first = case_of(&bench.show());
    assert!(first.max.x < layout.bounds_min.x, "{first:?}");
    assert!(bench.visit.duck().position().x < first.min.x);

    // It walks to where the board is to stand. The visit shows the case with
    // it all the way, as large as it stands, going no faster than the duck
    // walks.
    let mut shown = vec![first];
    while bench.visit.duck().task() == Task::Bringing {
        bench.tick();
        shown.push(case_of(&bench.show()));
        assert!(bench.ticked < LONGEST);
    }
    let walk = (layout.bounds_max.x - layout.bounds_min.x) / 7.0 / 60.0;
    for pair in shown.windows(2) {
        let (before, after) = (pair[0], pair[1]);
        assert!((after.width() - rest.width()).abs() < 1e-3);
        assert!((after.height() - rest.height()).abs() < 1e-3);
        let moved = after.center() - before.center();
        assert!((0.0..=walk * 1.01).contains(&moved.x), "{moved:?}");
        assert!(moved.y.abs() <= bench.visit.duck().radius() * 0.11);
    }
    let held = *shown.last().unwrap();
    assert!(
        (held.center().x - rest.center().x).abs() <= bench.visit.duck().radius() * 0.15,
        "{held:?}"
    );
    assert!(held.min.y > rest.min.y, "it holds the case off the ground");

    // It sets the case down. Only then is the case a body, where it stands,
    // and nothing of the board is above it yet.
    assert_eq!(bench.visit.duck().task(), Task::Lowering);
    assert_eq!(bench.board_and_duck(), [DUCK]);
    let lowering = bench.to(Task::Retiring);
    assert_eq!(lowering, duck::LOWER_TICKS);
    assert_eq!(bench.show(), Show::Case(rest));
    bench.tick();
    assert_eq!(bench.board_and_duck(), [BOARD, DUCK]);
    assert!(bench.taken(rest) && !bench.taken(above_case(&stage)));

    // It steps back, and the case opens as soon as it is clear of the
    // board's place, which the board's square takes at once.
    bench.until("opening", |visit| visit.phase() == Phase::Opening);
    assert!(bench.visit.duck().beside(stage.board));
    assert!(bench.taken(above_case(&stage)));
    assert_eq!(bench.board_and_duck(), [BOARD, DUCK]);

    // At its seat it stands on the ground within its room, facing the
    // board, as near as lets its bill reach the frame's inner edge.
    bench.to(Task::Seated);
    let seated = bench.visit.duck();
    let (at, radius) = (seated.position(), seated.radius());
    let room = stage.room(Side::Left);
    assert!(seated.facing() > 0.0);
    assert!(at.x - radius * duck::BACK >= room.min.x, "{at:?}");
    let frame = stage.board.min.x + stage.side() * engine_chess_board::FRAME_SHARE;
    let bill = at.x + radius * (duck::FRONT + duck::LEAN);
    assert!(
        bill <= frame && frame - bill < radius * 0.21,
        "{bill} and {frame}"
    );
    assert!((at.y - (stage.ground() + radius)).abs() < radius * 0.05);
    assert!(at.y + radius * duck::TOP <= room.max.y);

    // The board is set up well within the time a visit has for it.
    bench.until_play();
    assert!(
        bench.ticked < SETUP_TICKS * 9 / 10,
        "{} ticks",
        bench.ticked
    );
}

#[test]
fn the_board_opens_sets_its_pieces_out_and_puts_them_away_in_reverse() {
    let mut bench = Bench::new(5);
    let stage = *bench.visit.stage();
    bench.until("opening", |visit| visit.phase() == Phase::Opening);

    // The case opens out into the board.
    let opening: Vec<f32> = bench
        .through(Phase::Opening)
        .iter()
        .map(opened_of)
        .collect();
    assert_eq!(opening.len() as u64, Phase::Opening.ticks().unwrap() - 1);
    assert!(opening[0] > 0.0);
    assert!(
        opening
            .windows(2)
            .all(|pair| pair[0] < pair[1] && pair[1] < 1.0)
    );
    assert_eq!(bench.board_and_duck(), [BOARD, DUCK]);
    assert!(bench.taken(above_case(&stage)));

    // The pieces come out one at a time, each player's from its own back
    // rank and its king first, the two in turn, with nothing marked.
    let placing = bench.through(Phase::Placing);
    assert_eq!(placing.len() as u64, Phase::Placing.ticks().unwrap());
    assert_eq!(hidden_of(&placing[0]).len(), 32);
    assert_eq!(hidden_of(placing.last().unwrap()).len(), 0);
    let white = squares(&[
        "e1", "a1", "b1", "c1", "d1", "f1", "g1", "h1", "a2", "b2", "c2", "d2", "e2", "f2", "g2",
        "h2",
    ]);
    let black = squares(&[
        "e8", "a8", "b8", "c8", "d8", "f8", "g8", "h8", "a7", "b7", "c7", "d7", "e7", "f7", "g7",
        "h7",
    ]);
    let expected: Vec<_> = white
        .iter()
        .zip(&black)
        .flat_map(|(w, b)| [*w, *b])
        .collect();
    assert_eq!(order_shown(&placing), expected);
    for show in &placing {
        let Show::Board(board, presentation) = show else {
            unreachable!()
        };
        assert!(!presentation.mark_turn && presentation.last_move.is_none());
        assert_eq!(*board, stage.board_for(bench.visit.side(Color::White)));
    }

    // Then they play, and the board marks whose turn it is.
    assert_eq!(bench.visit.phase(), Phase::Playing);
    assert!(bench.visit.play().is_some());
    let Show::Board(_, playing) = bench.show() else {
        unreachable!()
    };
    assert!(playing.mark_turn && playing.hidden.is_empty());
    assert!(bench.visit.pack(Ending::Next) && !bench.visit.pack(Ending::Next));
    assert!(
        bench.visit.play().is_none(),
        "nothing is searched for after"
    );

    // Packing up goes back the way setting up came.
    bench.tick();
    let clearing = bench.through(Phase::Clearing);
    assert_eq!(clearing.len() as u64, Phase::Clearing.ticks().unwrap());
    assert_eq!(hidden_of(&clearing[0]).len(), 0);
    let mut gone = order_shown(&clearing.iter().rev().cloned().collect::<Vec<_>>());
    gone.reverse();
    // The first piece out is the last back, as the board closes.
    assert_eq!(
        gone,
        expected[1..].iter().rev().copied().collect::<Vec<_>>()
    );
    let closing: Vec<f32> = bench
        .through(Phase::Closing)
        .iter()
        .map(opened_of)
        .collect();
    assert_eq!(closing[0], 1.0);
    assert!(
        closing
            .windows(2)
            .all(|pair| pair[0] > pair[1] && pair[1] > 0.0)
    );
    assert!(
        bench.taken(above_case(&stage)),
        "the board folds up before it packs"
    );
    // Folded, it is the case again, standing where the board stood, for
    // the duck to come for.
    assert_eq!(bench.visit.phase(), Phase::Leaving);
    assert_eq!(bench.show(), Show::Case(stage.case()));
    bench.tick();
    assert_eq!(bench.board_and_duck(), [BOARD, DUCK]);
    assert!(bench.taken(stage.case()) && !bench.taken(above_case(&stage)));
}

#[test]
fn the_duck_picks_the_case_up_turns_with_it_and_walks_out() {
    let mut bench = Bench::new(5);
    let stage = *bench.visit.stage();
    let layout = Layout::new(800.0 / 480.0);
    let rest = stage.case();
    bench.until_play();
    assert!(bench.visit.pack(Ending::Next));
    bench.until("leaving", |visit| visit.phase() == Phase::Leaving);

    // The duck steps up to the case and picks it up. From then on the case
    // is no body.
    assert_eq!(bench.visit.duck().task(), Task::Fetching);
    assert_eq!(bench.show(), Show::Case(rest));
    assert_eq!(bench.board_and_duck(), [BOARD, DUCK]);
    bench.to(Task::Lifting);
    let lifted = case_of(&bench.show());
    assert!(
        (lifted.center() - rest.center()).length() < room_units(0.1),
        "{lifted:?}"
    );
    bench.tick();
    assert_eq!(bench.board_and_duck(), [DUCK]);
    assert!(!bench.taken(rest));
    let lifting = 1 + bench.to(Task::Turning);
    assert_eq!(lifting, duck::LOWER_TICKS);
    let held = case_of(&bench.show());
    assert!(held.min.y > rest.min.y && held.center().x > bench.visit.duck().position().x);

    // It turns to the edge it came by, and the case swings over its head
    // to its other side.
    let mut highest = held.min.y;
    let mut facings = vec![bench.visit.duck().facing()];
    while bench.visit.duck().task() == Task::Turning {
        bench.tick();
        highest = highest.max(case_of(&bench.show()).min.y);
        facings.push(bench.visit.duck().facing());
        assert!(bench.ticked < LONGEST);
    }
    assert_eq!(facings.len() as u64, duck::TURN_TICKS + 1);
    assert_eq!((facings[0], *facings.last().unwrap()), (1.0, -1.0));
    assert_eq!(
        facings.windows(2).filter(|pair| pair[0] != pair[1]).count(),
        1,
        "it turns once"
    );
    let turned = bench.visit.duck();
    let head = turned.position().y + turned.radius() * duck::TOP;
    assert!(highest > head, "the case clears its head: {highest} {head}");
    assert!(highest + rest.height() <= stage.room(Side::Left).max.y);
    let held = case_of(&bench.show());
    assert!(held.center().x < turned.position().x);

    // It walks out the way it came, and leaves the arena once all of it is
    // beyond the edge of the view. The door closes behind it, and then the
    // visit is over.
    assert_eq!(turned.task(), Task::Taking);
    bench.to(Task::Gone);
    let gone = bench.visit.duck();
    assert!(gone.position().x + gone.radius() * duck::BACK <= layout.bounds_min.x);
    assert!(!gone.present() && !gone.lost());
    assert_eq!(bench.owned(), []);
    assert!(!bench.visit.done(), "its door is still open");
    assert!(gone.door_area().is_some());
    let closing = bench.leave();
    assert!((1..=24).contains(&closing), "{closing} ticks");
    assert!(bench.visit.duck().door_area().is_none());
    assert!(!bench.visit.abandoned());
    assert_eq!(game(&bench.exhibition).revision().actions, 0);
}

#[test]
fn packing_while_the_board_is_set_up_puts_it_away_from_where_it_got_to() {
    // A whole visit that packs up as soon as its board is set tells when
    // each part of its setup begins.
    let mut full = Bench::new(6);
    let lowering = full.to(Task::Lowering);
    let retiring = lowering + full.to(Task::Retiring);
    let opening = retiring + full.until("opening", |visit| visit.phase() == Phase::Opening);
    let placing = opening + full.until("placing", |visit| visit.phase() == Phase::Placing);
    let seated = placing + full.to(Task::Seated);
    let setup = seated + full.until_play();
    assert!(full.visit.pack(Ending::Next));
    let whole = setup + full.leave();
    let moments = [
        (0, Task::Bringing, Phase::Arriving),
        (20, Task::Bringing, Phase::Arriving),
        (lowering / 2, Task::Bringing, Phase::Arriving),
        (
            lowering + duck::LOWER_TICKS / 3,
            Task::Lowering,
            Phase::Arriving,
        ),
        (retiring + 3, Task::Retiring, Phase::Arriving),
        // The case opens out as soon as the duck is clear of it, while the
        // duck steps back to its seat.
        (opening + 3, Task::Retiring, Phase::Opening),
        (opening + 25, Task::Retiring, Phase::Opening),
        (seated + 3, Task::Seated, Phase::Placing),
        (setup - 1, Task::Seated, Phase::Placing),
    ];
    for (at, task, phase) in moments {
        let mut bench = Bench::new(6);
        for _ in 0..at {
            bench.tick();
        }
        assert_eq!(
            (bench.visit.duck().task(), bench.visit.phase()),
            (task, phase),
            "{at}"
        );
        let before = bench.show();
        assert!(
            bench.visit.pack(Ending::Next) && !bench.visit.pack(Ending::Next),
            "{at}"
        );
        let packing = [Phase::Clearing, Phase::Closing, Phase::Leaving];
        assert!(packing.contains(&bench.visit.phase()), "{at}");
        // The board shows just as it did, and goes from there.
        let after = bench.show();
        match (&before, &after) {
            (Show::Board(_, before), Show::Board(_, after)) => {
                assert_eq!(before.hidden.len(), after.hidden.len(), "{at}");
            }
            (Show::Unfolding { opened: a }, Show::Unfolding { opened: b }) => {
                assert!((a - b).abs() < 0.03, "{at}: {a} and {b}");
            }
            (Show::Case(before), Show::Case(after)) => {
                let moved = (after.center() - before.center()).length();
                assert!(moved < room_units(0.5), "{at}: the case jumps {moved}");
            }
            _ => panic!("{at}: {before:?} became {after:?}"),
        }
        // A case not yet set down never becomes a body. The crow flies out
        // from wherever it is once the board is packed, and not before.
        let carried = matches!(task, Task::Bringing | Task::Lowering);
        let mut left = 0;
        while !bench.visit.done() {
            let going = matches!(
                bench.visit.crow().task(),
                crow::Task::Going | crow::Task::Gone
            );
            assert_eq!(going, bench.visit.phase() == Phase::Leaving, "{at}");
            assert_eq!(bench.tick(), None, "{at}");
            assert!(!carried || !bench.owned().contains(&BOARD), "{at}");
            left += 1;
            assert!(left < LONGEST, "{at}: the visit never left");
        }
        assert!(at + left <= whole, "{at}: {left} more ticks");
        assert!(!bench.visit.abandoned(), "{at}");
        assert_eq!(bench.owned(), [], "{at}");
        assert_eq!(game(&bench.exhibition).revision().actions, 0);
    }
}

#[test]
fn a_move_travels_to_its_square_and_the_board_shows_one_revision_throughout() {
    let mut bench = Bench::new(7);
    bench.until_play();
    let mut acts = Vec::new();
    let mut reaches = Vec::new();
    let mut ticks = 0;
    while acts.len() < 3 {
        assert!(ticks < LONGEST, "no bird acted");
        match bench.tick() {
            Some(Event::Act { action, bird, .. }) => acts.push((ticks, bird, action)),
            Some(Event::Reach { bird, .. }) => reaches.push((ticks, bird)),
            None => {}
        }
        ticks += 1;
        // Whatever the board shows is of the game as it stands.
        if let Show::Board(_, presentation) = bench.show() {
            let game = game(&bench.exhibition);
            assert_eq!(presentation.revision, game.revision());
            assert_eq!(presentation.position, *game.position());
        }
        // From when a bird reaches for its piece until its move has
        // arrived, that bird and no other is moving.
        let reaching = reaches
            .last()
            .filter(|(at, _)| ticks - 1 < at + Pace::CLOCK.reach + MOVE_TICKS)
            .map(|(_, bird)| *bird);
        for bird in [Bird::Crow, Bird::Duck] {
            let expected = if reaching == Some(bird) {
                Pose::Moving
            } else {
                Pose::Waiting
            };
            assert_eq!(
                bench.visit.pose(bird, &bench.exhibition),
                expected,
                "tick {ticks}"
            );
        }
        // Each bird leans over the board for its own moves only. It takes
        // ten ticks to lean all the way and ten to straighten up, as from
        // its last nod over the pieces that were set out.
        let straightened = match reaches.last() {
            None => 10,
            Some((at, _)) => at + Pace::CLOCK.reach + MOVE_TICKS + 10,
        };
        let leans = [
            (Bird::Crow, bench.visit.crow().lean()),
            (Bird::Duck, bench.visit.duck().lean()),
        ];
        for (bird, lean) in leans {
            if reaching == Some(bird) {
                let since = ticks - 1 - reaches.last().unwrap().0;
                assert!(since < 10 || lean == 1.0, "tick {ticks}: {bird:?} {lean}");
            } else if ticks > straightened {
                assert_eq!(lean, 0.0, "tick {ticks}: {bird:?}");
            }
        }
        // Both keep their seats while they play.
        assert!(bench.visit.crow().settled(), "tick {ticks}");
        assert_eq!(bench.visit.duck().task(), Task::Seated, "tick {ticks}");
    }
    // The bird to move acts at the end of each turn of play, and reaches a
    // second before. The birds take turns.
    let turn = Pace::CLOCK.turn;
    let at: Vec<_> = acts.iter().map(|(tick, ..)| *tick).collect();
    assert_eq!(at, [turn - 1, 2 * turn - 1, 3 * turn - 1]);
    let birds: Vec<_> = acts.iter().map(|(_, bird, _)| *bird).collect();
    assert!(birds[0] != birds[1] && birds[0] == birds[2], "{birds:?}");

    // A move travels for its ticks, from its square to its next, and is
    // still on its way when the visit is asked to pack up, so it arrives
    // first. Nothing more is played.
    let moving = |bench: &Bench| match bench.show() {
        Show::Board(_, presentation) => presentation.transition.map(|t| t.progress),
        _ => None,
    };
    assert_eq!(moving(&bench), Some(0.0));
    for tick in 1..10 {
        bench.tick();
        assert_eq!(moving(&bench), Some(tick as f32 / MOVE_TICKS as f32));
    }
    let actions = game(&bench.exhibition).revision().actions;
    assert!(bench.visit.pack(Ending::Next));
    for _ in 10..MOVE_TICKS {
        assert_eq!(bench.visit.phase(), Phase::Playing);
        assert_eq!(bench.tick(), None);
    }
    let last = (MOVE_TICKS - 1) as f32 / MOVE_TICKS as f32;
    assert_eq!(moving(&bench), Some(last));
    bench.tick();
    assert_eq!(moving(&bench), None);
    assert_eq!(bench.visit.phase(), Phase::Clearing);
    bench.leave();
    assert_eq!(game(&bench.exhibition).revision().actions, actions);
}

/// The square whose piece the board marks as picked up, and the squares it
/// marks for that piece to go to.
fn picked_of(show: &Show) -> Option<(Square, Squares)> {
    match show {
        Show::Board(_, presentation) => presentation
            .selection
            .map(|selection| (selection.square, selection.destinations)),
        _ => None,
    }
}

#[test]
fn the_bird_to_move_takes_its_piece_up_once_it_leans_all_the_way_and_only_from_its_seat() {
    let mut bench = Bench::new(7);
    bench.until_play();
    let reached = |bench: &Bench, bird: Bird| match bird {
        Bird::Crow => bench.visit.crow().reached(),
        Bird::Duck => bench.visit.duck().reached(),
    };

    // The board marks nothing until the bird to move leans all the way over
    // it, ten ticks into its reach. Then it marks the piece the bird reaches
    // for and the square it goes to, until the piece sets off.
    let (bird, mv, reach) = loop {
        if let Some(Event::Reach {
            bird,
            action: Action::Move(mv),
        }) = bench.tick()
        {
            break (bird, mv, bench.ticked);
        }
        assert!(bench.ticked < LONGEST, "no bird reached");
    };
    let mut marked = 0;
    let acted = loop {
        let picked = picked_of(&bench.show());
        if reached(&bench, bird) {
            assert_eq!(picked, Some((mv.from, [mv.to].into_iter().collect())));
            marked += 1;
        } else {
            assert_eq!(picked, None, "tick {}", bench.ticked);
        }
        if let Some(Event::Act { .. }) = bench.tick() {
            break bench.ticked;
        }
    };
    assert_eq!(acted - reach, Pace::CLOCK.reach);
    assert_eq!(marked, Pace::CLOCK.reach - 10);
    // The piece on its way, the board marks its move instead.
    assert_eq!(picked_of(&bench.show()), None);

    // A crow knocked off its seat as it reaches holds the turn where it is,
    // and nothing is marked or moved, until it is back at its seat and leans
    // all the way again. Then it plays the move it reached for.
    let (mv, reach) = loop {
        if let Some(Event::Reach {
            bird: Bird::Crow,
            action: Action::Move(mv),
        }) = bench.tick()
        {
            break (mv, bench.ticked);
        }
        assert!(bench.ticked < LONGEST, "the crow never reached");
    };
    let crow = bench.visit.crow();
    let away = (crow.position().x - bench.visit.stage().board.center().x).signum();
    let knock = Vec2::new(away, 1.0) * crow.pitch() * 9.0;
    bench.visit.drive(&mut bench.world);
    crate::crow::body::CHESS_CROW.drive(&mut bench.world, knock);
    bench.world.step(crate::events::duck::DT);
    assert_eq!(bench.visit.tick(&mut bench.exhibition, &bench.world), None);
    bench.ticked += 1;
    let mut flew = 0;
    let acted = loop {
        if let Some(Event::Act { bird, action, .. }) = bench.tick() {
            assert_eq!((bird, action), (Bird::Crow, Action::Move(mv)));
            assert!(bench.visit.crow().reached());
            break bench.ticked;
        }
        flew += u64::from(bench.visit.crow().task() != crow::Task::Seated);
        let marked = picked_of(&bench.show()).is_some();
        assert_eq!(
            marked,
            bench.visit.crow().reached(),
            "tick {}",
            bench.ticked
        );
        assert!(bench.ticked < reach + LONGEST, "the crow never moved");
    };
    assert!(flew > 0, "the crow was knocked off its seat");
    // The turn waited for every tick the crow was away from its seat, and
    // for the ten it took to lean all the way again.
    assert!(
        acted - reach >= Pace::CLOCK.reach + flew,
        "{} ticks",
        acted - reach
    );
    assert_eq!(bench.visit.trouble(), None);
}

#[test]
fn a_resumed_match_is_set_out_as_it_stands() {
    let mut bench = Bench::new(8);
    let game = &mut bench.exhibition.current.as_mut().unwrap().game;
    for text in ["e2e4", "c7c5", "g1f3"] {
        let color = game.position().side_to_move();
        let mv = Move::parse(text).unwrap();
        game.apply(game.revision(), color, engine_chess::Action::Move(mv))
            .unwrap();
    }
    bench.until("placing", |visit| visit.phase() == Phase::Placing);
    let placing = bench.through(Phase::Placing);
    let order = order_shown(&placing);
    let position = self::game(&bench.exhibition).position().clone();
    assert_eq!(order.len(), 32);
    assert!(
        order
            .iter()
            .all(|&square| position.piece_at(square).is_some())
    );
    // Each player's pieces come out by how far they stand from its back
    // rank: White's knight on f3 after the pawns still at home, and its pawn
    // on e4 last. Black's moved pawn is last of its own.
    let white: Vec<_> = order.iter().step_by(2).copied().collect();
    let black: Vec<_> = order.iter().skip(1).step_by(2).copied().collect();
    assert_eq!(white[white.len() - 2..], squares(&["f3", "e4"]));
    assert_eq!(black.last(), Square::from_name("c5").as_ref());
    let Show::Board(_, playing) = bench.show() else {
        unreachable!()
    };
    // At play the last move and whose turn it is show again.
    assert_eq!(playing.last_move, Move::parse("g1f3"));
    assert!(playing.mark_turn);
}

/// Puts a fixed box of side `size` in `world`, centred at `at`, as any body
/// that came to stand there would be.
/// A length in the room's own units in the HyperPixel's view, which the
/// benches here are laid out in.
fn room_units(length: f32) -> f32 {
    length * Layout::new(800.0 / 480.0).room_unit()
}

fn stand_a_box(world: &mut PhysicsWorld, at: Vec2, size: f32) {
    let entity = PhysicsId::new(arena::ids::canonical::FIXTURE_BALLS.start);
    assert!(world.insert_body(
        BodyId::new(entity, BodyRole::PRIMARY),
        BodySpec {
            kind: BodyKind::Fixed,
            position: at,
            ..BodySpec::default()
        },
        &[ColliderSpec::cuboid(
            ColliderId::new(entity, ColliderRole::PRIMARY, 0),
            size * 0.5,
            size * 0.5,
        )],
    ));
}

fn take_the_box(world: &mut PhysicsWorld) {
    let entity = PhysicsId::new(arena::ids::canonical::FIXTURE_BALLS.start);
    assert!(world.remove_entity(entity));
}

/// Ticks `bench` until its visit is over, and returns whether the board was
/// ever a body in the world on the way, and whether it ever opened.
fn watch_it_leave(bench: &mut Bench) -> (bool, bool) {
    let (mut stood, mut opened) = (false, false);
    while !bench.visit.done() {
        assert_eq!(bench.tick(), None);
        stood |= bench.owned().contains(&BOARD);
        opened |= !matches!(bench.show(), Show::Case(_));
        assert!(bench.ticked < LONGEST, "the visit never left");
    }
    (stood, opened)
}

#[test]
fn the_duck_sets_the_case_down_and_the_case_opens_only_while_the_boards_place_is_clear() {
    let stage = *Bench::new(9).visit.stage();
    // A corner of the board's place that neither the duck nor the case
    // comes near.
    let corner = stage.board.max - Vec2::new(room_units(4.0), room_units(4.0));

    // Something that comes to stand beside the board's place, on the floor
    // under the crow's way to its room, stops nothing.
    let mut bench = Bench::new(9);
    let beyond = stage.room(Side::Right).max.x + room_units(8.0);
    assert!(beyond + room_units(2.0) < stage.way(Side::Right).max.x);
    let under = Vec2::new(beyond, stage.ground() + room_units(2.0));
    stand_a_box(&mut bench.world, under, room_units(4.0));
    bench.until_play();
    assert!(bench.taken(stage.board));
    assert_eq!(bench.owned(), [BOARD, DUCK, CROW]);
    assert!(bench.visit.crow().settled());

    // Something in the board's place when the duck comes with the case
    // does. The duck takes the case away as it brought it: the case is
    // never set down, the board never enters the world, and nothing is
    // played.
    let mut bench = Bench::new(9);
    stand_a_box(&mut bench.world, corner, room_units(4.0));
    bench.until("leaving", |visit| visit.phase() == Phase::Leaving);
    assert_eq!(bench.visit.duck().task(), Task::Turning);
    assert!(!bench.visit.pack(Ending::Next), "it is packing up already");
    // It went because its place was taken, which a later request to pack
    // up does not change.
    assert_eq!(bench.visit.ending(), Some(Ending::Taken));
    assert_eq!(watch_it_leave(&mut bench), (false, false));
    assert!(!bench.visit.abandoned());
    assert_eq!(bench.owned(), []);
    assert_eq!(game(&bench.exhibition).revision().actions, 0);

    // Something that comes there while the duck sets the case down does
    // too. The duck picks the case up again from where it got to.
    let mut bench = Bench::new(9);
    bench.to(Task::Lowering);
    stand_a_box(&mut bench.world, corner, room_units(4.0));
    bench.until("leaving", |visit| visit.phase() == Phase::Leaving);
    assert_eq!(bench.visit.duck().task(), Task::Lifting);
    assert_eq!(bench.visit.ending(), Some(Ending::Taken));
    assert_eq!(watch_it_leave(&mut bench), (false, false));
    assert_eq!(bench.owned(), []);

    // So does something that comes there once the case is down, before the
    // duck is clear of it. The case never opens, and the duck takes it
    // away.
    let mut bench = Bench::new(9);
    bench.to(Task::Retiring);
    stand_a_box(&mut bench.world, corner, room_units(4.0));
    bench.until("leaving", |visit| visit.phase() == Phase::Leaving);
    assert_eq!(bench.visit.duck().task(), Task::Fetching);
    assert_eq!(bench.visit.ending(), Some(Ending::Taken));
    assert_eq!(watch_it_leave(&mut bench), (true, false));
    assert!(!bench.visit.abandoned());
    assert_eq!(bench.owned(), []);
    assert_eq!(game(&bench.exhibition).revision().actions, 0);
}

#[test]
fn a_duck_that_is_late_gives_up_and_one_that_cannot_take_the_board_away_ends_the_visit() {
    let stage = *Bench::new(10).visit.stage();
    let ground = stage.ground();
    let way = stage.way(Side::Left);

    // Something in the duck's way in, tall enough to block its body, which its
    // stage knew nothing of. The duck comes up against it, and once it is late
    // it turns back with the case and walks out.
    let barrier = stage.side() * duck::RADIUS * 2.5;
    let block = Vec2::new(way.center().x, ground + barrier * 0.5);
    let mut bench = Bench::with(10, |world| stand_a_box(world, block, barrier));
    let start_case_x = bench.visit.duck().case().expect("held case").center().x;
    let late = bench.until("leaving", |visit| visit.phase() == Phase::Leaving);
    assert_eq!(bench.visit.ending(), Some(Ending::Duck));
    let stopped = bench.visit.duck();
    assert_eq!(stopped.task(), Task::Turning);
    assert!(
        stopped.position().x + stopped.radius() <= block.x - barrier * 0.5 + room_units(0.5),
        "{:?} vs {:?}",
        stopped.position(),
        block
    );
    // It has had half as long again as its walk takes, and a little more.
    let layout = Layout::new(800.0 / 480.0);
    let gravity = crate::arena::gravity(layout);
    let view = layout.bounds_max.x - layout.bounds_min.x;
    let speed = Movement::new(view, stopped.radius(), gravity).walk_speed;
    let walk = (stage.case().center().x - start_case_x) / speed * 60.0;
    assert!(
        (walk * 1.5..walk * 1.5 + 4.0 * 60.0).contains(&(late as f32)),
        "late after {late} ticks of a walk of {walk}"
    );
    assert_eq!(watch_it_leave(&mut bench), (false, false));
    assert!(!bench.visit.abandoned());
    assert_eq!(bench.owned(), []);

    // Something that comes to stand in its seat while it sets the case
    // down. It cannot step clear of the board's place, so once it is late
    // it picks the case up again. Then it could not walk out without pushing
    // that before it, so as it goes for the case the visit is over where it
    // stands: the duck and the case leave the world at once, the crow with
    // them if it is still on its way out, and nothing else does.
    let seat = Vec2::new(stage.room(Side::Left).center().x, ground + room_units(4.0));
    let mut bench = Bench::new(10);
    bench.to(Task::Lowering);
    stand_a_box(&mut bench.world, seat, room_units(8.0));
    bench.until("leaving", |visit| visit.phase() == Phase::Leaving);
    assert_eq!(bench.visit.duck().task(), Task::Fetching);
    assert_eq!(bench.board_and_duck(), [BOARD, DUCK]);
    assert!(!bench.visit.done());
    assert_eq!(bench.until("its end", Visit::done), 1);
    assert!(bench.visit.abandoned());
    // It went because the duck was late, and ended where it stood because
    // its way out was taken.
    assert_eq!(bench.visit.ending(), Some(Ending::Duck));
    assert_eq!(bench.visit.trouble(), Some(Trouble::Taken));
    let departure = bench.visit.departure(7, None);
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::Duck, Some(Ending::Taken))
    );
    assert_eq!(bench.owned(), []);
    assert_eq!(bench.visit.duck().task(), Task::Gone);
    assert_eq!(bench.visit.crow().task(), crow::Task::Gone);
    assert_eq!(bench.world.body_count(), 2, "the floor and the box stay");

    // Something that comes to stand between the duck at its seat and the
    // case as the board folds, out of the duck's way out. The duck cannot
    // get to the case, and once it is late the visit is over where it
    // stands, the duck stuck.
    let radius = stage.side() * duck::RADIUS;
    let mut bench = Bench::new(10);
    bench.until_play();
    assert!(bench.visit.pack(Ending::Next));
    bench.until("closing", |visit| visit.phase() == Phase::Closing);
    let duck = bench.visit.duck().position().x;
    stand_a_box(
        &mut bench.world,
        Vec2::new(duck + radius + room_units(4.5), ground + room_units(4.0)),
        room_units(8.0),
    );
    bench.until("its end", Visit::done);
    assert!(bench.visit.abandoned());
    assert_eq!(bench.visit.trouble(), None);
    let departure = bench.visit.departure(7, None);
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::Next, Some(Ending::Duck))
    );
    assert_eq!(bench.owned(), []);
    assert_eq!(bench.world.body_count(), 2, "the floor and the box stay");

    // Something that leaves it clear of the board's place but three of the
    // room's units short of its seat. The case opens, and once the duck is
    // late to its seat it packs the board up and takes it away, its way out
    // free again by then.
    let radius = stage.side() * duck::RADIUS;
    let seat = stage.board.min.x - radius * (duck::FRONT + duck::LEAN + 0.1)
        + stage.side() * engine_chess_board::FRAME_SHARE;
    let near = Vec2::new(
        seat + radius * 0.35 - radius - barrier * 0.5,
        ground + barrier * 0.5,
    );
    let mut bench = Bench::new(10);
    bench.to(Task::Lowering);
    stand_a_box(&mut bench.world, near, barrier);
    bench.until("opening", |visit| visit.phase() == Phase::Opening);
    assert_eq!(bench.visit.duck().task(), Task::Retiring);
    bench.until("packing", |visit| {
        [Phase::Clearing, Phase::Closing].contains(&visit.phase())
    });
    assert_eq!(bench.visit.duck().task(), Task::Retiring);
    assert!(!bench.visit.pack(Ending::Next), "it is packing up already");
    assert_eq!(bench.visit.ending(), Some(Ending::Duck));
    take_the_box(&mut bench.world);
    assert_eq!(watch_it_leave(&mut bench), (true, true));
    assert!(!bench.visit.abandoned());
    assert_eq!(bench.owned(), []);

    // A duck whose floor goes from under it falls out of the scene, and the
    // visit is over where it stands, board, crow and all. The match keeps
    // what was played.
    let mut bench = Bench::new(10);
    bench.until_play();
    while game(&bench.exhibition).revision().actions == 0 {
        bench.tick();
        assert!(bench.ticked < LONGEST);
    }
    let floor = PhysicsId::new(arena::ids::canonical::ARENA_FLOOR.start);
    assert!(bench.world.remove_entity(floor));
    let fell = bench.until("its end", Visit::done);
    assert!(fell < 80, "{fell} ticks");
    assert!(bench.visit.abandoned() && bench.visit.duck().lost());
    let departure = bench.visit.departure(7, None);
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::Duck, Some(Ending::Duck))
    );
    // The crow had only taken to the air.
    assert!(!bench.visit.crow().lost() && !bench.visit.crow().present());
    assert_eq!(bench.owned(), []);
    assert_eq!(bench.world.body_count(), 0);
    assert_eq!(game(&bench.exhibition).revision().actions, 1);
    assert!(bench.visit.play().is_none());
}

/// Packs the visit on `bench` up as soon as its birds play, and ticks it
/// until the duck is halfway along its way out with the case.
fn halfway_out(bench: &mut Bench) {
    let way = bench.visit.stage().way(Side::Left);
    bench.until_play();
    assert!(bench.visit.pack(Ending::Next));
    bench.until("halfway out", |visit| {
        visit.duck().task() == Task::Taking && visit.duck().position().x < way.center().x
    });
}

#[test]
fn the_duck_takes_the_case_out_only_while_nothing_stands_between_it_and_the_edge_of_the_view() {
    let stage = *Bench::new(11).visit.stage();
    let (ground, way) = (stage.ground(), stage.way(Side::Left));

    // Something in the door, between the end of the duck's way and the edge
    // of the view, as the board folds. The duck would push it out of the
    // view, so the visit is over where it stands as the duck goes for the
    // case, which it never lifts.
    let mut bench = Bench::new(11);
    bench.until_play();
    assert!(bench.visit.pack(Ending::Next));
    bench.until("closing", |visit| visit.phase() == Phase::Closing);
    let edge = bench.visit.duck().edge();
    assert!(
        way.min.x - edge > room_units(6.0),
        "a door wider than the box"
    );
    let door = Vec2::new((edge + way.min.x) * 0.5, ground + room_units(3.0));
    stand_a_box(&mut bench.world, door, room_units(6.0));
    let mut lifted = false;
    while !bench.visit.done() {
        let task = bench.visit.duck().task();
        lifted |= matches!(task, Task::Lifting | Task::Turning | Task::Taking);
        bench.tick();
        assert!(bench.ticked < LONGEST, "the visit never left");
    }
    assert!(!lifted && bench.visit.abandoned());
    assert_eq!(bench.visit.trouble(), Some(Trouble::Taken));
    let departure = bench.visit.departure(7, None);
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::Next, Some(Ending::Taken))
    );
    assert_eq!(bench.owned(), []);
    assert_eq!(bench.world.body_count(), 2, "the floor and the box stay");

    // Something that comes to stand behind it on its way as it walks out,
    // between it and the board. The duck walks on and out.
    let mut bench = Bench::new(11);
    halfway_out(&mut bench);
    let x = bench.visit.duck().position().x;
    let behind = Vec2::new((x + way.max.x) * 0.5, ground + room_units(4.0));
    assert!(way.max.x > behind.x + room_units(4.0), "on its way");
    stand_a_box(&mut bench.world, behind, room_units(8.0));
    assert_eq!(watch_it_leave(&mut bench), (false, false));
    assert!(!bench.visit.abandoned());
    let departure = bench.visit.departure(7, None);
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::Next, None)
    );

    // Something that comes to stand ahead of it, halfway to the edge. The
    // visit is over where it stands before the duck gets there.
    let mut bench = Bench::new(11);
    halfway_out(&mut bench);
    let x = bench.visit.duck().position().x;
    stand_a_box(
        &mut bench.world,
        Vec2::new((x + edge) * 0.5, ground + room_units(4.0)),
        room_units(8.0),
    );
    assert_eq!(bench.until("its end", Visit::done), 1);
    assert!(bench.visit.abandoned());
    let departure = bench.visit.departure(7, None);
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::Next, Some(Ending::Taken))
    );
    assert_eq!(bench.owned(), []);
    assert_eq!(bench.world.body_count(), 2, "the floor and the box stay");
}

#[test]
fn each_bird_takes_the_end_of_the_game_as_it_went_for_it() {
    // The game ends by the bird to move giving it up: the player of White
    // at once, or the player of Black after White's `first` move. Returns
    // the bird that gave up.
    let resigned = |first: &[&str]| -> Bird {
        let mut bench = Bench::new(11);
        bench.until_play();
        let current = bench.exhibition.current.as_mut().unwrap();
        for text in first {
            let color = current.game.position().side_to_move();
            let mv = engine_chess::Action::Move(Move::parse(text).unwrap());
            current
                .game
                .apply(current.game.revision(), color, mv)
                .unwrap();
        }
        let color = current.game.position().side_to_move();
        let loser = current.bird(color);
        let revision = current.game.revision();
        current
            .game
            .apply(revision, color, engine_chess::Action::Resign)
            .unwrap();
        let actions = game(&bench.exhibition).revision().actions;
        bench.tick();
        let shown = bench.visit.age();
        assert_eq!(bench.visit.pose(loser, &bench.exhibition), Pose::Lost);
        assert_eq!(
            bench.visit.pose(loser.other(), &bench.exhibition),
            Pose::Won
        );
        // The bird that won hops three times where it sits, its body on the
        // ground all the while, and the crow raises its wing as it does.
        // The duck that lost leans over the board, and the crow that lost
        // hangs its head to the ground before it.
        let duck_at = bench.visit.duck().position();
        let crow_at = bench.visit.crow().position();
        let (mut duck_hops, mut crow_hops) = (Vec::new(), Vec::new());
        let mut wings = Vec::new();
        for tick in 0..120 {
            bench.tick();
            let (crow, duck) = (bench.visit.crow(), bench.visit.duck());
            duck_hops.push(duck.hop());
            crow_hops.push(crow.hop());
            wings.push(crow.wing());
            assert!((duck.position() - duck_at).length() < 0.01, "tick {tick}");
            assert!((crow.position() - crow_at).length() < 0.05, "tick {tick}");
            assert_eq!(crow.bowed(), loser == Bird::Crow, "tick {tick}");
            assert_eq!(crow.lean(), 0.0, "tick {tick}");
        }
        // The crow's wing is spread from its first hop until its last has
        // come down, and raised all the way at the top of each.
        let last = crow_hops.iter().rposition(|hop| *hop > 0.0);
        let top = crow_hops.iter().copied().fold(0.0, f32::max);
        for (tick, (wing, hop)) in wings.iter().zip(&crow_hops).enumerate() {
            assert_eq!(wing.is_some(), last.is_some_and(|last| tick <= last));
            let at_the_top = last.is_some() && *hop == top;
            assert!(!at_the_top || *wing == Some(1.0), "tick {tick}: {wing:?}");
        }
        let tops = |hops: &[f32]| {
            hops.windows(3)
                .filter(|hop| hop[1] > hop[0] && hop[1] > hop[2])
                .count()
        };
        let (lost, won, highest, lean) = match loser {
            Bird::Duck => (&duck_hops, &crow_hops, 2.0, 1.0),
            Bird::Crow => (&crow_hops, &duck_hops, 1.5, 0.0),
        };
        assert!(lost.iter().all(|hop| *hop == 0.0), "{lost:?}");
        assert_eq!(tops(won), 3, "{won:?}");
        assert!(won.iter().all(|hop| (0.0..=highest).contains(hop)));
        assert!(won[0] > 0.0 && won.last() == Some(&0.0), "{won:?}");
        assert_eq!(bench.visit.duck().lean(), lean);
        // Nothing more is played. Five seconds after the end showed, the
        // visit packs up by itself.
        assert!(bench.visit.play().is_some_and(Play::is_over));
        while !bench.visit.packing() {
            assert_eq!(bench.tick(), None);
            assert_eq!(bench.visit.phase(), Phase::Playing);
            assert_eq!(bench.visit.pose(loser, &bench.exhibition), Pose::Lost);
            assert_eq!(
                bench.visit.pose(loser.other(), &bench.exhibition),
                Pose::Won
            );
        }
        assert_eq!(bench.visit.age(), shown + RESULT_TICKS);
        assert_eq!(game(&bench.exhibition).revision().actions, actions);
        bench.tick();
        for bird in [Bird::Crow, Bird::Duck] {
            assert_eq!(bench.visit.pose(bird, &bench.exhibition), Pose::Packing);
        }
        assert!(!bench.visit.crow().bowed());
        loser
    };
    let losers = [resigned(&[]), resigned(&["e2e4"])];
    assert_eq!(losers[0], losers[1].other(), "each bird has lost one");

    // A drawn game is the same to both. The crow nods to it once, slowly,
    // and keeps its feet.
    let mut bench = Bench::new(11);
    bench.until_play();
    let current = bench.exhibition.current.as_mut().unwrap();
    let white = current.bird(Color::White);
    for text in ["g1f3", "g8f6", "f3g1", "f6g8"].repeat(2) {
        let color = current.game.position().side_to_move();
        let mv = engine_chess::Action::Move(Move::parse(text).unwrap());
        current
            .game
            .apply(current.game.revision(), color, mv)
            .unwrap();
    }
    let color = current.game.position().side_to_move();
    let claim = engine_chess::Action::ClaimDraw {
        claim: engine_chess::DrawClaim::Threefold,
        intended: None,
    };
    current
        .game
        .apply(current.game.revision(), color, claim)
        .unwrap();
    bench.tick();
    for bird in [Bird::Crow, Bird::Duck] {
        assert_eq!(bench.visit.pose(bird, &bench.exhibition), Pose::Drawn);
    }
    let mut nod = Vec::new();
    for _ in 0..60 {
        bench.tick();
        let crow = bench.visit.crow();
        nod.push(crow.lean());
        assert!(!crow.bowed() && crow.hop() == 0.0 && crow.wing().is_none());
    }
    let down = nod.iter().filter(|lean| **lean == 1.0).count();
    assert!((15..30).contains(&down), "{nod:?}");
    assert_eq!(nod.last(), Some(&0.0));

    // Then they pack up and go, as after a win, and only the next visit
    // starts a new match, in which the other bird plays White.
    while !bench.visit.packing() {
        assert_eq!(bench.tick(), None);
    }
    assert_eq!(bench.visit.ending(), Some(Ending::GameOver));
    bench.leave();
    assert_eq!(
        bench.exhibition.current().map(|current| current.number()),
        Some(1)
    );
    let next = bench.exhibition.admit();
    assert_eq!((next.number(), next.game().revision().actions), (2, 0));
    assert_eq!(next.bird(Color::White), white.other());
}

#[test]
fn a_visit_not_ready_to_play_ten_seconds_in_packs_up_and_goes() {
    // Its ten seconds are made to run out as the duck brings the case, as
    // the board opens and as the pieces come out.
    let moments: [(&str, fn(&Visit) -> bool); 3] = [
        ("bringing", |visit| {
            visit.duck().task() == Task::Bringing && visit.duck().ticks() >= 90
        }),
        ("opening", |visit| {
            visit.phase() == Phase::Opening && visit.ticks() >= 20
        }),
        ("placing", |visit| {
            visit.phase() == Phase::Placing && visit.ticks() >= 60
        }),
    ];
    for (name, moment) in moments {
        let mut bench = Bench::new(17);
        bench.until(name, moment);
        bench.visit.age = SETUP_TICKS - 1;
        bench.tick();
        assert!(bench.visit.packing(), "{name}");
        assert_eq!(bench.visit.ending(), Some(Ending::SetupLate), "{name}");
        bench.leave();
        assert!(!bench.visit.abandoned(), "{name}");
        assert_eq!(game(&bench.exhibition).revision().actions, 0, "{name}");
    }
    // A visit ready by then plays on.
    let mut bench = Bench::new(17);
    bench.until("ready", |visit| visit.ready);
    bench.visit.age = SETUP_TICKS - 1;
    bench.tick();
    assert!(!bench.visit.packing());
    assert_eq!(bench.visit.ending(), None);
}

#[test]
fn a_game_that_ends_sends_the_birds_away_early_and_the_next_visit_starts_a_new_match() {
    // Black mates at its first move, as in the fool's mate.
    let mut bench = Bench::new(23);
    let current = bench.exhibition.current.as_mut().unwrap();
    for text in ["f2f3", "e7e5", "g2g4"] {
        let color = current.game.position().side_to_move();
        let mv = Action::Move(Move::parse(text).unwrap());
        current
            .game
            .apply(current.game.revision(), color, mv)
            .unwrap();
    }
    let (white, winner) = (current.bird(Color::White), current.bird(Color::Black));
    bench.until_play();
    let mate = loop {
        assert!(bench.visit.age() < PACK_TICKS, "no mate");
        if let Some(Event::Act { action, .. }) = bench.tick() {
            break action;
        }
    };
    assert_eq!(mate, Action::Move(Move::parse("d8h4").unwrap()));
    assert_eq!(
        game(&bench.exhibition).outcome(),
        Some(Outcome::Checkmate {
            winner: Color::Black
        })
    );
    // Once the queen has arrived, the birds take the end in for five
    // seconds and play nothing more. Then they pack up and go.
    bench.until("the mate's arrival", |visit| visit.moving.is_none());
    let shown = bench.visit.age();
    while !bench.visit.packing() {
        assert_eq!(bench.tick(), None);
        assert_eq!(bench.visit.pose(winner, &bench.exhibition), Pose::Won);
        assert_eq!(
            bench.visit.pose(winner.other(), &bench.exhibition),
            Pose::Lost
        );
    }
    assert_eq!(bench.visit.age(), shown + RESULT_TICKS);
    assert_eq!(bench.visit.ending(), Some(Ending::GameOver));
    bench.leave();
    assert!(!bench.visit.abandoned());
    assert!(bench.visit.age() < PACK_TICKS / 2);
    let departure = bench.visit.departure(7, None);
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::GameOver, None)
    );
    assert_eq!(departure.elapsed_ticks, bench.visit.age());
    assert_eq!(game(&bench.exhibition).revision().actions, 4);

    // The next visit starts a new match, in which the other bird plays
    // White.
    let next = bench.exhibition.admit();
    assert_eq!(next.number(), 2);
    assert_eq!(next.game().revision().actions, 0);
    assert_eq!(next.bird(Color::White), white.other());
}

#[test]
fn play_that_stops_before_the_game_has_ended_has_the_visit_pack_up_at_once() {
    // A move made behind the birds' backs, so that the action the bird to
    // move reaches for no longer fits the game.
    let mut bench = Bench::new(29);
    bench.until_play();
    let current = bench.exhibition.current.as_mut().unwrap();
    let color = current.game.position().side_to_move();
    let mv = Action::Move(Move::parse("e2e4").unwrap());
    current
        .game
        .apply(current.game.revision(), color, mv)
        .unwrap();
    let ticked = bench.until("packing", Visit::packing);
    assert_eq!(ticked, Pace::CLOCK.turn);
    assert_eq!(bench.visit.ending(), Some(Ending::PlayStopped));
    bench.leave();
    assert_eq!(game(&bench.exhibition).revision().actions, 1);
}

/// Stands a fixed wall in `world` across the way out of the crow of `stage`,
/// beyond its room, from the ground to above the top of its way.
fn wall_the_crow_in(world: &mut PhysicsWorld, stage: &Stage) -> f32 {
    let side = stage.duck.other();
    let (room, way) = (stage.room(side), stage.way(side));
    let size = 2.0 * (way.max.y - stage.ground());
    let near = match side {
        Side::Left => room.min.x - 20.0 - size,
        Side::Right => room.max.x + 20.0,
    };
    let at = Vec2::new(near + size * 0.5, stage.ground() + size * 0.5);
    stand_a_box(world, at, size);
    match side {
        Side::Left => near + size,
        Side::Right => near,
    }
}

#[test]
fn the_crow_flies_in_as_the_duck_brings_the_board_and_out_once_the_board_is_packed() {
    let mut bench = Bench::new(13);
    let stage = *bench.visit.stage();
    let layout = Layout::new(800.0 / 480.0);
    let room = stage.room(Side::Right);

    // The crow is the visit's from its admission: out of the view at the
    // side the duck does not come from, on its way to its seat.
    let crow = bench.visit.crow();
    assert_eq!(crow.task(), crow::Task::Coming);
    assert!(crow.present() && crow.position().x > layout.bounds_max.x);
    assert_eq!(bench.owned(), [DUCK, CROW]);

    // It is down at its seat in its room before the case opens, and no
    // part of it came over the board's place on its way.
    let mut coming = 0;
    while bench.visit.phase() == Phase::Arriving {
        bench.tick();
        let crow = bench.visit.crow();
        coming += u64::from(crow.task() == crow::Task::Coming);
        let before = crow.position().x - crow.pitch() * crow::FRONT;
        assert!(before > stage.board.max.x, "tick {}", bench.ticked);
        assert!(bench.ticked < LONGEST, "the case never opened");
    }
    assert_eq!(bench.visit.phase(), Phase::Opening);
    assert!(
        coming < bench.visit.crow().flight_ticks() / 2,
        "{coming} ticks"
    );
    assert!(bench.visit.crow().settled());
    let seat = bench.visit.crow().position();
    assert!(room.min.x < seat.x && seat.x < room.max.x, "{seat:?}");
    assert!((seat.y - stage.ground()).abs() < 0.1, "{seat:?}");

    // It keeps its seat while the pieces come out, and nods over them by
    // turns with the duck.
    let (mut nods, mut last) = ([0, 0], [0.0, 0.0]);
    while matches!(bench.visit.phase(), Phase::Opening | Phase::Placing) {
        bench.tick();
        let leans = [bench.visit.crow().lean(), bench.visit.duck().lean()];
        assert!(leans[0] + leans[1] < 1.001, "tick {}", bench.ticked);
        for bird in 0..2 {
            nods[bird] += usize::from(leans[bird] == 1.0 && last[bird] < 1.0);
        }
        last = leans;
        assert!(bench.visit.crow().settled(), "tick {}", bench.ticked);
    }
    assert!(nods[0] >= 4 && nods[1] >= 4, "{nods:?}");

    // It keeps it while the pieces go back and the board folds up.
    assert_eq!(bench.visit.phase(), Phase::Playing);
    assert!(bench.visit.pack(Ending::Next));
    while bench.visit.phase() != Phase::Leaving {
        assert!(bench.visit.crow().settled(), "tick {}", bench.ticked);
        bench.tick();
        assert!(bench.ticked < LONGEST, "the board never folded up");
    }

    // Then it flies out the way it came while the duck comes for the case,
    // and leaves the arena once it is out of the view.
    assert_eq!(bench.visit.crow().task(), crow::Task::Going);
    assert_eq!(bench.visit.duck().task(), Task::Fetching);
    let mut going = 0;
    while bench.visit.crow().present() {
        bench.tick();
        going += 1;
        assert!(going < LONGEST, "the crow never left");
    }
    assert!(
        going < bench.visit.crow().flight_ticks() / 2,
        "{going} ticks"
    );
    let crow = bench.visit.crow();
    assert_eq!(crow.task(), crow::Task::Gone);
    assert!(!crow.lost());
    let tail = crow.position().x - crow.pitch() * crow::BACK;
    assert!(tail > layout.bounds_max.x, "{tail}");
    assert!(!bench.owned().contains(&CROW));

    // The visit goes on until the duck has gone with the case.
    assert!(bench.visit.duck().present() && !bench.visit.done());
    bench.leave();
    assert!(!bench.visit.abandoned());
    assert_eq!(bench.owned(), []);
    let departure = bench.visit.departure(7, None);
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::Next, None)
    );
}

#[test]
fn a_crow_that_cannot_come_down_at_its_seat_flies_out_again_and_the_visit_packs_up() {
    let preview = Bench::new(14);
    let seat = preview.visit.crow().seat();
    let blocker = preview.visit.crow().pitch() * 1.2;
    // Something stands on the crow's seat, tall enough to block its perch,
    // which its stage knew nothing of. The crow comes down on it, which is not
    // its seat, and tries again. Meanwhile the duck brings the board.
    let block = seat + Vec2::new(0.0, blocker * 0.5);
    let mut bench = Bench::with(14, |world| stand_a_box(world, block, blocker));
    let mut seated = false;
    let late = bench.until("the crow's leaving", |visit| {
        visit.crow().task() == crow::Task::Going
    });
    // Once it is late it flies out, and the visit packs up from where it
    // got to: at the crow's pace the duck is setting the case down by then,
    // so it picks the case back up and takes it away.
    let flight = bench.visit.crow().flight_ticks();
    assert!((flight..flight + 3).contains(&late), "{late} ticks");
    assert!(!bench.visit.pack(Ending::Next), "it is packing up already");
    assert_eq!(bench.visit.ending(), Some(Ending::Crow));
    assert!(bench.visit.play().is_none());
    assert_eq!(bench.visit.phase(), Phase::Leaving);
    assert!(
        matches!(bench.visit.duck().task(), Task::Turning | Task::Lifting),
        "{:?}",
        bench.visit.duck().task()
    );
    let mut going = 0;
    while !bench.visit.done() {
        assert_eq!(bench.tick(), None);
        let crow = bench.visit.crow();
        seated |= crow.task() == crow::Task::Seated;
        going += u64::from(crow.task() == crow::Task::Going);
        assert_ne!(bench.visit.phase(), Phase::Playing);
        assert!(bench.ticked < LONGEST, "the visit never left");
    }
    assert!(!seated, "it never had its seat");
    assert!(
        going < bench.visit.crow().flight_ticks() / 2,
        "{going} ticks"
    );
    assert!(!bench.visit.crow().lost() && !bench.visit.abandoned());
    assert_eq!(bench.owned(), []);
    assert_eq!(bench.world.body_count(), 2, "the floor and the box stay");
    assert_eq!(game(&bench.exhibition).revision().actions, 0);
}

#[test]
fn a_crow_whose_body_leaves_the_scene_ends_play_and_the_duck_takes_the_board_away() {
    use engine_common::ClockChessBird;
    let mut bench = Bench::new(15);
    bench.until_play();
    while game(&bench.exhibition).revision().actions == 0 {
        bench.tick();
        assert!(bench.ticked < LONGEST, "no bird acted");
    }
    // The crow's body is taken from the arena under it. The visit knows by
    // the tick after, and takes the crow for gone.
    assert!(bench.world.remove_entity(CROW));
    bench.tick();
    assert!(bench.visit.crow().lost() && bench.visit.crow().present());
    bench.tick();
    let crow = bench.visit.crow();
    assert!(crow.lost() && !crow.present());
    assert_eq!(crow.task(), crow::Task::Gone);
    let state = bench.visit.state(&bench.exhibition);
    let birds: Vec<_> = state.actors.iter().map(|actor| actor.bird).collect();
    assert_eq!(birds, [ClockChessBird::Duck]);
    // It packs up: a move on its way arrives, nothing more is played, and
    // the duck packs the board and takes it away as it does any other.
    assert!(!bench.visit.pack(Ending::Next), "it is packing up already");
    assert_eq!(bench.visit.ending(), Some(Ending::Crow));
    assert!(bench.visit.play().is_none());
    let (stood, opened) = watch_it_leave(&mut bench);
    assert!(stood && opened);
    assert!(!bench.visit.abandoned());
    assert_eq!(bench.owned(), []);
    assert_eq!(game(&bench.exhibition).revision().actions, 1);

    // So it does when the crow has fallen out of the scene.
    let mut bench = Bench::new(15);
    bench.until_play();
    let fallen = bench.visit.crow().seat() - Vec2::new(0.0, 100.0);
    let body = crate::crow::body::CHESS_CROW.id();
    assert!(bench.world.set_pose(body, fallen, 0.0, true));
    for _ in 0..2 {
        bench.tick();
    }
    assert!(bench.visit.crow().lost() && !bench.visit.crow().present());
    assert!(!bench.owned().contains(&CROW));
    assert_eq!(bench.visit.ending(), Some(Ending::Crow));
    watch_it_leave(&mut bench);
    assert!(!bench.visit.abandoned());
    assert_eq!(bench.owned(), []);
}

#[test]
fn a_crow_that_cannot_fly_out_leaves_the_arena_where_it_is_once_it_is_late() {
    let mut bench = Bench::new(16);
    let stage = *bench.visit.stage();
    bench.until_play();
    // Something has come to stand across the crow's way out.
    let wall = wall_the_crow_in(&mut bench.world, &stage);
    assert!(bench.visit.pack(Ending::Next));
    bench.until("leaving", |visit| visit.phase() == Phase::Leaving);
    assert_eq!(bench.visit.crow().task(), crow::Task::Going);

    // Once the crow is late it leaves the arena where it is, short of the
    // wall. At the crow's pace the duck has taken the board away by then,
    // and the visit is not over until the duck's door has closed behind it.
    let mut going = bench.visit.crow().ticks();
    while bench.visit.crow().present() {
        bench.tick();
        going += 1;
        assert!(going < LONGEST, "the crow never left");
    }
    let flight = bench.visit.crow().flight_ticks();
    assert!((flight..flight + 3).contains(&going), "{going} ticks");
    let crow = bench.visit.crow();
    assert!(!crow.lost());
    assert!(crow.position().x < wall, "{:?}", crow.position());
    assert!(!bench.visit.done());
    assert_eq!(bench.visit.duck().task(), Task::Gone);
    assert!(!bench.owned().contains(&CROW));

    // The door closes, and then the visit is over. Nothing was left behind,
    // and the visit ended as any other.
    bench.leave();
    assert!(!bench.visit.abandoned());
    assert_eq!(bench.owned(), []);
    assert_eq!(bench.world.body_count(), 2, "the floor and the wall stay");
}

#[test]
fn the_visit_publishes_its_board_and_its_birds_as_its_own() {
    use engine_common::{ClockChessBird, ClockChessPose};
    let mut bench = Bench::new(12);
    let stage = *bench.visit.stage();
    let layout = Layout::new(800.0 / 480.0);
    let milli = |value: f32| (value * 1000.0).round() as i32;
    let state = bench.visit.state(&bench.exhibition);
    assert_eq!((state.visit_id, state.match_number), (1, 1));
    assert_eq!(
        (state.phase, state.phase_tick, state.actions),
        (Phase::Arriving, 0, 0)
    );
    assert_eq!(
        state.board_milli,
        [
            milli(stage.board.min.x),
            milli(stage.board.min.y),
            milli(stage.board.max.x),
            milli(stage.board.max.y)
        ]
    );
    // Both birds are the visit's from its admission, the crow first, each
    // with its role and the colour it plays.
    let duck_plays_white = bench.exhibition.current().unwrap().bird(Color::White) == Bird::Duck;
    let [crow, duck] = state.actors[..] else {
        panic!("two birds: {:?}", state.actors);
    };
    assert_eq!(
        (crow.bird, duck.bird),
        (ClockChessBird::Crow, ClockChessBird::Duck)
    );
    assert_eq!(
        (crow.white, duck.white),
        (!duck_plays_white, duck_plays_white)
    );
    assert_eq!(
        (crow.pose, duck.pose),
        (ClockChessPose::Arriving, ClockChessPose::Arriving)
    );
    // The duck has the case, and each faces the board from its own side,
    // out of the view. The duck is where the middle of its body is, and
    // the crow where its feet are.
    assert!(duck.carrying && duck.facing_right);
    assert!(!crow.carrying && !crow.facing_right);
    let at = bench.visit.duck().position();
    assert_eq!(duck.position_milli, [milli(at.x), milli(at.y)]);
    let at = bench.visit.crow().position();
    assert_eq!(crow.position_milli, [milli(at.x), milli(at.y)]);
    assert!(crow.position_milli[0] > milli(layout.bounds_max.x));

    // Seated, the duck has the case no longer, the crow stands on the
    // ground in its room, and their poses are the visit's.
    bench.until_play();
    let state = bench.visit.state(&bench.exhibition);
    assert_eq!(state.phase, Phase::Playing);
    let [crow, duck] = state.actors[..] else {
        panic!("two birds: {:?}", state.actors);
    };
    assert_eq!(
        (crow.pose, duck.pose),
        (ClockChessPose::Waiting, ClockChessPose::Waiting)
    );
    assert!(!duck.carrying && duck.facing_right);
    assert!(!crow.carrying && !crow.facing_right);
    let room = stage.room(Side::Right);
    assert!((milli(room.min.x)..milli(room.max.x)).contains(&crow.position_milli[0]));
    assert!((crow.position_milli[1] - milli(stage.ground())).abs() < 100);

    // On their way out the duck carries the case, and each faces the edge
    // it came by.
    assert!(bench.visit.pack(Ending::Next));
    bench.to(Task::Taking);
    let state = bench.visit.state(&bench.exhibition);
    let [crow, duck] = state.actors[..] else {
        panic!("two birds: {:?}", state.actors);
    };
    assert_eq!(state.phase, Phase::Leaving);
    assert_eq!(
        (crow.pose, duck.pose),
        (ClockChessPose::Leaving, ClockChessPose::Leaving)
    );
    assert!(duck.carrying && !duck.facing_right);
    assert!(!crow.carrying && crow.facing_right);
    // Each is among the visit's birds until it has gone, and the visit is
    // not over until both have.
    let mut seen: Vec<Vec<ClockChessBird>> = Vec::new();
    while !bench.visit.done() {
        let state = bench.visit.state(&bench.exhibition);
        let birds: Vec<_> = state.actors.iter().map(|actor| actor.bird).collect();
        if seen.last() != Some(&birds) {
            seen.push(birds);
        }
        bench.tick();
        assert!(bench.ticked < LONGEST, "the visit never left");
    }
    assert_eq!(
        seen,
        [
            vec![ClockChessBird::Crow, ClockChessBird::Duck],
            vec![ClockChessBird::Duck],
            vec![]
        ]
    );

    // The run's next visit has the next number, and plays the same match.
    bench.exhibition.admit();
    let next = Visit::new(stage, layout, &bench.exhibition, &mut bench.world);
    let state = next.state(&bench.exhibition);
    assert_eq!((next.id(), state.visit_id, state.match_number), (2, 2, 1));
}

fn clock(seed: u64) -> ClockState {
    let config = ClockConfig {
        event_profile: ClockEventProfile::Off,
        ..ClockConfig::default()
    };
    let mut state = ClockScenario::init(config, seed);
    let reading = ClockAction::set_reading(
        ClockReading::new(10, 8, 0)
            .unwrap()
            .with_date(crate::ClockDate::new(2026, 9, 16).unwrap()),
    );
    ClockScenario::step(&mut state, &[reading], Duration::ZERO);
    state
}

fn ticks(state: &mut ClockState, count: u64) {
    for _ in 0..count {
        ClockScenario::step(state, &[], TICK);
    }
}

fn entities(state: &ClockState) -> Vec<PhysicsId> {
    let mut ids: Vec<_> = state
        .arena
        .world()
        .map(|world| world.entity_ids().collect())
        .unwrap_or_default();
    ids.sort();
    ids
}

/// A Clock with soil, grass growing in it and a ball resting on the floor,
/// all to the left of the face, residents a visit must leave as it finds
/// them.
fn furnished(seed: u64) -> ClockState {
    let mut state = clock(seed);
    state.admit_soil();
    let soil = state.soil().unwrap();
    let columns = [
        soil.column_at(room_units(-150.0)),
        soil.column_at(room_units(-110.0)),
    ];
    for column in columns {
        state.plant_grass(column).unwrap();
    }
    let ball = state.rolling_arena_ball(4.0, 0.0);
    state.admit_arena_fixture(&[ball]).unwrap();
    ticks(&mut state, 600);
    state
}

#[test]
fn a_visit_leaves_the_arena_and_its_residents_as_it_found_them() {
    let mut reference = furnished(31);
    let mut state = furnished(31);
    let owners = state.arena.owners().to_vec();
    let before = entities(&state);
    assert!(!before.is_empty());

    state.admit_chess_visit().expect("a visit");
    let stage = *state.chess_visit().unwrap().stage();
    // The duck cannot walk in past them, so it comes from the right, and
    // the crow's way is over them.
    let plants = state.plant_areas();
    assert!(!plants.is_empty());
    assert_eq!(stage.duck, Side::Right);
    let flight = stage.way(Side::Left);
    for area in [
        stage.board,
        stage.room(Side::Left),
        stage.room(Side::Right),
        stage.way(Side::Right),
        flight,
    ] {
        assert!(plants.iter().all(|plant| !plant.overlaps(area)));
    }

    // Through the visit its birds and its board are its owner's only
    // bodies, everything else goes on as it would have, and the arena steps
    // once a tick.
    let with = |own: &[PhysicsId]| {
        let mut ids = before.clone();
        ids.extend(own);
        ids.sort();
        ids
    };
    let (mut ticked, mut played) = (0, None);
    let mut seen = std::collections::BTreeSet::new();
    while let Some(visit) = state.chess_visit() {
        // Halfway through the second turn, the first move has arrived and
        // the next bird has yet to reach.
        if visit.phase() == Phase::Playing && visit.ticks() == 3 * Pace::CLOCK.turn / 2 {
            played = Some(ticked);
            assert!(state.pack_chess_visit(Ending::Next) && !state.pack_chess_visit(Ending::Next));
        }
        ticks(&mut state, 1);
        ticks(&mut reference, 1);
        ticked += 1;
        let (now, without) = (state.arena_accounting(), reference.arena_accounting());
        assert_eq!(now.steps, without.steps, "tick {ticked}");
        if let Some(visit) = state.chess_visit() {
            let own: Vec<_> = [BOARD, DUCK, CROW]
                .into_iter()
                .filter(|id| entities(&state).contains(id))
                .collect();
            assert_eq!(entities(&state), with(&own), "tick {ticked}");
            assert_eq!(now.bodies, without.bodies + own.len(), "tick {ticked}");
            assert_eq!(
                now.colliders,
                without.colliders + own.len(),
                "tick {ticked}"
            );
            assert_eq!(state.arena.owners().last(), Some(&arena::Owner::Chess));
            assert_eq!(own.contains(&DUCK), visit.duck().present(), "tick {ticked}");
            assert_eq!(own.contains(&CROW), visit.crow().present(), "tick {ticked}");
            seen.insert(own);
        }
        assert!(ticked < LONGEST, "the visit never left");
    }
    assert!(played.is_some(), "the board was set up");
    assert_eq!(
        seen.into_iter().collect::<Vec<_>>(),
        [
            vec![],
            vec![BOARD, DUCK, CROW],
            vec![DUCK],
            vec![DUCK, CROW]
        ],
        "the birds alone, with their board, the duck alone once the crow \
         has flown out, and neither once it has gone"
    );
    let actions = state.chess().current().unwrap().game().revision().actions;
    assert_eq!(actions, 1);
    assert_eq!(state.arena.owners(), owners);
    assert_eq!(entities(&state), before);
    assert_eq!(entities(&state), entities(&reference));
    assert_eq!(
        state.arena_accounting().bodies,
        reference.arena_accounting().bodies
    );
    assert_eq!(
        state.soil().unwrap().quads(),
        reference.soil().unwrap().quads()
    );
    // On compact-header views lifting the digits reduces overhead shade so
    // plants may sprout extra shoots, but every tissue present without the
    // visit stays intact.
    let plants = state.plant_areas();
    for tissue in reference.plant_areas() {
        assert!(plants.contains(&tissue), "missing plant tissue {tissue:?}");
    }
    assert_eq!(state.arena_fixtures(), reference.arena_fixtures());
    assert!(state.chess_play().is_none() && state.chess_state().is_none());

    // The next visit finds the board's old place free again.
    state.admit_chess_visit().expect("another visit");
    assert_eq!(state.chess_visit().unwrap().stage().board, stage.board);
}

/// Asks for a visit to the board in each way it can be asked for, and
/// checks that each is turned away for `refusal` and changes nothing but
/// the run's record of the refusal.
fn turned_away(state: &mut ClockState, refusal: Refusal) {
    let owners = state.arena.owners().to_vec();
    let accounting = state.arena_accounting();
    let entities = entities(state);
    let current = state.chess().current().cloned();
    let visits = state.chess().visits();
    let event = (state.event_id(), state.event_kind(), state.lifecycle());
    // The run keeps each refusal, with the tick it came in, whichever way
    // the visit was asked for.
    let kept = Some(engine_common::ClockChessRefused {
        tick: state.simulation_tick(),
        refusal: refusal.published(),
    });
    state.chess_refused = None;
    assert_eq!(state.admit_chess_visit(), Err(refusal));
    assert_eq!(state.chess_run_state().last_refusal, kept);
    assert_eq!(state.arena.owners(), owners);
    assert_eq!(entities, self::entities(state));
    assert_eq!(state.chess().current(), current.as_ref());
    assert_eq!(state.chess().visits(), visits);
    assert_eq!(state.arena_accounting(), accounting);
    let now = (state.event_id(), state.event_kind(), state.lifecycle());
    assert_eq!(now, event);
    // Asked for as an event, it is turned away as well.
    state.chess_refused = None;
    ClockScenario::step(
        state,
        &[ClockAction::trigger_event(ClockEventKind::Chess)],
        Duration::ZERO,
    );
    assert_eq!(state.chess_run_state().last_refusal, kept);
    assert_eq!(state.arena.owners(), owners);
    assert_eq!(entities, self::entities(state));
    assert_eq!(state.chess().visits(), visits);
    let now = (state.event_id(), state.event_kind(), state.lifecycle());
    assert_eq!(now, event);
    // A preview of Chess is turned away and told why, and replaces nothing.
    // The visit at the board says what its birds are doing.
    state.chess_refused = None;
    ClockScenario::step(
        state,
        &[ClockAction::preview_event(ClockEventKind::Chess)],
        Duration::ZERO,
    );
    assert_eq!(state.chess_run_state().last_refusal, kept);
    let told = state.event_notice.map(|(notice, _)| notice);
    if refusal == Refusal::Busy {
        assert_eq!(told, Some("The birds are playing chess"));
    } else {
        assert_eq!(told, Some(refusal.notice()));
    }
    assert_eq!(state.arena.owners(), owners);
    assert_eq!(entities, self::entities(state));
    let now = (state.event_id(), state.event_kind(), state.lifecycle());
    assert_eq!(now, event);
}

/// A visit turned away for each reason of its own. The busy contract, in
/// `busy`, turns one away for each other visitor and event.
#[test]
fn a_refused_visit_changes_nothing() {
    // One visit at a time.
    let mut state = clock(41);
    state.admit_chess_visit().unwrap();
    turned_away(&mut state, Refusal::Busy);

    // A view with no room for a legible board.
    let mut state = clock(49);
    state.set_aspect_ratio(0.25);
    turned_away(&mut state, Refusal::Stage(stage::Refusal::TooSmall));

    // Grass all along the floor leaves the duck no way in.
    let mut state = clock(50);
    state.admit_soil();
    let soil = state.soil().unwrap();
    let layout = Layout::new(state.aspect_ratio());
    let columns: Vec<_> = [-0.9, -0.45, 0.0, 0.45, 0.9]
        .iter()
        .map(|share| soil.column_at(layout.bounds_max.x * share))
        .collect();
    for column in columns {
        state.plant_grass(column).unwrap();
    }
    ticks(&mut state, 600);
    turned_away(&mut state, Refusal::Stage(stage::Refusal::NoRoom));
}

/// What of a visit's board and birds is in the arena.
fn own(state: &ClockState) -> Vec<PhysicsId> {
    entities(state)
        .into_iter()
        .filter(|id| [BOARD, DUCK, CROW].contains(id))
        .collect()
}

/// Whether every owner of the arena holds no more of it than its claim.
fn within_claims(state: &ClockState) -> bool {
    state
        .arena_state()
        .claims
        .iter()
        .all(|claim| claim.population.within(claim.budget))
}

/// The number of actions the match in hand has taken.
fn actions_of(state: &ClockState) -> u32 {
    game(state.chess()).revision().actions
}

#[test]
fn nobody_takes_the_chess_birds_over_and_a_player_who_would_join_sends_them_home() {
    use engine_common::ClockChessBird;
    let playing = || {
        let mut state = clock(55);
        state.admit_chess_visit().expect("a visit");
        while state.chess_visit().unwrap().phase() != Phase::Playing {
            ticks(&mut state, 1);
        }
        state
    };
    let (mut state, mut reference) = (playing(), playing());
    // The chess birds are the visit's own: the Clock has no visiting duck
    // and nothing to hand a player, and no crow visits it.
    assert!(state.duck_state().is_none() && state.player_duck_state().is_none());
    assert!(state.player_duck_session().is_none());
    assert!(state.crow_state().is_none() && state.crow_states().is_empty());
    assert!(!state.arena.holds(arena::Owner::Crow));
    let chess = state.chess_state().expect("a visit's state");
    let birds: Vec<_> = chess.actors.iter().map(|actor| actor.bird).collect();
    assert_eq!(birds, [ClockChessBird::Crow, ClockChessBird::Duck]);

    // Input sent as if a player had the first duck moves neither chess
    // bird: the visit goes on as one that nobody tried to join.
    let input = ClockAction::player_duck_input(crate::ClockDuckInput {
        session_id: 1,
        player: 1,
        move_milli: 1000,
        jump: true,
        run: true,
        dive: false,
    });
    for ticked in 1..=600 {
        ClockScenario::step(&mut state, std::slice::from_ref(&input), TICK);
        ticks(&mut reference, 1);
        assert_eq!(
            state.chess_state(),
            reference.chess_state(),
            "tick {ticked}"
        );
        assert!(state.player_duck_session().is_none(), "tick {ticked}");
        assert!(state.crow_state().is_none(), "tick {ticked}");
    }

    // A player who would join sends the birds home, as Next does, and gets
    // no duck while they pack up. Another press, from either player, does
    // no more.
    let told = |state: &ClockState| state.event_notice.map(|(notice, _)| notice);
    for player in [1, 2, 1] {
        let join = ClockAction::toggle_player_duck(player);
        ClockScenario::step(&mut state, &[join], Duration::ZERO);
        assert!(state.player_duck_session().is_none(), "player {player}");
        assert_eq!(
            told(&state),
            Some("The birds are packing up their chess board"),
            "player {player}"
        );
        let packing = state.chess_state().expect("the visit packing up");
        assert_eq!(packing.ending, Some(Ending::Player), "player {player}");
    }
    // A press while the birds pack up for another reason leaves it as it is.
    assert!(reference.pack_chess_visit(Ending::Next));
    let join = ClockAction::toggle_player_duck(1);
    ClockScenario::step(&mut reference, &[join], Duration::ZERO);
    assert!(reference.player_duck_session().is_none());
    assert_eq!(
        told(&reference),
        Some("The birds are packing up their chess board")
    );
    assert_eq!(
        reference.chess_visit().unwrap().ending(),
        Some(Ending::Next)
    );
    // Once they and their board have gone, the run says that they went for
    // the player. Nothing waited for them, and a player's duck comes at the
    // next press.
    let mut ticked = 0;
    while state.chess_visit().is_some() {
        ticks(&mut state, 1);
        ticked += 1;
        assert!(ticked < LONGEST, "the visit never left");
    }
    let departure = state.chess_run_state().last_departure.unwrap();
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::Player, None)
    );
    assert!(state.player_duck_session().is_none());
    let join = ClockAction::toggle_player_duck(1);
    ClockScenario::step(&mut state, &[join], Duration::ZERO);
    assert!(state.player_duck_session().is_some());
    assert!(within_claims(&state));
}

#[test]
fn a_floor_that_goes_from_under_the_duck_ends_the_visit_where_it_stands() {
    // The board stands in the middle of the floor, over the drain, with the
    // birds' rooms and ways on the banks. Whenever the floor goes from under
    // what the duck stands on or walks along, the duck could neither stay
    // nor take the board away, and the visit is over before its birds steer
    // again. It leaves nothing of its own behind, and the match keeps its
    // moves. The floor opens its drain, or goes altogether. Nothing of the
    // Clock's takes the floor while the birds are there, but the visit does
    // not count on that.
    let layout = Layout::new(800.0 / 480.0);
    let whole = closed_floor();
    let banks: Vec<_> = crate::floor::test_drain(layout).slabs().collect();
    let moments = [
        "walking in",
        "playing",
        "putting the pieces away",
        "carrying the case out",
    ];
    for (index, moment) in moments.into_iter().enumerate() {
        for (floor, support) in [("an open drain", &banks[..]), ("no floor", &[][..])] {
            let mut bench = Bench::new(70 + index as u64);
            let stage = *bench.visit.stage();
            let drain = layout.drain_half_width();
            assert!(stage.board.min.x < -drain && drain < stage.board.max.x);
            loop {
                let visit = &bench.visit;
                let played =
                    visit.phase() == Phase::Playing && visit.ticks() >= 2 * Pace::CLOCK.turn;
                let there = match index {
                    0 => visit.duck().task() == Task::Bringing && bench.ticked >= 60,
                    1 => played,
                    2 => visit.phase() == Phase::Clearing,
                    _ => visit.duck().task() == Task::Taking,
                };
                if there {
                    break;
                }
                if played {
                    bench.visit.pack(Ending::Next);
                }
                bench.tick_with(&whole, &[]);
                assert!(bench.ticked < LONGEST, "{moment}: never came");
            }
            let actions = game(&bench.exhibition).revision().actions;
            bench.tick_with(support, &[]);
            let what = format!("{moment}, {floor}");
            if support == &banks[..] && index == 3 {
                // Carrying the case out, the duck is done with the board's
                // place, and its own way is on a bank. It walks on out.
                assert_eq!(bench.visit.trouble(), None, "{what}");
                while !bench.visit.done() {
                    bench.tick_with(support, &[]);
                    assert!(bench.ticked < LONGEST, "{what}: never left");
                }
                assert!(!bench.visit.abandoned(), "{what}");
            } else {
                assert!(bench.visit.done(), "{what}");
                assert!(bench.visit.abandoned(), "{what}");
                // It ended where it stood for its floor, and had gone for
                // that unless it was packing up already.
                let departure = bench.visit.departure(7, None);
                let ending = if index < 2 {
                    Ending::Floor
                } else {
                    Ending::Next
                };
                assert_eq!(
                    (departure.ending, departure.cut_short),
                    (ending, Some(Ending::Floor)),
                    "{what}"
                );
            }
            assert_eq!(bench.owned(), [], "{what}");
            let now = game(&bench.exhibition).revision().actions;
            assert_eq!(now, actions, "{what}");
        }
    }
}

#[test]
fn a_floor_that_goes_from_under_the_crow_alone_sends_it_out_and_the_board_is_packed_up() {
    let mut bench = Bench::new(13);
    bench.until_play();
    let stage = *bench.visit.stage();
    // While the floor holds the stage up, the birds play on.
    let whole = closed_floor();
    for _ in 0..3 * LOOK_TICKS {
        bench.tick_with(&whole, &[]);
    }
    assert_eq!(bench.visit.trouble(), None);
    assert_eq!(bench.visit.phase(), Phase::Playing);

    // The floor goes from under the crow's room, and stays under the board
    // and the duck's room and way. The crow flies out at once, and the duck
    // packs the board up and takes it away. Nothing more is played.
    let (min, max) = whole[0];
    let left = match stage.duck {
        Side::Left => [(min, Vec2::new(stage.board.max.x, max.y))],
        Side::Right => [(Vec2::new(stage.board.min.x, min.y), max)],
    };
    let actions = game(&bench.exhibition).revision().actions;
    bench.tick_with(&left, &[]);
    assert_eq!(bench.visit.trouble(), Some(Trouble::CrowFloor));
    assert_eq!(bench.visit.ending(), Some(Ending::CrowFloor));
    assert_eq!(bench.visit.crow().task(), crow::Task::Going);
    while !bench.visit.done() {
        let event = bench.tick_with(&left, &[]);
        assert!(!matches!(event, Some(Event::Reach { .. })), "{event:?}");
        assert!(bench.ticked < LONGEST, "the visit never left");
    }
    assert!(!bench.visit.abandoned());
    assert_eq!(bench.visit.trouble(), Some(Trouble::CrowFloor));
    assert_eq!(bench.owned(), []);
    assert_eq!(game(&bench.exhibition).revision().actions, actions);
}

#[test]
fn what_stays_on_the_stage_has_the_visit_pack_up_and_what_passes_does_not() {
    let floor = closed_floor();
    let mut bench = Bench::new(14);
    bench.until_play();
    let stage = *bench.visit.stage();
    // High in the crow's room, over its head.
    let room = stage.room(stage.duck.other());
    let at = Vec2::new(room.center().x, room.max.y - room_units(2.0));

    // A body in the room at one look, and gone by the next, leaves the
    // birds playing.
    while !bench.visit.looks_now() {
        bench.tick_with(&floor, &[]);
    }
    stand_a_box(&mut bench.world, at, room_units(3.0));
    bench.tick_with(&floor, &[]);
    take_the_box(&mut bench.world);
    for _ in 0..3 * LOOK_TICKS {
        bench.tick_with(&floor, &[]);
    }
    assert_eq!(bench.visit.trouble(), None);
    assert_eq!(bench.visit.phase(), Phase::Playing);

    // One that stays there for two looks in a row has the visit pack up:
    // the duck puts the board away and takes it out, and the crow flies out.
    stand_a_box(&mut bench.world, at, room_units(3.0));
    let mut waited = 0;
    while bench.visit.trouble().is_none() {
        bench.tick_with(&floor, &[]);
        waited += 1;
        assert!(waited <= 2 * LOOK_TICKS, "{waited} ticks");
    }
    assert_eq!(bench.visit.trouble(), Some(Trouble::Taken));
    assert_eq!(bench.visit.ending(), Some(Ending::Taken));
    assert!(waited > LOOK_TICKS, "{waited} ticks");
    take_the_box(&mut bench.world);
    let actions = game(&bench.exhibition).revision().actions;
    let mut cleared = false;
    while !bench.visit.done() {
        let event = bench.tick_with(&floor, &[]);
        assert!(!matches!(event, Some(Event::Reach { .. })), "{event:?}");
        cleared |= bench.visit.phase() == Phase::Clearing;
        assert!(bench.ticked < LONGEST, "the visit never left");
    }
    assert!(cleared && !bench.visit.abandoned());
    assert_eq!(game(&bench.exhibition).revision().actions, actions);

    // So does a plant that has grown into the duck's room.
    let mut bench = Bench::new(15);
    bench.until_play();
    let room = bench.visit.stage().room(bench.visit.stage().duck);
    let plant = Area::new(room.min, room.min + Vec2::new(2.0, 6.0));
    let mut waited = 0;
    while bench.visit.trouble().is_none() {
        bench.tick_with(&floor, &[plant]);
        waited += 1;
        assert!(waited <= 2 * LOOK_TICKS, "{waited} ticks");
    }
    assert_eq!(bench.visit.trouble(), Some(Trouble::Taken));
}

/// Whether both of the visit's birds are at their seats.
fn seated(visit: &Visit) -> bool {
    visit.crow().task() == crow::Task::Seated && visit.duck().task() == Task::Seated
}

#[test]
fn a_visit_plays_until_9_minutes_50_seconds_in_and_is_gone_within_its_ten_minutes() {
    let turn = Pace::CLOCK.turn;
    let reading = |minute| ClockAction::set_reading(ClockReading::new(10, minute, 0).unwrap());
    for aspect_ratio in [800.0 / 480.0, 1024.0 / 768.0, 480.0 / 800.0, 1280.0 / 720.0] {
        let view = format!("{aspect_ratio:.3}");
        let config = ClockConfig {
            event_profile: ClockEventProfile::Off,
            aspect_ratio,
            ..ClockConfig::default()
        };
        let mut state = ClockScenario::init(config, 71);
        ClockScenario::step(&mut state, &[reading(8)], Duration::ZERO);
        state.admit_chess_visit().expect("a visit");
        let (mut ready, mut packed, mut acted) = (None, None, Vec::new());
        let (mut held, mut lasted, mut skipped) = (false, 0, 0);
        while let Some(visit) = state.chess_visit() {
            let age = visit.age();
            assert!(!visit.abandoned(), "{view}: tick {age}");
            if visit.phase() == Phase::Playing && seated(visit) {
                ready.get_or_insert(age);
            }
            if visit.packing() {
                packed.get_or_insert(age);
            }
            // Each move at the age the visit would have had, had it skipped
            // none of its play.
            if actions_of(&state) as usize > acted.len() {
                acted.push(age - skipped);
            }
            // Steps that take no time, as when the host hands the Clock a
            // reading, hold the visit where it is, its first move on its
            // way and all.
            if !held && visit.moving.is_some() {
                held = true;
                let before = state.chess_state();
                ClockScenario::step(&mut state, &[reading(9)], Duration::ZERO);
                for _ in 0..FIXED_HZ * 10 {
                    ClockScenario::step(&mut state, &[], Duration::ZERO);
                }
                assert_eq!(state.chess_state(), before, "{view}");
                assert_eq!(state.chess_visit().unwrap().age(), age, "{view}");
            }
            // After two moves the visit skips whole turns, to three turns
            // before it packs up.
            if skipped == 0 && acted.len() == 2 {
                skipped = (PACK_TICKS - age) / turn * turn - 3 * turn;
                let visit = state.chess_visit.as_mut().unwrap();
                visit.skip_to(age + skipped);
            }
            ticks(&mut state, 1);
            lasted = age + 1;
        }
        assert!(held, "{view}");
        // The birds were ready to play within the visit's first ten
        // seconds, and moved every three seconds from then until it packed
        // up, 9 minutes 50 seconds in. No move was hurried, and none begun
        // after.
        let ready = ready.expect("the birds played");
        assert!(ready < SETUP_TICKS, "{view}: ready at {ready}");
        assert!(acted[0] - ready <= turn, "{view}: {acted:?}");
        assert!(
            acted.windows(2).all(|pair| pair[1] - pair[0] == turn),
            "{view}: {acted:?}"
        );
        assert_eq!(packed, Some(PACK_TICKS), "{view}");
        let last = *acted.last().unwrap() + skipped;
        assert!(PACK_TICKS - turn < last && last <= PACK_TICKS, "{view}");
        // Its board and birds had gone within its ten minutes, and the
        // arena kept nothing of it. The run says it went because its time
        // was up.
        assert!(lasted <= VISIT_TICKS, "{view}: {lasted} ticks");
        assert!(!state.arena.holds(arena::Owner::Chess), "{view}");
        let departure = state.chess_run_state().last_departure.unwrap();
        assert_eq!(departure.elapsed_ticks, lasted, "{view}");
        assert_eq!(
            (departure.ending, departure.cut_short),
            (Ending::TimeUp, None),
            "{view}"
        );

        // The game was left as it stood, for the next visit to go on with.
        let left = state.chess().current().unwrap().clone();
        assert_eq!(left.game().outcome(), None, "{view}");
        assert_eq!(left.game().revision().actions as usize, acted.len());
        state.admit_chess_visit().expect("the next visit");
        assert_eq!(state.chess().current(), Some(&left), "{view}");
        assert_eq!(state.chess_state().unwrap().actions as usize, acted.len());
    }
}

#[test]
fn a_visit_still_there_when_its_ten_minutes_are_up_is_over_where_it_stands() {
    let mut reference = furnished(37);
    let mut state = furnished(37);
    let owners = state.arena.owners().to_vec();
    let accounting = state.arena_accounting();
    state.admit_chess_visit().expect("a visit");
    // The visit packs up after its first move, and its time is made to run
    // out as the duck steps up to the case.
    while !state
        .chess_visit()
        .is_some_and(|visit| visit.duck().task() == Task::Fetching)
    {
        if actions_of(&state) == 1 {
            state.pack_chess_visit(Ending::Next);
        }
        ticks(&mut state, 1);
        ticks(&mut reference, 1);
    }
    assert_eq!(own(&state), [BOARD, DUCK, CROW]);
    state.chess_visit.as_mut().unwrap().age = VISIT_TICKS;
    ticks(&mut state, 1);
    ticks(&mut reference, 1);
    // Its board and birds left the arena before its next step, and the
    // visit with them, once. Nothing else changed. The run says it had gone
    // for Next, and ended where it stood when its time ran out.
    assert!(state.chess_visit().is_none());
    let departure = state.chess_run_state().last_departure.unwrap();
    assert_eq!(
        (departure.ending, departure.cut_short),
        (Ending::Next, Some(Ending::OutOfTime))
    );
    assert_eq!(departure.tick, state.simulation_tick());
    assert_eq!(state.arena.owners(), owners);
    assert_eq!(entities(&state), entities(&reference));
    let now = state.arena_accounting();
    assert_eq!(now.steps, reference.arena_accounting().steps);
    assert_eq!(
        (now.granted, now.released),
        (accounting.granted + 1, accounting.released + 1)
    );
    assert_eq!(actions_of(&state), 1);

    // The run goes on as one that had no visit, its residents as they were,
    // and the match as the visit left it, for the next to go on with.
    for tick in 1..=600 {
        ticks(&mut state, 1);
        ticks(&mut reference, 1);
        assert_eq!(entities(&state), entities(&reference), "tick {tick}");
        let (now, without) = (state.arena_accounting(), reference.arena_accounting());
        assert_eq!(now.steps, without.steps, "tick {tick}");
        assert_eq!(now.bodies, without.bodies, "tick {tick}");
        let owners = reference.arena.owners();
        assert_eq!(state.arena.owners(), owners, "tick {tick}");
    }
    assert_eq!(
        state.soil().unwrap().quads(),
        reference.soil().unwrap().quads()
    );
    // On compact-header views lifting the digits reduces overhead shade so
    // plants may sprout extra shoots, but every tissue present without the
    // visit stays intact.
    let plants = state.plant_areas();
    for tissue in reference.plant_areas() {
        assert!(plants.contains(&tissue), "missing plant tissue {tissue:?}");
    }
    assert_eq!(state.arena_fixtures(), reference.arena_fixtures());
    assert!(within_claims(&state));
    assert_eq!(state.chess().current().unwrap().number(), 1);
}

#[test]
fn visits_asked_for_one_after_another_go_on_with_the_match_and_the_run_keeps_their_record() {
    use engine_common::{ClockChessColor, ClockChessDeparture, ClockChessRefused};
    let config = |aspect_ratio| ClockConfig {
        event_profile: ClockEventProfile::Off,
        aspect_ratio,
        ..ClockConfig::default()
    };
    let trigger = ClockAction::trigger_event(ClockEventKind::Chess);
    let ask = |state: &mut ClockState| {
        ClockScenario::step(state, std::slice::from_ref(&trigger), Duration::ZERO);
    };
    let hear_the_time = |state: &mut ClockState| {
        let reading = ClockAction::set_reading(ClockReading::new(10, 8, 0).unwrap());
        ClockScenario::step(state, &[reading], Duration::ZERO);
    };
    let mut state = ClockScenario::init(config(800.0 / 480.0), 61);
    // A run that has had no visit has no match and nothing to say of one.
    let run = state.chess_run_state();
    assert_eq!(run.visits, 0);
    assert!(run.current_match.is_none() && run.last_departure.is_none());
    assert!(run.last_refusal.is_none());
    // Nothing comes before the Clock has heard the time, which is no
    // reason of the visit's own.
    ask(&mut state);
    assert!(state.chess_visit().is_none() && state.chess().current().is_none());
    assert!(state.chess_run_state().last_refusal.is_none());
    hear_the_time(&mut state);

    // Each visit stays until it packs up by itself, 9 minutes 50 seconds in,
    // skipping whole turns of its play from its first move to three turns
    // before then. The next goes on with the same match from there, once the
    // event slot has cooled down after the last. Between visits the run
    // keeps the match as it was left and how the last visit went.
    let turn = Pace::CLOCK.turn;
    let side = |color| match color {
        Color::White => ClockChessColor::White,
        Color::Black => ClockChessColor::Black,
    };
    let mut sides = Vec::new();
    let mut lengths = Vec::new();
    let mut actions = 0;
    for visit in 1..=2u64 {
        let mut cooled = 0;
        while !state.can_trigger_event() {
            ticks(&mut state, 1);
            cooled += 1;
            assert!(
                cooled < LONGEST,
                "visit {visit}: the slot never cooled down"
            );
        }
        assert!(state.chess_state().is_none(), "visit {visit}");
        assert!(!state.arena.holds(arena::Owner::Chess), "visit {visit}");
        ask(&mut state);
        let admitted = state.chess_visit().expect("the visit asked for");
        assert_eq!((admitted.phase(), admitted.ticks()), (Phase::Arriving, 0));
        assert_eq!(admitted.id(), visit);
        sides.push(admitted.side(Color::White));
        let run = state.chess_run_state();
        assert_eq!(run.visits, visit);
        let current = run.current_match.expect("the match in hand");
        assert_eq!(
            (current.number, current.actions),
            (1, actions),
            "visit {visit}"
        );
        let (mut stepped, mut lasted, mut packed, mut skipped) = (0, 0, None, false);
        while let Some(ongoing) = state.chess_visit() {
            assert!(stepped < LONGEST, "the visit never left");
            let age = ongoing.age();
            if ongoing.packing() {
                packed.get_or_insert(age);
            }
            if !skipped && actions_of(&state) > actions {
                skipped = true;
                let skip = (PACK_TICKS - age) / turn * turn - 3 * turn;
                state.chess_visit.as_mut().unwrap().skip_to(age + skip);
            }
            ticks(&mut state, 1);
            stepped += 1;
            lasted = age + 1;
        }
        assert_eq!(packed, Some(PACK_TICKS), "visit {visit}");
        assert!(lasted <= VISIT_TICKS, "visit {visit}: {lasted} ticks");
        lengths.push(lasted);
        let run = state.chess_run_state();
        assert_eq!(
            run.last_departure,
            Some(ClockChessDeparture {
                visit_id: visit,
                tick: state.simulation_tick(),
                elapsed_ticks: lasted,
                ending: Ending::TimeUp,
                cut_short: None,
            }),
            "visit {visit}"
        );
        let game = state.chess().current().unwrap().game();
        let left = run.current_match.expect("the match in hand");
        assert!(left.actions > actions, "visit {visit}");
        actions = left.actions;
        assert_eq!(left.actions, game.revision().actions);
        assert_eq!(left.move_number, game.position().fullmove_number());
        assert_eq!(left.side_to_move, side(game.position().side_to_move()));
        let last = game.moves().last().map(ToString::to_string);
        assert!(last.is_some() && left.last_move == last, "visit {visit}");
        assert_eq!(left.result, None, "visit {visit}");
        assert!(run.last_refusal.is_none(), "visit {visit}");
    }
    assert!(sides.iter().all(|side| *side == sides[0]), "{sides:?}");
    assert!(
        lengths.iter().all(|length| *length == lengths[0]),
        "{lengths:?}"
    );

    // In a view with no room for the board no visit comes, however often
    // it is asked for, and the arena is asked nothing. The run keeps the
    // last refusal, with the tick it came in.
    let mut state = ClockScenario::init(config(0.25), 62);
    hear_the_time(&mut state);
    let refused = state.arena_accounting().refused;
    for _ in 0..3 {
        ask(&mut state);
        ticks(&mut state, 60);
    }
    ask(&mut state);
    assert!(state.chess_visit().is_none() && state.chess().current().is_none());
    assert_eq!(state.arena_accounting().refused, refused);
    let run = state.chess_run_state();
    assert_eq!(
        run.last_refusal,
        Some(ClockChessRefused {
            tick: state.simulation_tick(),
            refusal: engine_common::ClockChessRefusal::TooSmall,
        })
    );
    assert_eq!(run.visits, 0);
}
