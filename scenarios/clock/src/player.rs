//! One duck visit owns its course/panels independently of the timed scheduler.
//! Player input is a command source, not a different actor or physics world.
use super::*;
use arena::Owner;
use engine_common::brain_controls::CreatureControls;
use events::duck::{DuckEvent, DuckView};

/// A complete setpoint, guarded against another controller or an old visit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockDuckInput {
    pub session_id: u64,
    pub player: u8,
    /// Screen-relative horizontal intent in -1000..=1000.
    pub move_milli: i16,
    pub jump: bool,
    pub run: bool,
    /// Down intent: release a ledge, otherwise dive while swimming.
    pub dive: bool,
}

impl From<ClockDuckInput> for CreatureControls {
    fn from(input: ClockDuckInput) -> Self {
        Self {
            move_milli: input.move_milli,
            jump: input.jump,
            run: input.run,
            dive: input.dive,
        }
    }
}

impl ClockDuckInput {
    pub(super) fn decode(payload: &[u8]) -> Option<Self> {
        let input = Self {
            player: payload[0],
            session_id: u64::from_le_bytes(payload[1..9].try_into().ok()?),
            move_milli: i16::from_le_bytes(payload[9..11].try_into().ok()?),
            jump: payload[11] == 1,
            run: payload[12] == 1,
            dive: payload[13] == 1,
        };
        ((1..=2).contains(&input.player)
            && (-1000..=1000).contains(&input.move_milli)
            && payload[11..14].iter().all(|flag| *flag <= 1))
        .then_some(input)
    }
}

impl ClockAction {
    pub fn toggle_player_duck(player: u8) -> Action {
        let mut payload = CLOCK_ACTION_VERSION.to_le_bytes().to_vec();
        payload.push(player);
        Action::scenario(CLOCK_ACTION_TOGGLE_PLAYER_DUCK, payload)
    }

    pub fn player_duck_input(input: ClockDuckInput) -> Action {
        let mut payload = CLOCK_ACTION_VERSION.to_le_bytes().to_vec();
        payload.push(input.player);
        payload.extend_from_slice(&input.session_id.to_le_bytes());
        payload.extend_from_slice(&input.move_milli.to_le_bytes());
        payload.push(u8::from(input.jump));
        payload.push(u8::from(input.run));
        payload.push(u8::from(input.dive));
        Action::scenario(CLOCK_ACTION_PLAYER_DUCK_INPUT, payload)
    }
}

impl ClockState {
    pub fn has_duck_visit(&self) -> bool {
        self.duck_visit.is_some()
    }

    pub fn player_duck_session(&self) -> Option<(u64, u8)> {
        self.duck_visit.as_ref()?.player_session()
    }

    pub fn player_duck_state(&self) -> Option<engine_common::ClockPlayerDuckState> {
        self.duck_scene()?.player_diagnostics()
    }

    pub fn automatic_events_suspended(&self) -> bool {
        (self.duck_visit.is_some() || self.crow_visit.is_some() || self.spider_visit.is_some())
            && !ClockEventKind::ALL
                .into_iter()
                .any(|kind| self.config.events.enabled(kind) && !self.event_blocked(kind))
    }

    pub fn event_blocked_by_player(&self, kind: ClockEventKind) -> bool {
        self.player_duck_session().is_some() && self.event_blocked_by_duck(kind)
    }

    pub fn event_blocked_by_duck(&self, kind: ClockEventKind) -> bool {
        self.duck_visit.is_some()
            && (matches!(
                kind,
                ClockEventKind::Duck
                    | ClockEventKind::Tanks
                    | ClockEventKind::Chess
                    | ClockEventKind::Cocoa
                    | ClockEventKind::Santa
                    | ClockEventKind::Life
                    | ClockEventKind::CountingSheep
                    | ClockEventKind::Calendar
            ) || (kind == ClockEventKind::Meltdown
                && self.config.water_lab != ClockWaterLab::Off))
    }

