//! The Updates panel has no install ticket while it shows download status.
//! Closing it or changing panel generation drops the receiver, so a late
//! reply cannot replace an installation offer or a recovery outcome.
use super::*;
use spacewars_control::update_check::{Request, State};

pub(super) struct Checks {
    pub generation: u64,
    requests: mpsc::SyncSender<Request>,
    replies: mpsc::Receiver<(Request, std::io::Result<State>)>,
    pending: Option<Request>,
    action: Option<Request>,
    last_read: Option<Instant>,
    saw_progress: bool,
}

impl Checks {
    pub fn new(generation: u64) -> Self {
        Self::with_exchange(generation, |request| {
            futures_lite::future::block_on(request.send())
        })
    }

    pub(super) fn with_exchange(
        generation: u64,
        exchange: impl Fn(Request) -> std::io::Result<State> + Send + 'static,
    ) -> Self {
        let (requests, work) = mpsc::sync_channel(1);
        let (answers, replies) = mpsc::sync_channel(2);
        std::thread::spawn(move || {
            while let Ok(request) = work.recv() {
                if answers.send((request, exchange(request))).is_err() {
                    break;
                }
            }
        });
        Self {
            generation,
            requests,
            replies,
            pending: None,
            action: None,
            last_read: None,
            saw_progress: false,
        }
    }

    pub fn press(&mut self, window: &MainWindow) {
        if let Some(action) = self.action.take() {
            window.set_updates_focus(1);
            window.set_updates_check_id("".into());
            window.set_updates_message(
                match action {
                    Request::ResumeProfiles(_) => "Resuming network control…",
                    _ => "Requesting an update check…",
                }
                .into(),
            );
            self.send(window, action);
        }
    }

    fn send(&mut self, window: &MainWindow, request: Request) {
        if self.requests.try_send(request).is_ok() {
            self.pending = Some(request);
        } else {
            self.show(window, State::Unavailable);
            self.last_read = Some(Instant::now());
        }
    }

    /// Ask for a fresh install offer once a check finishes with a ready image.
    pub fn tick(&mut self, window: &MainWindow) -> bool {
        while let Ok((request, answer)) = self.replies.try_recv() {
            // A press can overtake a passive status read.
            if self.pending != Some(request) {
                continue;
            }
            self.pending = None;
            self.last_read = Some(Instant::now());
            match answer {
                Ok(State::Ready) if self.saw_progress => return true,
                Ok(state) => self.show(window, state),
                Err(_) if request == Request::Status => self.show(window, State::Unavailable),
                Err(_) => {
                    window.set_updates_message(
                        match request {
                            Request::ResumeProfiles(_) => {
                                "Could not confirm resume. Checking network status again…"
                            }
                            _ => "Could not confirm the update check. Refreshing status…",
                        }
                        .into(),
                    );
                }
            }
        }
        if self.pending.is_none()
            && self
                .last_read
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
        {
            self.send(window, Request::Status);
        }
        false
    }

    fn show(&mut self, window: &MainWindow, state: State) {
        use State::*;
        let (message, action) = match state {
            Idle => (
                "No verified update is ready to install.",
                Some(Request::Check),
            ),
            WaitingForNetwork => (
                "Waiting for a network connection. Check Wi-Fi in Settings → Network.",
                None,
            ),
            PartialOffline => (
                "Wi-Fi is off in partial offline mode. Wait for the next connection or check now.",
                Some(Request::Check),
            ),
            WaitingForTime => ("Waiting for the device clock to sync.", None),
            Checking => ("Checking for updates…", None),
            Downloading => ("Downloading an update…", None),
            Verifying => ("Verifying the download…", None),
            Ready => (
                "An update has downloaded. Reopen Updates to check whether it can be installed.",
                None,
            ),
            NetworkRefused => (
                "The network service blocked the last check. You can try again now.",
                Some(Request::Check),
            ),
            ProfilesChanged(generation) => (
                "Updates are paused because saved Wi-Fi settings changed. Resume to accept the current settings and let the device manage Wi-Fi again.",
                Some(Request::ResumeProfiles(generation)),
            ),
            Suspended => (
                "Network control is suspended. Updates are blocked until the owner checks the device network service.",
                None,
            ),
            Failed => (
                "The last update check did not finish. Try again.",
                Some(Request::Check),
            ),
            Unavailable => (
                "Update status is unavailable. Waiting for the device service…",
                None,
            ),
        };
        self.saw_progress |= matches!(
            state,
            Checking | Downloading | Verifying | WaitingForNetwork | WaitingForTime
        );
        if self.action != action && window.get_updates_focus() == 0 {
            window.set_updates_focus(1);
        }
        self.action = action;
        window.set_updates_check_id(
            match action {
                Some(Request::Check) => "updates.check",
                Some(Request::ResumeProfiles(_)) => "updates.resume",
                _ => "",
            }
            .into(),
        );
        window.set_updates_message(message.into());
    }
}
