//! A single station game, owned by the Stations thread. The UI submits
//! decisions against the snapshot it saw. Receiving a packet alone cannot
//! open Chess, accept a challenge or replace an existing save.
use super::{Session, Station};
use engine_chess_save::station::{Match, Play, Preset, Seat, Side, Terms, Tip, Turn};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub game: u64,
    pub seed: u64,
    pub side: Side,
    pub player: Seat,
    pub time: Preset,
}

impl Offer {
    fn terms(self, other: Seat) -> Terms {
        let (white, black) = match self.side {
            Side::White => (self.player, other),
            Side::Black => (other, self.player),
        };
        Terms {
            game: self.game,
            seed: self.seed,
            white,
            black,
            time: self.time,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "chess", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Packet {
    Invite {
        offer: Offer,
    },
    Decline {
        game: u64,
    },
    Accept {
        game: u64,
        player: Seat,
    },
    Left {
        game: u64,
    },
    Start {
        game: u64,
    },
    State {
        tip: Tip,
        side: Side,
        hello: bool,
        paused: bool,
        partial_ms: u64,
        resigning: bool,
    },
    Turn {
        turn: Turn,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Invitation {
    Sent,
    Received,
    Accepted(Seat),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub saved: Option<Arc<Match>>,
    pub unreadable: bool,
    pub invitation: Option<(String, Offer, Invitation)>,
    // A local request number, independent of the peer's choice of game ID.
    pub request: u64,
    pub active: bool,
    pub connected: bool,
    pub paused: bool,
    pub peer_paused: bool,
    pub peer_resigning: bool,
    pub save_failed: bool,
    pub error: Option<String>,
}

pub enum Command {
    Invite {
        opponent: String,
        offer: Offer,
        replace: bool,
    },
    Accept {
        request: u64,
        player: Seat,
        replace: bool,
    },
    Decline {
        request: u64,
    },
    Close {
        tip: Tip,
        partial_ms: u64,
    },
    Resume {
        game: u64,
    },
    Pause {
        tip: Tip,
        paused: bool,
        partial_ms: u64,
    },
    /// Freeze the local clock when a remote hold or loss is observed.
    SaveTime {
        tip: Tip,
        partial_ms: u64,
    },
    Play(Turn),
    /// Explicitly queue one untimed move after losing the other station.
    /// Reconnecting will deliver it through the normal revision handshake.
    QueueWhileApart(Turn),
    RequestResignation(Tip),
    Retry,
}

type Reply = Option<(String, Packet)>;
type Result<T> = std::result::Result<T, &'static str>;

impl View {
    pub fn needs_replacement(&self) -> bool {
        self.unreadable
            || self
                .saved
                .as_ref()
                .is_some_and(|g| g.pending() || g.game().outcome().is_none())
    }

    pub fn playing(&self) -> bool {
        self.active
            && self.connected
            && !self.paused
            && !self.peer_paused
            && !self.save_failed
            && self
                .saved
                .as_ref()
                .is_some_and(|m| !m.pending() && !m.resigning() && m.game().outcome().is_none())
    }

    fn game(&self) -> Result<&Match> {
        self.saved.as_deref().ok_or("No saved station game")
    }

    fn change(&mut self) -> Result<&mut Match> {
        self.saved
            .as_mut()
            .map(Arc::make_mut)
            .ok_or("No saved station game")
    }

    fn state(&self, hello: bool) -> Result<Reply> {
        let m = self.game()?;
        Ok(Some((
            m.opponent().into(),
            Packet::State {
                tip: m.tip(),
                side: m.local(),
                hello,
                paused: self.paused,
                partial_ms: if m.local() == m.on_move() {
                    m.partial_ms()
                } else {
                    0
                },
                resigning: m.resigning(),
            },
        )))
    }

    fn install(&mut self, opponent: String, terms: Terms, local: Side) -> Result<()> {
        let m = Match::new(terms, local, opponent)?;
        *self = Self {
            saved: Some(Arc::new(m)),
            active: true,
            ..Self::default()
        };
        Ok(())
    }

    fn challenge(&self, game: u64) -> Result<(String, Offer, Invitation)> {
        self.invitation
            .clone()
            .filter(|(_, o, _)| o.game == game)
            .ok_or("Expired chess invitation")
    }

    fn set_invitation(&mut self, peer: String, offer: Offer, phase: Invitation) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        self.request = NEXT.fetch_add(1, Ordering::Relaxed);
        self.invitation = Some((peer, offer, phase));
    }

    fn request(&self, id: u64) -> Result<(String, Offer, Invitation)> {
        self.invitation
            .clone()
            .filter(|_| id == self.request)
            .ok_or("Expired chess invitation")
    }

    fn save_time(&mut self, tip: Tip, partial_ms: u64) -> Result<()> {
        if !self.active || self.game()?.tip() != tip {
            return Err("Unexpected chess pause");
        }
        if self.game()?.local() == self.game()?.on_move() {
            self.change()?.hold(partial_ms)?;
        } else if partial_ms != 0 {
            return Err("Only the mover can time a turn");
        }
        Ok(())
    }

    fn close(&mut self) {
        *self = Self {
            saved: self.saved.clone(),
            unreadable: self.unreadable,
            ..Self::default()
        };
    }

    fn command(&mut self, command: Command) -> Result<Reply> {
        match command {
            Command::Invite {
                opponent,
                offer,
                replace,
            } => {
                if self.invitation.is_some()
                    || self.active
                    || self
                        .saved
                        .as_ref()
                        .is_some_and(|m| m.tip().game == offer.game)
                {
                    return Err("Chess game or invitation already active");
                }
                if !replace && self.needs_replacement() {
                    return Err("Confirm station game replacement");
                }
                self.set_invitation(opponent.clone(), offer, Invitation::Sent);
                Ok(Some((opponent, Packet::Invite { offer })))
            }
            Command::Accept {
                request,
                player,
                replace,
            } => {
                let (peer, offer, status) = self.request(request)?;
                let game = offer.game;
                if status != Invitation::Received {
                    return Err("No incoming invitation");
                }
                if !replace && self.needs_replacement() {
                    return Err("Confirm station game replacement");
                }
                self.invitation = Some((peer.clone(), offer, Invitation::Accepted(player)));
                Ok(Some((peer, Packet::Accept { game, player })))
            }
            Command::Decline { request } => {
                let (peer, offer, status) = self.request(request)?;
                let game = offer.game;
                if matches!(status, Invitation::Accepted(_)) {
                    return Err("Already accepted");
                }
                self.invitation = None;
                Ok(Some((peer, Packet::Decline { game })))
            }
            Command::Close { tip, partial_ms } => {
                self.save_time(tip, partial_ms)?;
                let peer = self.game()?.opponent().to_owned();
                self.close();
                Ok(Some((peer, Packet::Left { game: tip.game })))
            }
            Command::Resume { game } => {
                if self.game()?.tip().game != game || self.invitation.is_some() {
                    return Err("Wrong station game");
                }
                self.active = true;
                self.connected = false;
                self.paused = false;
                self.state(true)
            }
            Command::Pause {
                tip,
                paused,
                partial_ms,
            } => {
                self.save_time(tip, partial_ms)?;
                self.paused = paused;
                self.state(false)
            }
            Command::SaveTime { tip, partial_ms } => {
                let game = self.game()?;
                if game.tip() != tip || game.on_move() != game.local() {
                    return Err("Wrong turn for clock hold");
                }
                self.change()?.hold(partial_ms)?;
                if self.active {
                    self.state(false)
                } else {
                    Ok(None)
                }
            }
            Command::QueueWhileApart(turn) => {
                let game = self.game()?;
                if self.active
                    || self.invitation.is_some()
                    || game.clocks().is_some()
                    || turn.entry.actor != game.local()
                    || !matches!(turn.entry.play, Play::Move { .. })
                {
                    return Err("Only an untimed move may wait for the opponent");
                }
                self.change()?.commit(&turn)?;
                Ok(None)
            }
            Command::Play(turn) => {
                if !self.playing() {
                    return Err("Chess game is waiting");
                }
                let game = self.game()?;
                if turn.entry.actor != game.local()
                    && !(self.peer_resigning && matches!(turn.entry.play, Play::Resign {}))
                {
                    return Err("Cannot act for the other player");
                }
                self.change()?.commit(&turn)?;
                self.peer_resigning = false;
                Ok(Some((
                    self.game()?.opponent().into(),
                    Packet::Turn { turn },
                )))
            }
            Command::RequestResignation(tip) => {
                if !self.playing() || self.game()?.tip() != tip {
                    return Err("Cannot resign now");
                }
                self.change()?.request_resignation()?;
                self.state(false)
            }
            Command::Retry => Err("Nothing to retry"),
        }
    }

    fn receive(&mut self, peer: String, packet: Packet) -> Result<Reply> {
        match packet {
            Packet::Invite { offer } => {
                if self.active
                    || self.invitation.is_some()
                    || self
                        .saved
                        .as_ref()
                        .is_some_and(|m| m.tip().game == offer.game)
                {
                    if matches!(&self.invitation, Some((name, _, Invitation::Sent)) if *name == peer)
                    {
                        self.invitation = None;
                    }
                    return Ok(Some((peer, Packet::Decline { game: offer.game })));
                }
                self.set_invitation(peer, offer, Invitation::Received);
                return Ok(None);
            }
            Packet::Decline { game } => {
                let (name, _, _) = self.challenge(game)?;
                if name != peer {
                    return Err("Unexpected chess opponent");
                }
                self.invitation = None;
                return Ok(None);
            }
            Packet::Accept { game, player } => {
                let (name, offer, status) = self.challenge(game)?;
                if name != peer || status != Invitation::Sent {
                    return Err("Unexpected chess acceptance");
                }
                self.install(name, offer.terms(player), offer.side)?;
                return Ok(Some((peer, Packet::Start { game })));
            }
            Packet::Start { game } => {
                let (name, offer, status) = self.challenge(game)?;
                let Invitation::Accepted(player) = status else {
                    return Err("Game was not accepted");
                };
                if name != peer {
                    return Err("Unexpected chess opponent");
                }
                let side = engine_chess::Color::from(offer.side).opposite().into();
                self.install(name, offer.terms(player), side)?;
                return self.state(true);
            }
            _ => {}
        }
        if !self.active || self.game()?.opponent() != peer {
            return Err("Open the matching station game first");
        }
        match packet {
            Packet::Left { game } if self.game()?.tip().game == game => {
                self.close();
                Ok(None)
            }
            Packet::Left { .. } => Err("Wrong station game"),
            Packet::Turn { turn } => {
                if self.change()?.receive(&turn)? {
                    self.peer_resigning = false;
                }
                self.connected = true;
                self.state(false)
            }
            Packet::State {
                tip,
                side,
                hello,
                paused,
                partial_ms,
                resigning,
            } => {
                let m = self.game()?;
                if m.local() == side || tip.game != m.tip().game {
                    return Err("Wrong chess game or seat");
                }
                if tip != m.tip() {
                    if m.pending()
                        && let Some(turn) = m.last_turn()
                        && turn.before == tip
                    {
                        self.peer_paused = paused;
                        return Ok(Some((peer, Packet::Turn { turn })));
                    }
                    if tip.actions == m.tip().actions + 1
                        && m.local() != m.on_move()
                        && !m.pending()
                    {
                        self.connected = false;
                        return self.state(false);
                    }
                    return Err("Chess histories differ");
                }
                if resigning && (m.on_move() == side || m.game().outcome().is_some()) {
                    return Err("Invalid resignation request");
                }
                if m.on_move() == side {
                    self.change()?.hold(partial_ms)?;
                } else if partial_ms != 0 {
                    return Err("Wrong station timing this turn");
                }
                self.change()?.acknowledge(tip)?;
                self.peer_paused = paused;
                self.peer_resigning = resigning;
                self.connected = true;
                if hello { self.state(false) } else { Ok(None) }
            }
            _ => unreachable!(),
        }
    }
}

pub(super) struct Controller {
    dir: PathBuf,
    pub view: View,
    retry: Option<(View, Reply)>,
}

impl Controller {
    pub fn open(dir: PathBuf) -> Self {
        let saved = Match::load(&dir);
        let view = View {
            unreadable: saved.is_err(),
            saved: saved.ok().flatten().map(Arc::new),
            ..View::default()
        };
        Self {
            dir,
            view,
            retry: None,
        }
    }

    pub fn command(&mut self, command: Command, session: &mut Session, local: &Station) {
        if matches!(command, Command::Retry)
            && let Some((view, reply)) = self.retry.take()
        {
            self.publish(view, reply, session, local);
            return;
        }
        self.update(|v| v.command(command), session, local);
    }

    pub fn tick(&mut self, session: &mut Session, local: &Station) {
        let present = |name: &str| session.members().iter().any(|n| n == name);
        if self
            .view
            .invitation
            .as_ref()
            .is_some_and(|(name, _, _)| !present(name))
            || (self.view.active
                && self
                    .view
                    .saved
                    .as_ref()
                    .is_some_and(|m| !present(m.opponent())))
        {
            self.view.close();
            self.retry = None;
        }
        for (from, packet) in std::mem::take(&mut session.inbox) {
            if session.members().contains(&from) {
                let playing_peer = self.view.active
                    && self
                        .view
                        .saved
                        .as_ref()
                        .is_some_and(|m| m.opponent() == from);
                let action = matches!(packet, Packet::Turn { .. } | Packet::State { .. });
                self.update(|view| view.receive(from, packet), session, local);
                if playing_peer && action && self.view.error.is_some() {
                    self.view.connected = false;
                }
            }
        }
    }

    fn update(
        &mut self,
        change: impl FnOnce(&mut View) -> Result<Reply>,
        session: &mut Session,
        local: &Station,
    ) {
        if self.retry.is_some() {
            return;
        }
        let mut next = self.view.clone();
        next.error = None;
        match change(&mut next) {
            Ok(reply) => self.publish(next, reply, session, local),
            Err(error) => {
                self.view.error = Some(error.into());
            }
        }
    }

    // The only path that publishes a changed game or acknowledges a turn.
    fn publish(&mut self, next: View, reply: Reply, session: &mut Session, local: &Station) {
        if let Some((name, _)) = &reply
            && (name == &local.name || !session.members().contains(name))
        {
            self.view.error = Some("Station is not connected".into());
            return;
        }
        if next.saved != self.view.saved
            && let Some(game) = &next.saved
            && let Err(error) = game.save(&self.dir)
        {
            self.retry = Some((next, reply));
            self.view.save_failed = true;
            self.view.error = Some(format!("Could not save station game: {error}"));
            return;
        }
        self.view = next;
        if let Some((name, packet)) = reply
            && let Err(error) = session.send_chess(local, &name, packet)
        {
            self.view.connected = false;
            self.view.error = Some(error);
        }
    }
}