    pub(super) fn sync_event_schedule(&mut self) {
        // Filter the runtime schedule, never the user's saved preferences.
        let enabled = |kind| self.config.events.enabled(kind) && !self.event_blocked(kind);
        let effective = ClockEvents {
            falling: enabled(ClockEventKind::Falling),
            color_cycle: enabled(ClockEventKind::ColorCycle),
            meltdown: enabled(ClockEventKind::Meltdown),
            duck: enabled(ClockEventKind::Duck),
            marquee: enabled(ClockEventKind::Marquee),
            digit_slide: enabled(ClockEventKind::DigitSlide),
            rain: enabled(ClockEventKind::Rain),
            crow: enabled(ClockEventKind::Crow),
            explosion: enabled(ClockEventKind::Explosion),
            aquarium: enabled(ClockEventKind::Aquarium),
            cell_swap: enabled(ClockEventKind::CellSwap),
            grass: enabled(ClockEventKind::Grass),
            slot_machine: enabled(ClockEventKind::SlotMachine),
            spider: enabled(ClockEventKind::Spider),
            coins: enabled(ClockEventKind::Coins),
            tanks: enabled(ClockEventKind::Tanks),
            chess: enabled(ClockEventKind::Chess),
            snow: enabled(ClockEventKind::Snow),
            evergreen: enabled(ClockEventKind::Evergreen),
            cocoa: enabled(ClockEventKind::Cocoa),
            life: enabled(ClockEventKind::Life),
            santa: enabled(ClockEventKind::Santa),
            new_year: enabled(ClockEventKind::NewYear),
            counting_sheep: enabled(ClockEventKind::CountingSheep),
            calendar: enabled(ClockEventKind::Calendar),
            night_sky: enabled(ClockEventKind::NightSky),
        };
        self.schedule
            .configure(self.config.event_profile, effective);
    }

