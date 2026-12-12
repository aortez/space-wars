//! The scenario owns presentation and time in play. A station action is a
//! proposal until the client returns a committed, validated match.
use super::*;
use engine_chess_save::station::{Entry, Match, Play, Tip, Turn as NetworkTurn};

#[derive(Debug)]
pub(crate) struct Board {
    pub tip: Tip,
    pub elapsed: Duration,
    pub running: bool,
    pub note: Option<&'static str>,
}

/// A connected hold can receive a clock correction. While apart only the
/// mover has a reliable time, so the remote display freezes its estimate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Playing,
    Held,
    Apart,
}

#[derive(Debug)]
pub enum Request {
    Menu(menu::StationChoice),
    Play(NetworkTurn),
    Resign(Tip),
}

impl ChessState {
    pub fn set_stations(&mut self, mut stations: menu::Stations) {
        stations.active = self.station.is_some();
        self.menu.refresh(stations);
    }

    pub fn take_station_request(&mut self) -> Option<Request> {
        self.request.take()
    }

    pub fn station_tip(&self) -> Option<Tip> {
        self.station.as_ref().map(|s| s.tip)
    }
    pub fn seat(&self) -> Option<Color> {
        self.layout.seat
    }
    pub fn station_note(&self) -> Option<&'static str> {
        self.station.as_ref()?.note
    }
    pub fn partial_ms(&self) -> u64 {
        if self.seat() != Some(self.game.position().side_to_move()) {
            return 0;
        }
        self.station
            .as_ref()
            .map_or(0, |s| s.elapsed.as_millis() as u64)
    }

    pub fn open_station(&mut self, m: &Match) {
        self.keep_clocks();
        self.put(
            m.game().clone(),
            m.terms().players(),
            m.terms().seed,
            m.clocks(),
        );
        self.layout = Layout::for_seat(self.layout.view(), Some(m.local().into()));
        self.controls = Controls::new(&Context {
            game: &self.game,
            players: self.players,
            layout: &self.layout,
        });
        self.controls.take_over(self.menu.keys());
        self.station = Some(Board {
            tip: m.tip(),
            elapsed: Duration::from_millis(m.partial_ms()),
            running: false,
            note: Some("Waiting"),
        });
        self.menu.stations.active = true;
    }

    pub fn back_to_station(&mut self) {
        if self.station.is_some() {
            self.pick(Pick::Close);
        }
    }

    pub fn close_station(&mut self) {
        self.station = None;
        self.request = None;
        self.turn = None;
        self.menu.stations.active = false;
        self.layout = Layout::new(self.layout.view());
        self.menu.entry(self.kept.saved());
    }

    pub fn update_station(&mut self, m: &Match, activity: Activity, note: Option<&'static str>) {
        let Some(station) = self.station.as_mut() else {
            return;
        };
        if station.tip.game != m.tip().game {
            return;
        }
        let running = activity == Activity::Playing;
        let remote_sync = m.local() != m.on_move()
            && (activity == Activity::Held || (running && !station.running));
        let changed = station.tip != m.tip();
        let partial = Duration::from_millis(m.partial_ms());
        if changed {
            self.game = m.game().clone();
            station.tip = m.tip();
            self.clocks = m.clocks();
            station.elapsed = partial;
        } else if partial > station.elapsed || remote_sync {
            // A remote countdown is only a display estimate. Reconcile with
            // the mover on a connected hold or return. Never refund local time.
            self.clocks = m.clocks();
            station.elapsed = partial;
        }
        station.running = running;
        station.note = note;
        if changed {
            self.sync();
        }
    }

    pub fn return_resignation(&mut self) {
        if let Some(local) = self.seat() {
            self.submit(local.opposite(), GameAction::Resign);
        }
    }

    pub(super) fn submit(&mut self, actor: Color, action: GameAction) {
        if self.station.is_none() {
            let accepted = self.accept(self.controls.revision(), actor, action).is_ok();
            debug_assert!(accepted, "the game refused {action:?} by {actor:?}");
            return;
        }
        if self.seat() != Some(self.game.position().side_to_move()) && action == GameAction::Resign
        {
            if let Some(station) = &mut self.station
                && station.running
            {
                station.running = false;
                self.request = Some(Request::Resign(station.tip));
            }
            return;
        }
        self.queue(actor, action.into());
    }

    fn queue(&mut self, actor: Color, play: Play) {
        let elapsed_ms = self.clocks.map(|_| self.partial_ms());
        if let Some(s) = &mut self.station
            && s.running
            && self.request.is_none()
        {
            s.running = false;
            self.request = Some(Request::Play(NetworkTurn {
                before: s.tip,
                entry: Entry {
                    actor: actor.into(),
                    play,
                    elapsed_ms,
                },
            }));
        }
    }

    pub(super) fn tick_station_clock(&mut self, dt: Duration) {
        let mover = self.game.position().side_to_move();
        let (Some(station), Some(clocks)) = (&mut self.station, &mut self.clocks) else {
            return;
        };
        let left = clocks.left_mut(mover);
        // The move and the display must charge the same whole milliseconds.
        // Keep the fractional remainder across ticks until the turn ends.
        let used = Duration::from_millis(station.elapsed.as_millis() as u64);
        let balance = *left + used;
        station.elapsed = (station.elapsed + dt).min(balance);
        *left = balance - Duration::from_millis(station.elapsed.as_millis() as u64);
        if left.is_zero() && self.layout.seat == Some(mover) {
            self.queue(mover, Play::Timeout {});
        }
    }
}
