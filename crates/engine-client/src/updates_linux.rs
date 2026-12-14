use super::*;
use crate::{
    input,
    settings_writer::{SaveReceipt, SettingsWriter},
};
use engine_common::Settings;
use slint::{Timer, TimerMode};
use spacewars_control::install::{transport, wire::*, *};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, RwLock, mpsc},
    time::{Duration, Instant},
};

type Reply = mpsc::SyncSender<HostReply>;
struct Incoming {
    request: HostRequest,
    reply: Reply,
}
struct Pending {
    request: Prepare,
    replies: Vec<Reply>,
    receipt: Option<SaveReceipt>,
    writer_revision: u64,
    frame: u64,
    acknowledged: bool,
}
/// A countdown stays on screen this long after the service last announced it.
const NOTICE_QUIET_MS: u64 = 2_500;
/// How long the app says that a person postponed an installation.
const POSTPONED_MS: u64 = 4_000;

/// The automatic installation the device service is counting down to.
struct Notice {
    generation: u64,
    ends_ms: u64,
    /// When the service last announced it.
    heard_ms: u64,
}
struct Host {
    identity: HostInstance,
    gate: HostGate,
    pending: Option<Pending>,
    revision: u64,
    settings_revision: u64,
    document: Vec<u8>,
    scene: String,
    failure: Option<Failure>,
    startup_blocked: bool,
    /// When a person last used the app, in milliseconds since boot. The app's
    /// start counts as use. `None` when that time could not be read.
    input_ms: Option<u64>,
    notice: Option<Notice>,
    /// The end of the countdown a person stopped here, and until when the app
    /// says so. The service may announce that countdown once more before it
    /// has looked again.
    postponed: Option<(u64, u64)>,
    unattended: unattended::Unattended,
}
impl Host {
    fn new(identity: HostInstance) -> Self {
        Self {
            identity,
            gate: HostGate::default(),
            pending: None,
            revision: 1,
            settings_revision: 1,
            document: Vec::new(),
            scene: String::new(),
            failure: None,
            startup_blocked: false,
            input_ms: transport::boot_ms().ok(),
            notice: None,
            postponed: None,
            unattended: unattended::Unattended::new(),
        }
    }
    /// A person used the app: restarts the idle time the device service reads.
    fn touched(&mut self) {
        self.used(transport::boot_ms().ok());
    }
    /// Use of the app at `now` also ends a countdown, which the service
    /// learns from the idle time at its next look.
    fn used(&mut self, now: Option<u64>) {
        self.input_ms = now;
        if let Some(notice) = self.notice.take() {
            let until = now.map_or(0, |now| now.saturating_add(POSTPONED_MS));
            self.postponed = Some((notice.ends_ms, until));
        }
    }
    /// The line an automatic installation puts over the app: its countdown,
    /// or briefly that somebody postponed it. Empty when there is none.
    fn notice(&mut self, window: &MainWindow, now: u64) -> String {
        if now == u64::MAX || window.get_updates_visible() || window.get_install_fenced() {
            // Updates takes over once the installation itself begins.
            self.notice = None;
            return String::new();
        }
        if let Some(notice) = &self.notice {
            if now < notice.ends_ms && now.saturating_sub(notice.heard_ms) <= NOTICE_QUIET_MS {
                return format!(
                    "Generation {} installs in {} s · Press any button or touch here to postpone",
                    notice.generation,
                    (notice.ends_ms - now).div_ceil(1000)
                );
            }
            self.notice = None;
        }
        match self.postponed {
            Some((_, until)) if now < until => "Update postponed.".into(),
            _ => String::new(),
        }
    }
    fn view(
        &mut self,
        window: &MainWindow,
        nonce: u64,
        now: u64,
        frames: Option<u64>,
    ) -> HostReply {
        // An open Updates screen is use of the app. A countdown cannot start
        // behind it, where its notice would not show.
        let idle_ms = self
            .idle_ms(window, now)
            .filter(|_| !window.get_updates_visible() && !window.get_stations_active());
        HostReply {
            schema: SCHEMA,
            error: None,
            acknowledgement: None,
            view: Some(HostView {
                nonce,
                host: self.identity.clone(),
                revision: self.revision,
                settings_revision: self.settings_revision,
                game: !window.get_launcher_visible(),
                fenced: window.get_install_fenced(),
                available: !self.startup_blocked && Self::available(window) && frames.is_some(),
                scene: Some(Self::showing(window)),
                idle_ms,
            }),
        }
    }
    /// What an installation would interrupt. Only the launcher and the Clock
    /// are not games; a scenario that has not named itself yet is a game.
    fn showing(window: &MainWindow) -> Scene {
        if window.get_launcher_visible() {
            Scene::Launcher
        } else if window
            .get_runtime_diagnostics()
            .lines()
            .any(|line| line == "scenario=clock")
        {
            Scene::Clock
        } else {
            Scene::Game
        }
    }
    /// Milliseconds without a person, for the service's automatic
    /// installation. A press or touch still held down is use now.
    fn idle_ms(&mut self, window: &MainWindow, now: u64) -> Option<u64> {
        // The caller passes `u64::MAX` when it could not read the clock.
        let now = (now != u64::MAX).then_some(now)?;
        let activity = window.global::<crate::UserActivity>();
        if activity.get_pointer_held()
            || activity.get_gamepad_held()
            || window.get_stations_active()
        {
            self.used(Some(now));
        }
        now.checked_sub(self.input_ms?)
    }
    /// Whether the outcome of an installation nobody pressed Install for has
    /// gone long enough without use to close Updates.
    fn closes(&mut self, window: &MainWindow, now: u64) -> bool {
        if !self.unattended.waiting() {
            return false;
        }
        let idle_ms = self.idle_ms(window, now);
        self.unattended
            .due(window.get_updates_visible(), now, idle_ms)
    }
    fn scene(window: &MainWindow) -> String {
        format!(
            "{}:{}:{}:{}:{}:{}",
            window.get_stations_active(),
            window.get_scenario_instance(),
            window.get_launcher_visible(),
            window.get_ingame_menu_visible(),
            window.get_launcher_busy(),
            window.get_updates_visible()
        )
    }
    fn observe(&mut self, window: &MainWindow, settings: &Settings) {
        let document = serde_json::to_vec(settings).expect("settings serialize");
        let scene = Self::scene(window);
        if document != self.document {
            self.document = document;
            self.settings_revision += 1;
            self.revision += 1;
        }
        if scene != self.scene {
            self.scene = scene;
            self.revision += 1;
        }
    }
    fn available(window: &MainWindow) -> bool {
        !window.get_launcher_busy()
            && !window.get_clock_controls_pending()
            && !window.get_training_active()
            && !window.get_genomes_busy()
    }
    fn abort(&mut self, window: &MainWindow, aborted: &Aborted) -> Result<(), Failure> {
        self.gate.aborted(aborted).map_err(Failure::from)?;
        self.finish(Err(Failure::Stale));
        window.set_install_fenced(self.startup_blocked);
        window.set_updates_can_cancel(!self.startup_blocked);
        window.set_updates_message(
            self.failure
                .map(failure_message)
                .unwrap_or("Installation cancelled. You can return to the app.")
                .into(),
        );
        Ok(())
    }
    fn finish(&mut self, result: Result<Acknowledgement, Failure>) {
        if let Some(pending) = self.pending.as_mut() {
            let reply = HostReply {
                schema: SCHEMA,
                error: result.as_ref().err().copied(),
                view: None,
                acknowledgement: result.ok(),
            };
            for sender in pending.replies.drain(..) {
                let _ = sender.try_send(reply.clone());
            }
        }
        if !self.gate.fenced() {
            self.pending = None;
        }
    }
    // Return an accepted abort so the panel retires the same ticket even when
    // the CLI advances the service before its terminal status is polled.
    fn request(
        &mut self,
        window: &MainWindow,
        settings: &Settings,
        writer: &SettingsWriter,
        incoming: Incoming,
        now: u64,
        frames: Option<u64>,
    ) -> Option<Ticket> {
        self.observe(window, settings);
        let mut retired = None;
        let result = match incoming.request {
            HostRequest::Observe { nonce, .. } => {
                let _ = incoming
                    .reply
                    .try_send(self.view(window, nonce, now, frames));
                return None;
            }
            HostRequest::Countdown {
                nonce,
                generation,
                ends_ms,
                ..
            } => {
                let reply = self.view(window, nonce, now, frames);
                // A countdown that a person already stopped here stays stopped.
                if now != u64::MAX && self.postponed.is_none_or(|(ended, _)| ended != ends_ms) {
                    self.notice = Some(Notice {
                        generation,
                        ends_ms,
                        heard_ms: now,
                    });
                }
                let _ = incoming.reply.try_send(reply);
                return None;
            }
            HostRequest::Abort { aborted, .. } => {
                let result = self.abort(window, &aborted);
                if result.is_ok() {
                    retired = Some(aborted.ticket);
                }
                result
            }
            HostRequest::Prepare { prepare, .. } => {
                if self.startup_blocked {
                    let _ = incoming.reply.try_send(failed(Failure::NotReady));
                    return None;
                }
                if let Some(frame) = frames.filter(|_| Self::available(window)) {
                    let result = self
                        .gate
                        .prepare(
                            prepare.clone(),
                            &self.identity,
                            self.revision,
                            self.settings_revision,
                            now,
                        )
                        .map_err(Failure::from);
                    if result.is_ok() {
                        if let Some(pending) = self.pending.as_mut() {
                            if pending.replies.len() >= 4 {
                                let _ = incoming.reply.try_send(failed(Failure::Busy));
                            } else {
                                pending.replies.push(incoming.reply);
                            }
                        } else {
                            self.failure = None;
                            let receipt = writer.save_exact(settings.clone());
                            self.pending = Some(Pending {
                                request: prepare,
                                replies: vec![incoming.reply],
                                receipt: Some(receipt),
                                writer_revision: writer.status().revision,
                                frame,
                                acknowledged: false,
                            });
                            window.set_install_fenced(true);
                            window.set_updates_visible(true);
                            // A CLI-confirmed Prepare opens the updater itself.
                            // This owned transition preserves the observed scene
                            // revision; later user/scene changes still revoke it.
                            self.scene = Self::scene(window);
                            window.set_updates_focus(1);
                            window.set_updates_can_cancel(true);
                            window.set_updates_can_confirm(false);
                            window.set_updates_message(
                                "Saving settings and preparing to install…".into(),
                            );
                            window.window().request_redraw();
                        }
                        return None;
                    }
                    result
                } else {
                    Err(Failure::NotReady)
                }
            }
        };
        let _ = incoming.reply.try_send(HostReply {
            schema: SCHEMA,
            error: result.err(),
            view: None,
            acknowledgement: None,
        });
        retired
    }
    fn tick(
        &mut self,
        window: &MainWindow,
        settings: &Settings,
        writer: &SettingsWriter,
        now: u64,
        frames: Option<u64>,
    ) {
        self.observe(window, settings);
        self.gate.expire(now);
        let Some(pending) = self.pending.as_mut() else {
            return;
        };
        let ticket = pending.request.ticket.clone();
        if !pending.acknowledged
            && (self.revision != pending.request.host_revision
                || self.settings_revision != pending.request.settings_revision
                || writer.status().revision != pending.writer_revision
                || !Self::available(window))
        {
            let _ = self.gate.interrupt(&ticket);
            self.failure = Some(Failure::Stale);
            window.set_updates_message(failure_message(Failure::Stale).into());
            self.finish(Err(Failure::Stale));
        } else if !self.gate.fenced() {
            self.failure = Some(Failure::Expired);
            window.set_updates_message(failure_message(Failure::Expired).into());
            self.finish(Err(Failure::Expired));
        } else {
            if let Some(receipt) = &pending.receipt {
                match receipt.try_recv() {
                    Ok(result) => {
                        pending.receipt = None;
                        let saved = self.gate.saved(
                            &ticket,
                            pending.request.settings_revision,
                            result.is_ok(),
                        );
                        if saved.is_err() {
                            window.set_updates_message(
                                "Settings could not be saved. Installation stopped.".into(),
                            );
                            self.failure = Some(Failure::SaveFailed);
                            self.finish(Err(Failure::SaveFailed));
                            window.set_install_fenced(false);
                            window.set_updates_can_cancel(true);
                            return;
                        }
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let _ = self
                            .gate
                            .saved(&ticket, pending.request.settings_revision, false);
                        self.failure = Some(Failure::SaveFailed);
                        window.set_updates_message(failure_message(Failure::SaveFailed).into());
                        self.finish(Err(Failure::SaveFailed));
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            if let Some(pending) = self.pending.as_ref() {
                // Two completed page flips after publication exclude an already
                // in-flight frame that did not yet contain this updater screen.
                if frames.is_some_and(|n| n.saturating_sub(pending.frame) >= 2)
                    && window.get_updates_visible()
                    && window.get_install_fenced()
                {
                    let _ = self.gate.presented(&ticket);
                } else {
                    window.window().request_redraw();
                }
                if let Ok(ack) = self.gate.acknowledge(&ticket, now) {
                    let pending = self.pending.as_mut().unwrap();
                    if !pending.acknowledged {
                        pending.acknowledged = true;
                        window.set_updates_can_cancel(false);
                        window.set_updates_message(
                            "Ready to install. Waiting for the device service…".into(),
                        );
                    }
                    // Retried Prepare requests still receive the exact ack,
                    // without replacing later writer progress every UI tick.
                    self.finish(Ok(ack));
                }
            }
        }
        window.set_install_fenced(self.startup_blocked || self.gate.fenced());
        if !self.gate.fenced() {
            window.set_updates_can_cancel(true);
        }
    }
}
fn failed(error: Failure) -> HostReply {
    HostReply {
        schema: SCHEMA,
        error: Some(error),
        view: None,
        acknowledgement: None,
    }
}
fn presented_frames() -> Option<u64> {
    #[cfg(feature = "pi-kiosk")]
    {
        i_slint_backend_linuxkms::profiling::presented_frames()
    }
    #[cfg(not(feature = "pi-kiosk"))]
    {
        None
    }
}
fn runtime_identity(invocation: Option<String>) -> Option<HostInstance> {
    // The shipped systemd unit uses --fullscreen. The --kiosk CLI flag also
    // requests direct launch, so it cannot determine install-host eligibility.
    if !cfg!(feature = "pi-kiosk") {
        return None;
    }
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let end = stat.rfind(')')?;
    let value = HostInstance {
        pid: std::process::id(),
        start_ticks: stat[end + 1..].split_whitespace().nth(19)?.parse().ok()?,
        invocation: invocation?,
    };
    value.validate().ok()?;
    Some(value)
}

pub(crate) struct Runtime {
    _timer: Timer,
    _server: Option<transport::Server>,
}
struct Panel {
    checks: Option<check::Checks>,
    opening: bool,
    offer: Option<Offer>,
    active: Option<Ticket>,
    busy: bool,
    awaiting: bool,
    /// The service phase the panel last showed as work in progress; it keeps
    /// the activity bar visible between status polls and clears on outcomes.
    working: Option<Phase>,
    last_poll: Instant,
    generation: u64,
}
impl Panel {
    fn request_offer(
        &mut self,
        window: &MainWindow,
        sender: &mpsc::SyncSender<(u64, ServiceRequest)>,
        reconcile: bool,
    ) {
        self.checks = None;
        window.set_updates_check_id("".into());
        window.set_updates_focus(1);
        window.set_updates_can_confirm(false);
        window.set_updates_message("Checking installation availability…".into());
        self.opening = reconcile;
        self.busy = !reconcile
            && submit(
                window,
                sender,
                self.generation,
                ServiceRequest::Offer { schema: SCHEMA },
            );
    }

    fn ticket(&self) -> Option<&Ticket> {
        self.active
            .as_ref()
            .or_else(|| self.offer.as_ref().map(|offer| &offer.ticket))
    }
    /// Whether a person pressed Install here for this ticket. The Automatic
    /// setting and commands confirm their installations elsewhere.
    fn pressed(&self, ticket: &Ticket) -> bool {
        self.awaiting
            && self
                .offer
                .as_ref()
                .is_some_and(|offer| &offer.ticket == ticket)
    }
    fn retire(&mut self, ticket: &Ticket) -> bool {
        if self.ticket() != Some(ticket) {
            return false;
        }
        // An accepted abort settles this panel generation. Delayed replies
        // must not restore its offer or overwrite the terminal message.
        self.generation += 1;
        self.busy = false;
        self.awaiting = false;
        self.working = None;
        self.opening = false;
        self.offer = None;
        self.active = None;
        true
    }
}
type Exchange = Arc<dyn Fn(&ServiceRequest) -> Result<ServiceReply, String> + Send + Sync>;

#[path = "updates_check.rs"]
mod check;
#[path = "updates_reconcile.rs"]
mod reconciliation;
#[path = "updates_policy.rs"]
mod setting;
#[path = "updates_unattended.rs"]
mod unattended;

pub(crate) fn install(
    window: &MainWindow,
    settings: Arc<RwLock<Settings>>,
    writer: SettingsWriter,
    input: input::SharedInput,
) -> Runtime {
    let host = runtime_identity(std::env::var("INVOCATION_ID").ok()).map(Host::new);
    let available = host.is_some();
    let exchange: Exchange = Arc::new(move |request| {
        if !available {
            return Ok(ServiceReply {
                schema: SCHEMA,
                error: Some(Failure::Unavailable),
                status: Status {
                    phase: Phase::Unavailable,
                    ticket: None,
                    written: None,
                },
                offer: None,
                aborted: None,
                policy: None,
            });
        }
        transport::exchange(
            Path::new(SERVICE_SOCKET),
            0,
            None,
            request,
            Duration::from_secs(4),
        )
        .map_err(|e| e.to_string())
    });
    start(
        window,
        settings,
        writer,
        input,
        host,
        PathBuf::from(HOST_SOCKET),
        exchange.clone(),
        Rc::new(presented_frames),
        0,
        super::startup_required().then(|| {
            Arc::new(|request: &ReconcileRequest| {
                transport::exchange(
                    Path::new(RECONCILE_SOCKET),
                    0,
                    None,
                    request,
                    Duration::from_secs(6),
                )
                .map_err(|e| e.to_string())
            }) as reconciliation::Exchange
        }),
        Some(exchange),
    )
}

#[allow(clippy::too_many_arguments)]
fn start(
    window: &MainWindow,
    settings: Arc<RwLock<Settings>>,
    writer: SettingsWriter,
    input: input::SharedInput,
    host: Option<Host>,
    socket: PathBuf,
    exchange: Exchange,
    frames: Rc<dyn Fn() -> Option<u64>>,
    service_uid: u32,
    recovery_exchange: Option<reconciliation::Exchange>,
    setting_exchange: Option<Exchange>,
) -> Runtime {
    let startup_required = recovery_exchange.is_some();
    let mut recovery = recovery_exchange.map(reconciliation::Client::new);
    let mut host = host;
    if let Some(host) = &mut host {
        host.unattended.load(writer.config_directory());
    }
    if startup_required {
        if let Some(host) = &mut host {
            host.startup_blocked = true;
        }
        window.set_install_fenced(true);
        window.set_updates_visible(true);
        window.set_updates_can_confirm(false);
        window.set_updates_can_cancel(false);
        window.set_updates_message("Checking unfinished installation…".into());
    }
    let host = Rc::new(RefCell::new(host));
    let activity_host = host.clone();
    let activity_window = window.as_weak();
    window.on_updates_activity(move || {
        if let Some(w) = activity_window.upgrade()
            && let Some(host) = activity_host.borrow_mut().as_mut()
        {
            host.touched();
            if !w.get_updates_visible() {
                host.revision += 1;
            }
        }
    });
    let interruption_host = host.clone();
    window.on_updates_interrupted(move || {
        if let Some(host) = interruption_host.borrow_mut().as_mut() {
            host.touched();
            host.revision += 1;
        }
    });
    let (incoming, requests) = mpsc::sync_channel::<Incoming>(4);
    let server = if host.borrow().is_some() {
        match transport::Server::bind(
            &socket,
            Arc::new(move |p| p.uid == service_uid),
            Arc::new(move |bytes, _| {
                let result = HostRequest::from_json(bytes)
                    .map_err(|_| Failure::Invalid)
                    .and_then(|request| {
                        let (reply, receipt) = mpsc::sync_channel(1);
                        incoming
                            .try_send(Incoming { request, reply })
                            .map_err(|_| Failure::Busy)?;
                        receipt
                            .recv_timeout(Duration::from_secs(31))
                            .map_err(|_| Failure::Expired)
                    })
                    .unwrap_or_else(failed);
                serde_json::to_vec(&result).unwrap()
            }),
        ) {
            Ok(server) => Some(server),
            Err(error) => {
                tracing::error!(%error, "install host socket unavailable");
                host.borrow_mut().take();
                None
            }
        }
    } else {
        None
    };
    let (commands, work) = mpsc::sync_channel::<(u64, ServiceRequest)>(1);
    let (replies, results) = mpsc::sync_channel(2);
    std::thread::spawn(move || {
        while let Ok((generation, request)) = work.recv() {
            if replies.send((generation, exchange(&request))).is_err() {
                break;
            }
        }
    });
    let panel = Rc::new(RefCell::new(Panel {
        checks: None,
        opening: false,
        offer: None,
        active: None,
        busy: false,
        awaiting: false,
        working: None,
        last_poll: Instant::now(),
        generation: 0,
    }));
    let setting = Rc::new(RefCell::new(setting_exchange.map(setting::Setting::new)));
    let weak = window.as_weak();
    let page = setting.clone();
    window.on_updates_automatic_open(move || {
        let Some(w) = weak.upgrade() else { return };
        if w.get_updates_automatic_available() {
            if let Some(setting) = page.borrow().as_ref() {
                setting.show(&w);
            }
            w.set_updates_automatic_focus(0);
            w.set_updates_automatic_visible(true);
        }
    });
    let weak = window.as_weak();
    let page = setting.clone();
    window.on_updates_automatic_adjust(move |row, step| {
        let Some(w) = weak.upgrade() else { return };
        if !w.get_updates_automatic_visible() || !w.get_updates_automatic_available() {
            return;
        }
        if let Some(setting) = page.borrow_mut().as_mut() {
            setting.adjust(row, step);
            setting.show(&w);
        }
    });
    let weak = window.as_weak();
    window.on_updates_automatic_close(move || {
        if let Some(w) = weak.upgrade() {
            super::close_automatic(&w);
        }
    });
    let weak = window.as_weak();
    let state = panel.clone();
    let sender = commands.clone();
    let page = setting.clone();
    window.on_updates_open(move || {
        let Some(w) = weak.upgrade() else { return };
        if w.get_install_fenced()
            || w.get_launcher_busy()
            || (!w.get_launcher_visible() && !w.get_ingame_menu_visible())
        {
            return;
        }
        w.set_updates_visible(true);
        w.set_updates_can_cancel(true);
        // The button waits for this read; the timer enables it.
        w.set_updates_automatic_visible(false);
        w.set_updates_automatic_available(false);
        if let Some(setting) = page.borrow_mut().as_mut() {
            setting.read();
            setting.show(&w);
        }
        let mut p = state.borrow_mut();
        p.generation += 1;
        p.offer = None;
        p.active = None;
        p.awaiting = false;
        p.request_offer(&w, &sender, startup_required);
    });
    let weak = window.as_weak();
    let state = panel.clone();
    window.on_updates_check(move || {
        let Some(w) = weak.upgrade() else { return };
        let mut p = state.borrow_mut();
        let generation = p.generation;
        if w.get_updates_visible()
            && !w.get_install_fenced()
            && !w.get_updates_automatic_visible()
            && !p.busy
            && !p.awaiting
            && p.ticket().is_none()
            && let Some(checks) = &mut p.checks
            && checks.generation == generation
        {
            checks.press(&w);
        }
    });
    let weak = window.as_weak();
    let state = panel.clone();
    let sender = commands.clone();
    window.on_updates_confirm(move || {
        let Some(w) = weak.upgrade() else { return };
        let mut p = state.borrow_mut();
        if p.busy || !w.get_updates_can_confirm() {
            return;
        }
        let Some(offer) = p.offer.as_ref() else {
            return;
        };
        let consent = Consent {
            schema: SCHEMA,
            ticket: offer.ticket.clone(),
            end_game: offer.ends_game,
        };
        p.busy = submit(
            &w,
            &sender,
            p.generation,
            ServiceRequest::Confirm {
                schema: SCHEMA,
                consent,
            },
        );
        p.awaiting = p.busy;
        if p.busy {
            p.working = Some(Phase::Preparing);
            w.set_updates_can_confirm(false);
            w.set_updates_message("Preparing installation…".into());
        }
    });
    let weak = window.as_weak();
    let state = panel.clone();
    let sender = commands.clone();
    window.on_updates_cancel(move || {
        let Some(w) = weak.upgrade() else { return };
        let mut p = state.borrow_mut();
        if !w.get_updates_can_cancel() {
            return;
        }
        if let Some(ticket) = p.ticket() {
            let command = ServiceRequest::Cancel {
                schema: SCHEMA,
                ticket: ticket.clone(),
            };
            if submit(&w, &sender, p.generation, command) {
                p.busy = true;
                p.awaiting = true;
                w.set_updates_message("Cancelling installation…".into());
            }
        } else if !w.get_install_fenced() {
            close(&w, &mut p);
        }
    });
    let timer = Timer::default();
    let weak = window.as_weak();
    let mut was_fenced = window.get_install_fenced();
    timer.start(TimerMode::Repeated, Duration::from_millis(20), move || {
        let Some(w) = weak.upgrade() else { return };
        let now = transport::boot_ms().unwrap_or(u64::MAX);
        let batch: Vec<_> = requests.try_iter().take(4).collect();
        if let Some(host) = host.borrow_mut().as_mut()
            && ((w.get_updates_visible() && !host.startup_blocked)
                || host.pending.is_some()
                || !batch.is_empty())
        {
            let mut snapshot = settings.read().unwrap().clone();
            let draft_valid = if w.get_launcher_visible() {
                match crate::launcher_selections_from_window(&w, &snapshot) {
                    Ok(selections) => {
                        crate::apply_launcher_selections(&mut snapshot, &selections);
                        true
                    }
                    Err(_) => false,
                }
            } else {
                true
            };
            for incoming in batch {
                let was_preparing = host.pending.is_some();
                if let Some(ticket) = host.request(
                    &w,
                    &snapshot,
                    &writer,
                    incoming,
                    now,
                    if draft_valid { frames() } else { None },
                ) && panel.borrow_mut().retire(&ticket)
                {
                    w.set_updates_can_confirm(false);
                }
                if !was_preparing && host.pending.is_some() {
                    // Preserve the saved launcher draft in memory too, so a
                    // later ordinary save after cancellation cannot undo it.
                    *settings.write().unwrap() = snapshot.clone();
                    let ticket = host.pending.as_ref().unwrap().request.ticket.clone();
                    let mut p = panel.borrow_mut();
                    host.unattended.started(&ticket, p.pressed(&ticket));
                    if p.ticket() != Some(&ticket) {
                        // External confirmation supersedes old panel requests.
                        // Their delayed replies cannot replace live progress.
                        p.generation += 1;
                        p.offer = None;
                        p.opening = false;
                        p.busy = false;
                    }
                    p.active = Some(ticket);
                    p.awaiting = true;
                }
            }
            host.tick(
                &w,
                &snapshot,
                &writer,
                now,
                if draft_valid { frames() } else { None },
            );
        }
        if w.get_install_fenced() {
            input.borrow_mut().clear();
        }
        if let Some(host) = host.borrow_mut().as_mut() {
            let notice = host.notice(&w, now);
            if w.get_updates_notice() != notice.as_str() {
                w.set_updates_notice(notice.into());
            }
        }
        let mut p = panel.borrow_mut();
        while let Ok((generation, reply)) = results.try_recv() {
            if generation != p.generation {
                continue;
            }
            p.busy = false;
            match reply {
                Ok(reply) => {
                    if let Some(aborted) = &reply.aborted {
                        if let Some(host) = host.borrow_mut().as_mut()
                            && host.abort(&w, aborted).is_err()
                        {
                            continue;
                        }
                        p.retire(&aborted.ticket);
                        w.set_updates_can_confirm(false);
                        w.set_updates_can_cancel(!w.get_install_fenced());
                    } else if let Some(offer) = reply.offer {
                        p.working = None;
                        w.set_updates_message(
                            format!(
                                "{:?} · generation {}\n{}\nImage {}\n\n{}",
                                offer.candidate.channel,
                                offer.candidate.generation,
                                offer.candidate.build_id,
                                offer.candidate.id.as_str(),
                                if offer.ends_game {
                                    "This ends the current game and restarts the device."
                                } else {
                                    "Installation restarts the device."
                                }
                            )
                            .into(),
                        );
                        w.set_updates_confirm_label(
                            if offer.ends_game {
                                "End game, install & restart"
                            } else {
                                "Install & restart"
                            }
                            .into(),
                        );
                        w.set_updates_can_confirm(true);
                        p.offer = Some(offer);
                    } else if let Some(error) = reply.error {
                        p.working = None;
                        w.set_updates_can_confirm(false);
                        if error == Failure::NotReady
                            && !w.get_install_fenced()
                            && !p.awaiting
                            && p.ticket().is_none()
                        {
                            p.checks = Some(check::Checks::new(p.generation));
                        }
                        w.set_updates_message(if w.get_install_fenced() {
                            "Waiting for the device service. The app remains held for installation."
                                .into()
                        } else {
                            failure_message(error).into()
                        });
                    } else if p.ticket().is_some()
                        && reply.status.ticket.as_ref() == p.ticket()
                        && let Some(message) = progress_message(reply.status.phase)
                    {
                        p.working = Some(reply.status.phase);
                        w.set_updates_message(progress_text(message, &reply.status).into());
                        w.set_updates_progress(progress_fraction(&reply.status));
                        w.set_updates_can_confirm(false);
                    }
                }
                Err(_) => {
                    p.working = None;
                    w.set_updates_can_confirm(false);
                    w.set_updates_message(
                        if w.get_install_fenced() {
                            "Device service disconnected. Waiting for an installation decision…"
                        } else {
                            "The device installation service is unavailable."
                        }
                        .into(),
                    );
                }
            }
        }
        if !p.awaiting
            && p.offer
                .as_ref()
                .is_some_and(|offer| now >= offer.expires_ms)
        {
            p.working = None;
            w.set_updates_can_confirm(false);
            w.set_updates_message(failure_message(Failure::Expired).into());
        }
        // The bar stays up between polls and sweeps until the writer reports bytes.
        w.set_updates_busy(p.working.is_some());
        if p.working.is_none() {
            w.set_updates_progress(-1.0);
        }
        // The setting's page opens from Updates while nothing installs. A
        // reply that arrives after Updates closed is taken when it opens again.
        let known = match setting.borrow_mut().as_mut() {
            Some(setting) if w.get_updates_visible() => {
                setting.tick(&w);
                setting.known()
            }
            Some(setting) => setting.known(),
            None => false,
        };
        let changeable = known && !w.get_install_fenced() && p.working.is_none();
        if w.get_updates_automatic_available() != changeable {
            w.set_updates_automatic_available(changeable);
        }
        if w.get_updates_automatic_visible() && (!changeable || !w.get_updates_visible()) {
            w.set_updates_automatic_visible(false);
        }
        if let Some(recovery) = &mut recovery {
            recovery.tick(&w, host.borrow_mut().as_mut(), &mut p, &commands);
        }
        let fenced = w.get_install_fenced();
        if let Some(mut checks) = p.checks.take() {
            if checks.generation != p.generation
                || fenced
                || !w.get_updates_visible()
                || p.ticket().is_some()
                || p.awaiting
            {
                w.set_updates_check_id("".into());
            } else if checks.tick(&w) {
                p.request_offer(&w, &commands, startup_required);
            } else {
                p.checks = Some(checks);
            }
        }
        if was_fenced && !fenced {
            // Updates that the app opened by itself, for an installation
            // confirmed elsewhere or for the outcome after a restart, did not
            // read the setting as opening Updates does.
            if w.get_updates_visible()
                && let Some(setting) = setting.borrow_mut().as_mut()
            {
                setting.read();
            }
            if let Some(host) = host.borrow_mut().as_mut() {
                host.unattended.ended(w.get_updates_visible(), now);
            }
        }
        was_fenced = fenced;
        if !fenced
            && p.ticket().is_none()
            && host
                .borrow_mut()
                .as_mut()
                .is_some_and(|host| host.closes(&w, now))
        {
            close(&w, &mut p);
        }
        super::settle_focus(&w);
        if w.get_updates_visible()
            && !p.busy
            && p.awaiting
            && p.ticket().is_some()
            && p.last_poll.elapsed() >= Duration::from_millis(250)
        {
            p.last_poll = Instant::now();
            p.busy = commands
                .try_send((p.generation, ServiceRequest::Status { schema: SCHEMA }))
                .is_ok();
        }
    });
    Runtime {
        _timer: timer,
        _server: server,
    }
}

/// Closes Updates while nothing installs.
fn close(window: &MainWindow, panel: &mut Panel) {
    window.set_updates_check_id("".into());
    panel.checks = None;
    window.set_updates_visible(false);
    panel.opening = false;
    panel.generation += 1;
    panel.busy = false;
}

fn submit(
    window: &MainWindow,
    sender: &mpsc::SyncSender<(u64, ServiceRequest)>,
    generation: u64,
    request: ServiceRequest,
) -> bool {
    match sender.try_send((generation, request)) {
        Ok(()) => true,
        Err(error) => {
            window.set_updates_message(match error {
                mpsc::TrySendError::Full(_) => "Updates is busy. Please try again.".into(),
                mpsc::TrySendError::Disconnected(_) => {
                    "The device installation service is unavailable.".into()
                }
            });
            false
        }
    }
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;

fn progress_message(phase: Phase) -> Option<&'static str> {
    Some(match phase {
        Phase::Preparing | Phase::Acknowledged => "Preparing installation…",
        Phase::CheckingPayload => "Checking the update before installation…",
        Phase::Writing => "Installing the update. Keep the device powered on.",
        Phase::Flushing => "Saving the update to storage. Keep the device powered on.",
        Phase::ReadingBack => "Verifying the installed update…",
        Phase::CheckingFilesystem => "Checking the installed filesystem…",
        Phase::RebootRequested => "Restart requested. Waiting for the device to restart…",
        Phase::RecoveryRequired => "Installation stopped. Waiting for a recovery decision…",
        _ => return None,
    })
}

/// The bar's fill from the writer's byte counts; -1 keeps it indeterminate.
fn progress_fraction(status: &Status) -> f32 {
    match (status.phase, status.written) {
        (Phase::Writing | Phase::Flushing, Some(written)) if written.total > 0 => {
            (written.bytes as f64 / written.total as f64).clamp(0.0, 1.0) as f32
        }
        _ => -1.0,
    }
}

/// The phase message with the written megabytes and percentage while writing.
fn progress_text(message: &str, status: &Status) -> String {
    match (status.phase, status.written) {
        (Phase::Writing, Some(written)) if written.total > 0 => format!(
            "{message}\n{} of {} MB written ({}%)",
            written.bytes / 1_000_000,
            written.total.div_ceil(1_000_000),
            written.bytes * 100 / written.total
        ),
        _ => message.to_owned(),
    }
}

fn failure_message(error: Failure) -> &'static str {
    match error {
        Failure::Unavailable => "Installation is not available on this device yet.",
        Failure::NormalBootRequired => {
            "The last update is waiting for a normal restart. Restart the device, then return to Updates."
        }
        Failure::NotReady => "No verified update is ready to install.",
        Failure::Busy => "The device is busy. Return to Updates to try again.",
        Failure::Expired | Failure::Stale => {
            "This installation offer has expired or changed. Return to Updates to check again."
        }
        Failure::SaveFailed => "Settings could not be saved. Installation stopped.",
        Failure::TooLate => {
            "The installation handoff is already complete. Waiting for the device service…"
        }
        _ => "The installation request was rejected. Return to Updates to check again.",
    }
}