    /// The live visit, read together with the arena it moves in.
    pub(crate) fn duck_scene(&self) -> Option<DuckView<'_>> {
        let duck = self.duck_visit.as_deref()?;
        Some(DuckView::new(duck, self.arena.held(Owner::Visit)))
    }

    pub(super) fn toggle_player_duck(&mut self, player: u8) {
        // A player's duck is the room's own business, so it comes and goes
        // whether or not the clock knows the time.
        if !self.heard_the_time()
            || self.life_active()
            || self.sheep_active()
            || self.calendar_active()
        {
            return;
        }
        if self.event_kind() == Some(ClockEventKind::Tanks) {
            self.event_notice = Some(("Tanks is using the arena", self.schedule.tick + 120));
            return;
        }
        // The birds at the chess board make room for a player: they pack up
        // and go, as for Next. The player joins with a press once they and
        // their board have gone, so nothing waits in a queue, and no player
        // takes either bird over.
        if self.chess_visit.is_some() {
            self.pack_chess_visit(chess::Ending::Player);
            self.event_notice = self
                .chess_notice()
                .map(|notice| (notice, self.schedule.tick + 2 * u64::from(FIXED_HZ)));
            return;
        }
        self.stop_playing(player);
        if self.take_over_duck(player) || self.player_duck_session().is_some() {
            return;
        }
        // A new animal waits for the spider, as the spider waits for a duck.
        if self.spider_visit.is_some() {
            self.event_notice = Some((
                "Spider is visiting",
                self.schedule.tick + 2 * u64::from(FIXED_HZ),
            ));
            return;
        }
        // A joining player's visit claims the arena, and brings a standalone
        // event it joins into it. The arena refuses before anything changes.
        let owners = self.player_visit_owners();
        if let Err(unavailable) = self.arena.admit(&owners) {
            self.event_notice = Some((
                unavailable.notice(),
                self.schedule.tick + 2 * u64::from(FIXED_HZ),
            ));
            return;
        }
        self.bring_player_duck(player);
    }

    /// What playing as the duck from `seat` would do now, or why it can't
    /// happen. Unlike the toggle, it never sends the chess birds home nor
    /// dismisses the seat's own duck. It changes nothing.
    pub(crate) fn play_duck_outlook(&self, seat: u8) -> ActivityOutlook {
        use crate::{ActivityOutcome as Outcome, ActivityRefusal as Refusal};
        if !self.heard_the_time() {
            return ActivityOutlook::Refused(Refusal::NoTime);
        }
        if self.calendar_active() {
            return ActivityOutlook::Refused(Refusal::Calendar(
                engine_common::ClockCalendarBlock::Active,
            ));
        }
        if self.life_active() {
            return ActivityOutlook::Refused(Refusal::Life);
        }
        if self.sheep_active() {
            return ActivityOutlook::Refused(Refusal::Sheep);
        }
        if self.event_kind() == Some(ClockEventKind::Tanks) {
            return ActivityOutlook::Refused(Refusal::Tanks);
        }
        if let Some(visit) = &self.chess_visit {
            return ActivityOutlook::Refused(Refusal::ChessVisit {
                packing: visit.packing(),
            });
        }
        if let Some(duck) = &self.duck_visit {
            match duck.player_session() {
                Some((_, owner)) if owner != seat => {
                    return ActivityOutlook::Refused(Refusal::PlayerDuck(owner));
                }
                Some(_) if duck.phase == EventPhase::Resetting => {
                    return ActivityOutlook::Refused(Refusal::Leaving);
                }
                Some(_) => return ActivityOutlook::Ready(Outcome::Current),
                None if duck.can_take_control() => {
                    return ActivityOutlook::Ready(Outcome::TakeControl);
                }
                // An automatic duck already fading out goes, and the seat's
                // own comes in.
                None => {}
            }
        }
        if self.spider_visit.is_some() {
            return ActivityOutlook::Refused(Refusal::SpiderVisiting);
        }
        if let Err(unavailable) = self.arena.admissible(&self.player_visit_owners()) {
            return ActivityOutlook::Refused(Refusal::Arena(unavailable));
        }
        let Some(event) = &self.active_event else {
            return ActivityOutlook::Ready(Outcome::Start);
        };
        // A fading automatic duck leaves its terrain to an event that leases
        // the visit's arena, and the player's duck takes it up.
        let vacant = self.arena.vacant.is_some()
            || (self.duck_visit.is_some() && event.leases_visit_arena());
        let kind = event.kind();
        ActivityOutlook::Ready(
            if vacant
                || event.joins_into_arena()
                || matches!(kind, ClockEventKind::Rain | ClockEventKind::NightSky)
            {
                Outcome::Join(kind)
            } else if EVENT_CATALOG[kind as usize].uses_floor() {
                Outcome::Replace(kind)
            } else {
                Outcome::Start
            },
        )
    }

    /// What stopping play from `seat` would do now, or why it can't happen.
    pub(crate) fn stop_playing_outlook(&self, seat: u8) -> ActivityOutlook {
        use crate::{ActivityOutcome as Outcome, ActivityRefusal as Refusal};
        match &self.duck_visit {
            Some(duck)
                if duck
                    .player_session()
                    .is_some_and(|(_, owner)| owner == seat) =>
            {
                if duck.phase == EventPhase::Resetting {
                    ActivityOutlook::Refused(Refusal::Leaving)
                } else {
                    ActivityOutlook::Ready(Outcome::Release)
                }
            }
            _ => ActivityOutlook::Refused(Refusal::NotPlaying(seat)),
        }
    }

    /// Plays as the duck from `seat`, doing what its outlook said: nothing
    /// for the seat's own duck, or taking over the visiting duck, or
    /// bringing one in.
    pub(crate) fn play_duck(&mut self, seat: u8, outcome: crate::ActivityOutcome) {
        use crate::ActivityOutcome as Outcome;
        match outcome {
            Outcome::Current => {}
            Outcome::TakeControl => {
                let taken = self.take_over_duck(seat);
                debug_assert!(taken, "the outlook found a duck to take over");
            }
            _ => {
                debug_assert!(
                    self.arena.admissible(&self.player_visit_owners()).is_ok(),
                    "the outlook asked the arena"
                );
                let done = self.bring_player_duck(seat);
                debug_assert_eq!(done, outcome, "the outlook said what the duck would do");
            }
        }
    }

    /// The seat's duck leaves, as a dismissed duck does, if the seat plays
    /// it.
    pub(crate) fn stop_playing(&mut self, seat: u8) {
        if let Some(duck) = &mut self.duck_visit
            && duck
                .player_session()
                .is_some_and(|(_, owner)| owner == seat)
        {
            duck.dismiss_player(self.arena.held_mut(Owner::Visit));
        }
    }

    /// `seat` takes over the visiting automatic duck, if there is one it
    /// can: the same duck, on the same course.
    fn take_over_duck(&mut self, seat: u8) -> bool {
        let session = self.player_duck_sequence + 1;
        let Some(duck) = &mut self.duck_visit else {
            return false;
        };
        if !duck.take_control(self.arena.held_mut(Owner::Visit), session, seat) {
            return false;
        }
        self.player_duck_sequence = session;
        self.schedule.retire(ClockEventKind::Duck);
        self.announce_player(seat);
        true
    }

    /// The arena's owners once a player's visit comes in: the visit, and a
    /// standalone event it joins, which it brings into the arena.
    fn player_visit_owners(&self) -> Vec<Owner> {
        let mut owners = self.arena_owners();
        owners.push(Owner::Visit);
        if let Some(event) = &self.active_event
            && event.joins_into_arena()
        {
            owners.push(Owner::Event(event.kind()));
        }
        owners
    }

    /// Brings in a duck for `seat`, once the arena has admitted it: into
    /// the event under way where it can join, or in place of a floor event
    /// it can't, or beside the rest. Says which it did.
    fn bring_player_duck(&mut self, player: u8) -> crate::ActivityOutcome {
        use crate::ActivityOutcome as Outcome;
        // An automatic actor already fading out is gone. Retain an event's
        // leased arena, then let the usual join path create a fresh visit.
        self.finish_duck_visit();
        let session = self.player_duck_sequence + 1;
        let layout = Layout::new(self.aspect_ratio());
        let seed = self.player_seed.wrapping_add(session);
        if let Some(event) = &mut self.active_event
            && let Some(duck) = event.join_arena(&mut self.arena, layout, seed, session, player)
        {
            let joined = Outcome::Join(event.kind());
            self.player_duck_sequence += 1;
            self.floor.acquire_visit();
            self.duck_visit = Some(duck);
            self.sync_event_schedule();
            return joined;
        }
        let mut outcome = Outcome::Start;
        if let Some(kind @ (ClockEventKind::Rain | ClockEventKind::NightSky)) = self.event_kind() {
            outcome = Outcome::Join(kind);
        } else if let Some(kind) = self
            .event_kind()
            .filter(|kind| EVENT_CATALOG[*kind as usize].uses_floor())
        {
            self.finish_event();
            outcome = Outcome::Replace(kind);
        }
        self.player_duck_sequence += 1;
        self.floor.acquire_visit();
        assert!(
            !self.arena.holds(Owner::Visit),
            "one visit holds the arena at a time"
        );
        let duck = if let Some(ActiveEvent::Rain(rain)) = &mut self.active_event
            && let Some(floor) = rain.responsive_floor().cloned()
        {
            let motion = rain.join_player();
            let mut duck = DuckEvent::new_responsive_player(
                layout,
                seed,
                self.player_duck_sequence,
                player,
                rain.facing,
                floor,
            );
            if let Some(motion) = motion {
                duck.adopt_passive_actor(&mut self.arena, motion);
            }
            duck
        } else {
            let mut duck = DuckEvent::new_player(
                layout,
                seed,
                self.config.duck_course_pattern,
                self.player_duck_sequence,
                player,
            );
            if let Some(ActiveEvent::Rain(rain)) = &self.active_event
                && let Some(geometry) = rain.course()
            {
                duck.adopt_course(geometry);
            }
            duck
        };
        self.duck_visit = Some(Box::new(duck));
        self.sync_event_schedule();
        self.announce_player(player);
        outcome
    }

    fn announce_player(&mut self, player: u8) {
        self.event_notice = Some((
            if player == 1 {
                "Player 1 duck"
            } else {
                "Player 2 duck"
            },
            self.schedule.tick + 2 * u64::from(FIXED_HZ),
        ));
    }

    pub(super) fn apply_player_duck_input(&mut self, input: ClockDuckInput) {
        if let Some(duck) = &mut self.duck_visit
            && duck.player_session() == Some((input.session_id, input.player))
        {
            duck.set_controls(input.into());
        }
    }

    pub(super) fn finish_duck_visit(&mut self) {
        if let Some(mut duck) = self.duck_visit.take() {
            if let Some(departure) = duck.take_forced_end_departure() {
                self.pending_duck_departures.push(departure);
            }
            self.schedule.retire(ClockEventKind::Duck);
            if let Some(event) = &self.active_event
                && event.leases_visit_arena()
            {
                duck.leave_arena(&mut self.arena);
            } else {
                // Unless an event still holds it, the arena leaves with its visit.
                self.arena.release(Owner::Visit);
            }
            self.floor.release_visit();
            self.sync_event_schedule();
        }
    }
}
