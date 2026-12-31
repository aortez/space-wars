//! Persistent device time zone picker under System -> Time Zone (#1280).
//! Reads and writes the root-owned device service off the UI thread, updates
//! the live Clock watcher immediately on save, and degrades cleanly to a
//! read-only preview on desktop hosts where the device service is absent.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, RwLock, mpsc};
use std::time::{Duration, Instant};

use engine_common::{ClockTimeFormat, Settings};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use spacewars_control::device_time::{
    DeviceClockSnapshot, DeviceTimezone, clock_snapshot, set_timezone,
};
use spacewars_control::{UiAction, UiControl};

use crate::client_scenarios::ClockDeviceTime as DeviceTime;
use crate::{MainWindow, TimezoneRow, ui_navigation};

const SERVICE_TIMEOUT: Duration = Duration::from_secs(3);
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const STATUS_REFRESH_INTERVAL: Duration = Duration::from_secs(2);
const SYSTEM_TIMEZONE_FOCUS_INDEX: i32 = 11;

#[derive(Clone, Copy)]
struct ZoneEntry {
    zone: &'static str,
    label: &'static str,
}

#[derive(Clone, Copy)]
struct RegionEntry {
    name: &'static str,
    zones: &'static [ZoneEntry],
}

const REGIONS: &[RegionEntry] = &[
    RegionEntry {
        name: "US & Canada",
        zones: &[
            ZoneEntry {
                zone: "America/Los_Angeles",
                label: "Pacific (Los Angeles)",
            },
            ZoneEntry {
                zone: "America/Vancouver",
                label: "Pacific (Vancouver)",
            },
            ZoneEntry {
                zone: "America/Denver",
                label: "Mountain (Denver)",
            },
            ZoneEntry {
                zone: "America/Phoenix",
                label: "Arizona (Phoenix, no DST)",
            },
            ZoneEntry {
                zone: "America/Chicago",
                label: "Central (Chicago)",
            },
            ZoneEntry {
                zone: "America/New_York",
                label: "Eastern (New York)",
            },
            ZoneEntry {
                zone: "America/Toronto",
                label: "Eastern (Toronto)",
            },
            ZoneEntry {
                zone: "America/Anchorage",
                label: "Alaska (Anchorage)",
            },
            ZoneEntry {
                zone: "Pacific/Honolulu",
                label: "Hawaii (Honolulu)",
            },
            ZoneEntry {
                zone: "America/Halifax",
                label: "Atlantic (Halifax)",
            },
            ZoneEntry {
                zone: "America/St_Johns",
                label: "Newfoundland (St. John's)",
            },
        ],
    },
    RegionEntry {
        name: "Americas",
        zones: &[
            ZoneEntry {
                zone: "America/Mexico_City",
                label: "Mexico City",
            },
            ZoneEntry {
                zone: "America/Bogota",
                label: "Bogota",
            },
            ZoneEntry {
                zone: "America/Lima",
                label: "Lima",
            },
            ZoneEntry {
                zone: "America/Santiago",
                label: "Santiago",
            },
            ZoneEntry {
                zone: "America/Caracas",
                label: "Caracas",
            },
            ZoneEntry {
                zone: "America/Sao_Paulo",
                label: "Sao Paulo",
            },
            ZoneEntry {
                zone: "America/Argentina/Buenos_Aires",
                label: "Buenos Aires",
            },
            ZoneEntry {
                zone: "America/Puerto_Rico",
                label: "Puerto Rico",
            },
        ],
    },
    RegionEntry {
        name: "Europe",
        zones: &[
            ZoneEntry {
                zone: "Europe/London",
                label: "London",
            },
            ZoneEntry {
                zone: "Europe/Dublin",
                label: "Dublin",
            },
            ZoneEntry {
                zone: "Europe/Lisbon",
                label: "Lisbon",
            },
            ZoneEntry {
                zone: "Europe/Paris",
                label: "Paris",
            },
            ZoneEntry {
                zone: "Europe/Berlin",
                label: "Berlin",
            },
            ZoneEntry {
                zone: "Europe/Madrid",
                label: "Madrid",
            },
            ZoneEntry {
                zone: "Europe/Rome",
                label: "Rome",
            },
            ZoneEntry {
                zone: "Europe/Amsterdam",
                label: "Amsterdam",
            },
            ZoneEntry {
                zone: "Europe/Stockholm",
                label: "Stockholm",
            },
            ZoneEntry {
                zone: "Europe/Athens",
                label: "Athens",
            },
            ZoneEntry {
                zone: "Europe/Istanbul",
                label: "Istanbul",
            },
        ],
    },
    RegionEntry {
        name: "Asia",
        zones: &[
            ZoneEntry {
                zone: "Asia/Dubai",
                label: "Dubai",
            },
            ZoneEntry {
                zone: "Asia/Karachi",
                label: "Karachi",
            },
            ZoneEntry {
                zone: "Asia/Kolkata",
                label: "India (Kolkata)",
            },
            ZoneEntry {
                zone: "Asia/Dhaka",
                label: "Dhaka",
            },
            ZoneEntry {
                zone: "Asia/Bangkok",
                label: "Bangkok",
            },
            ZoneEntry {
                zone: "Asia/Singapore",
                label: "Singapore",
            },
            ZoneEntry {
                zone: "Asia/Hong_Kong",
                label: "Hong Kong",
            },
            ZoneEntry {
                zone: "Asia/Seoul",
                label: "Seoul",
            },
            ZoneEntry {
                zone: "Asia/Tokyo",
                label: "Tokyo",
            },
        ],
    },
    RegionEntry {
        name: "Australia & Pacific",
        zones: &[
            ZoneEntry {
                zone: "Australia/Perth",
                label: "Perth",
            },
            ZoneEntry {
                zone: "Australia/Darwin",
                label: "Darwin",
            },
            ZoneEntry {
                zone: "Australia/Adelaide",
                label: "Adelaide",
            },
            ZoneEntry {
                zone: "Australia/Brisbane",
                label: "Brisbane",
            },
            ZoneEntry {
                zone: "Australia/Sydney",
                label: "Sydney",
            },
            ZoneEntry {
                zone: "Australia/Melbourne",
                label: "Melbourne",
            },
            ZoneEntry {
                zone: "Pacific/Auckland",
                label: "Auckland",
            },
        ],
    },
    RegionEntry {
        name: "Africa & Atlantic",
        zones: &[
            ZoneEntry {
                zone: "Atlantic/Reykjavik",
                label: "Reykjavik",
            },
            ZoneEntry {
                zone: "Africa/Casablanca",
                label: "Casablanca",
            },
            ZoneEntry {
                zone: "Africa/Lagos",
                label: "Lagos",
            },
            ZoneEntry {
                zone: "Africa/Cairo",
                label: "Cairo",
            },
            ZoneEntry {
                zone: "Africa/Johannesburg",
                label: "Johannesburg",
            },
            ZoneEntry {
                zone: "Africa/Nairobi",
                label: "Nairobi",
            },
        ],
    },
    RegionEntry {
        name: "UTC",
        zones: &[ZoneEntry {
            zone: "UTC",
            label: "UTC (Coordinated Universal Time)",
        }],
    },
];

enum WorkerRequest {
    Read(u64),
    Save { generation: u64, zone: String },
}

enum WorkerReply {
    Read {
        generation: u64,
        result: Result<DeviceClockSnapshot, String>,
    },
    Saved {
        generation: u64,
        requested: String,
        result: Result<DeviceTimezone, String>,
    },
}

type Exchange = Arc<dyn Fn(ServiceCommand) -> ServiceResponse + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum ServiceCommand {
    Read,
    Save(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ServiceResponse {
    Read(Result<DeviceClockSnapshot, String>),
    Saved(Result<DeviceTimezone, String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ServiceMode {
    Checking,
    /// Kiosk device service reported a writable timezone preference.
    Writable,
    /// Device service answered, but did not provide a usable timezone preference
    /// (legacy daemon or unreadable saved state).
    Unsupported,
    /// No device service socket reachable (desktop host); show read-only preview.
    DesktopPreview,
}

struct PickerState {
    visible: bool,
    generation: u64,
    region_index: usize,
    active_zone: Option<String>,
    service_mode: ServiceMode,
    time_usable: bool,
    runtime_error: Option<String>,
    /// True while waiting on the initial read for this visit.
    initial_loading: bool,
    /// True while any worker read is currently in flight (coalesces extra reads).
    read_in_flight: bool,
    /// Another read was requested while one was in flight; dispatch once it finishes.
    pending_read: bool,
    saving: bool,
    user_navigated: bool,
    last_saved: Option<String>,
    error: Option<String>,
    last_preview_second: Option<i64>,
    next_status_refresh: Option<Instant>,
}

impl Default for PickerState {
    fn default() -> Self {
        Self {
            visible: false,
            generation: 0,
            region_index: 0,
            active_zone: None,
            service_mode: ServiceMode::Checking,
            time_usable: false,
            runtime_error: None,
            initial_loading: false,
            read_in_flight: false,
            pending_read: false,
            saving: false,
            user_navigated: false,
            last_saved: None,
            error: None,
            last_preview_second: None,
            next_status_refresh: None,
        }
    }
}

impl PickerState {
    fn can_save(&self) -> bool {
        self.service_mode == ServiceMode::Writable
    }

    fn may_show_clock_time(&self) -> bool {
        match self.service_mode {
            ServiceMode::DesktopPreview => true,
            ServiceMode::Writable | ServiceMode::Unsupported => self.time_usable,
            ServiceMode::Checking => false,
        }
    }

    fn request_read(&mut self, tx: &mpsc::Sender<WorkerRequest>) {
        if self.read_in_flight || self.saving {
            self.pending_read = true;
            return;
        }
        self.read_in_flight = true;
        self.pending_read = false;
        let _ = tx.send(WorkerRequest::Read(self.generation));
    }
}

pub(crate) fn install(window: &MainWindow, settings: Arc<RwLock<Settings>>) -> std::io::Result<()> {
    let exchange: Exchange = Arc::new(|command| {
        let socket = DeviceTime::status_socket_path();
        match command {
            ServiceCommand::Read => ServiceResponse::Read(
                clock_snapshot(&socket, SERVICE_TIMEOUT).map_err(|error| error.to_string()),
            ),
            ServiceCommand::Save(zone) => ServiceResponse::Saved(
                set_timezone(&socket, SERVICE_TIMEOUT, &zone).map_err(|error| error.to_string()),
            ),
        }
    });
    install_with_exchange(window, settings, exchange)
}

fn install_with_exchange(
    window: &MainWindow,
    settings: Arc<RwLock<Settings>>,
    exchange: Exchange,
) -> std::io::Result<()> {
    let (request_tx, request_rx) = mpsc::channel::<WorkerRequest>();
    let (reply_tx, reply_rx) = mpsc::channel::<WorkerReply>();
    std::thread::Builder::new()
        .name("timezone-controls".into())
        .spawn(move || {
            while let Ok(request) = request_rx.recv() {
                let reply = match request {
                    WorkerRequest::Read(generation) => match exchange(ServiceCommand::Read) {
                        ServiceResponse::Read(result) => WorkerReply::Read { generation, result },
                        ServiceResponse::Saved(_) => unreachable!("read returns Read"),
                    },
                    WorkerRequest::Save { generation, zone } => {
                        match exchange(ServiceCommand::Save(zone.clone())) {
                            ServiceResponse::Saved(result) => WorkerReply::Saved {
                                generation,
                                requested: zone,
                                result,
                            },
                            ServiceResponse::Read(_) => unreachable!("save returns Saved"),
                        }
                    }
                };
                if reply_tx.send(reply).is_err() {
                    break;
                }
            }
        })?;

    let state = Rc::new(RefCell::new(PickerState::default()));
    let replies = Rc::new(reply_rx);
    let timer = Rc::new(Timer::default());

    let stop_close = {
        let state = Rc::clone(&state);
        let timer = Rc::clone(&timer);
        Rc::new(move |window: &MainWindow| {
            timer.stop();
            let mut picker = state.borrow_mut();
            if picker.visible {
                picker.visible = false;
                picker.generation += 1;
                picker.initial_loading = false;
                picker.pending_read = false;
                picker.saving = false;
                picker.next_status_refresh = None;
            }
            if window.get_timezone_visible() {
                window.set_timezone_visible(false);
            }
        })
    };

    let start_open = {
        let state = Rc::clone(&state);
        let replies = Rc::clone(&replies);
        let timer = Rc::clone(&timer);
        let settings = Arc::clone(&settings);
        let request_tx = request_tx.clone();
        Rc::new(move |window: &MainWindow| {
            {
                let mut picker = state.borrow_mut();
                if picker.visible {
                    return;
                }
                timer.stop();
                picker.visible = true;
                picker.generation += 1;
                picker.service_mode = ServiceMode::Checking;
                picker.initial_loading = true;
                picker.saving = false;
                picker.user_navigated = false;
                picker.error = None;
                picker.last_saved = None;
                picker.last_preview_second = None;
                picker.next_status_refresh = None;
                if let Some(active) = picker.active_zone.clone()
                    && let Some((region_idx, zone_idx)) = find_zone(&active)
                {
                    picker.region_index = region_idx;
                    window.set_timezone_focus_index((zone_idx + 1) as i32);
                } else {
                    window.set_timezone_focus_index(0);
                }
                picker.request_read(&request_tx);
                let time_format = settings.read().unwrap().clock.time_format;
                publish(window, &mut picker, jiff::Timestamp::now(), time_format);
            }

            let poll_state = Rc::clone(&state);
            let poll_replies = Rc::clone(&replies);
            let poll_settings = Arc::clone(&settings);
            let poll_request_tx = request_tx.clone();
            let poll_weak = window.as_weak();
            timer.start(TimerMode::Repeated, POLL_INTERVAL, move || {
                let Some(window) = poll_weak.upgrade() else {
                    return;
                };
                if !window.get_timezone_visible() {
                    return;
                }
                let mut picker = poll_state.borrow_mut();
                let now = jiff::Timestamp::now();
                let monotonic_now = Instant::now();
                let time_format = poll_settings.read().unwrap().clock.time_format;
                let mut changed = false;
                while let Ok(reply) = poll_replies.try_recv() {
                    changed |= apply_reply(&window, &mut picker, reply, monotonic_now);
                }
                if picker.visible && !picker.saving && !picker.read_in_flight {
                    if picker.pending_read
                        || picker
                            .next_status_refresh
                            .is_some_and(|next| monotonic_now >= next)
                    {
                        picker.next_status_refresh = None;
                        picker.request_read(&poll_request_tx);
                    }
                }
                if changed {
                    publish(&window, &mut picker, now, time_format);
                } else if picker.last_preview_second != Some(now.as_second()) {
                    publish_preview(&window, &mut picker, now, time_format);
                }
            });
        })
    };

    {
        let weak = window.as_weak();
        let start_open = Rc::clone(&start_open);
        window.on_timezone_open(move || {
            let Some(window) = weak.upgrade() else { return };
            if window.get_launcher_busy()
                || window.get_install_fenced()
                || !window.get_sound_visible()
                || (!window.get_launcher_visible() && !window.get_ingame_menu_visible())
            {
                return;
            }
            window.set_sound_focus_index(SYSTEM_TIMEZONE_FOCUS_INDEX);
            window.set_timezone_visible(true);
            start_open(&window);
        });
    }

    {
        let weak = window.as_weak();
        let stop_close = Rc::clone(&stop_close);
        window.on_timezone_close(move || {
            let Some(window) = weak.upgrade() else { return };
            stop_close(&window);
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        let settings = Arc::clone(&settings);
        window.on_timezone_region_step(move |delta| {
            let Some(window) = weak.upgrade() else { return };
            if !window.get_timezone_visible() || window.get_install_fenced() {
                return;
            }
            let mut picker = state.borrow_mut();
            picker.user_navigated = true;
            let count = REGIONS.len() as i32;
            let next = (picker.region_index as i32 + delta.signum()).rem_euclid(count) as usize;
            picker.region_index = next;
            let focus = window.get_timezone_focus_index();
            let row_count = REGIONS[next].zones.len() as i32;
            if focus > 0 {
                window.set_timezone_focus_index(if focus > row_count { 0 } else { 1 });
            }
            let time_format = settings.read().unwrap().clock.time_format;
            publish(&window, &mut picker, jiff::Timestamp::now(), time_format);
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        let settings = Arc::clone(&settings);
        let request_tx = request_tx.clone();
        window.on_timezone_select(move |zone| {
            let Some(window) = weak.upgrade() else { return };
            if !window.get_timezone_visible() || window.get_install_fenced() {
                return;
            }
            let mut picker = state.borrow_mut();
            picker.user_navigated = true;
            let zone_str = zone.as_str();
            if let Some(pos) = REGIONS[picker.region_index]
                .zones
                .iter()
                .position(|entry| entry.zone == zone_str)
            {
                window.set_timezone_focus_index((pos + 1) as i32);
            }
            let time_format = settings.read().unwrap().clock.time_format;
            if picker.saving || picker.initial_loading {
                publish(&window, &mut picker, jiff::Timestamp::now(), time_format);
                return;
            }
            if !picker.can_save() {
                picker.error = Some("Device time zone service unavailable on this host.".into());
                publish(&window, &mut picker, jiff::Timestamp::now(), time_format);
                return;
            }
            picker.saving = true;
            picker.error = None;
            picker.last_saved = None;
            picker.next_status_refresh = None;
            let generation = picker.generation;
            let _ = request_tx.send(WorkerRequest::Save {
                generation,
                zone: zone_str.to_owned(),
            });
            publish(&window, &mut picker, jiff::Timestamp::now(), time_format);
        });
    }

    {
        let weak = window.as_weak();
        let state = Rc::clone(&state);
        let settings = Arc::clone(&settings);
        window.on_timezone_preview_refresh(move || {
            let Some(window) = weak.upgrade() else { return };
            if !window.get_timezone_visible() {
                return;
            }
            let mut picker = state.borrow_mut();
            picker.user_navigated = true;
            let time_format = settings.read().unwrap().clock.time_format;
            publish_preview(&window, &mut picker, jiff::Timestamp::now(), time_format);
        });
    }

    let weak = window.as_weak();
    window.on_timezone_visibility_changed(move || {
        let Some(window) = weak.upgrade() else { return };
        if !window.get_timezone_visible() {
            stop_close(&window);
            return;
        }
        start_open(&window);
    });

    Ok(())
}

fn apply_reply(
    window: &MainWindow,
    picker: &mut PickerState,
    reply: WorkerReply,
    monotonic_now: Instant,
) -> bool {
    match reply {
        WorkerReply::Read { generation, result } => {
            picker.read_in_flight = false;
            if generation != picker.generation || !picker.visible {
                return false;
            }
            picker.initial_loading = false;
            picker.next_status_refresh = Some(monotonic_now + STATUS_REFRESH_INTERVAL);
            match result {
                Ok(snapshot) => {
                    picker.time_usable = snapshot.usable;
                    match snapshot.timezone {
                        Some(tz) => {
                            picker.service_mode = ServiceMode::Writable;
                            picker.error = None;
                            picker.runtime_error = tz.runtime_error;
                            let changed_zone =
                                picker.active_zone.as_deref() != Some(tz.zone.as_str());
                            picker.active_zone = Some(tz.zone.clone());
                            if changed_zone
                                && !picker.user_navigated
                                && let Some((region_idx, zone_idx)) = find_zone(&tz.zone)
                            {
                                picker.region_index = region_idx;
                                window.set_timezone_focus_index((zone_idx + 1) as i32);
                            }
                        }
                        None => {
                            picker.service_mode = ServiceMode::Unsupported;
                            picker.active_zone = None;
                            picker.runtime_error = None;
                        }
                    }
                }
                Err(_) => {
                    picker.service_mode = ServiceMode::DesktopPreview;
                    picker.time_usable = true;
                    picker.runtime_error = None;
                    picker.active_zone = host_timezone_name();
                }
            }
            true
        }
        WorkerReply::Saved {
            generation,
            requested,
            result,
        } => {
            if generation != picker.generation || !picker.visible {
                return false;
            }
            picker.saving = false;
            picker.next_status_refresh = Some(monotonic_now + STATUS_REFRESH_INTERVAL);
            match result {
                Ok(saved) => {
                    picker.service_mode = ServiceMode::Writable;
                    picker.error = None;
                    picker.runtime_error = saved.runtime_error.clone();
                    picker.active_zone = Some(saved.zone.clone());
                    picker.last_saved = Some(saved.zone.clone());
                    DeviceTime::notify_saved_timezone(&saved);
                }
                Err(error) => {
                    picker.error = Some(format!("Could not save {requested}: {error}"));
                    // Refresh status so a partially persisted save with runtime_error is visible.
                    picker.pending_read = true;
                }
            }
            true
        }
    }
}

fn host_timezone_name() -> Option<String> {
    jiff::tz::TimeZone::system()
        .iana_name()
        .map(ToOwned::to_owned)
}

fn find_zone(zone: &str) -> Option<(usize, usize)> {
    for (region_idx, region) in REGIONS.iter().enumerate() {
        if let Some(zone_idx) = region.zones.iter().position(|entry| entry.zone == zone) {
            return Some((region_idx, zone_idx));
        }
    }
    None
}

fn friendly_zone_label(zone: &str) -> &str {
    find_zone(zone)
        .map(|(r, z)| REGIONS[r].zones[z].label)
        .unwrap_or(zone)
}

fn publish(
    window: &MainWindow,
    picker: &mut PickerState,
    now: jiff::Timestamp,
    time_format: ClockTimeFormat,
) {
    let region = &REGIONS[picker.region_index];
    let show_clock = picker.may_show_clock_time();
    window.set_timezone_region(region.name.into());
    window.set_timezone_busy(picker.initial_loading || picker.saving);
    window.set_timezone_available(picker.can_save());
    window.set_timezone_active_zone(picker.active_zone.as_deref().unwrap_or("").into());
    let rows: Vec<TimezoneRow> = region
        .zones
        .iter()
        .map(|entry| {
            let offset = if show_clock {
                format_zone_preview(now, entry.zone, time_format)
                    .map(|preview| preview.offset_badge)
                    .unwrap_or_default()
            } else {
                String::new()
            };
            TimezoneRow {
                id: format!("timezone.zone.{}", entry.zone).into(),
                zone: entry.zone.into(),
                label: entry.label.into(),
                offset: offset.into(),
                active: picker.active_zone.as_deref() == Some(entry.zone),
            }
        })
        .collect();
    window.set_timezone_rows(ModelRc::new(VecModel::from(rows)));

    let (status, is_error) = if picker.saving {
        ("Saving time zone…".to_owned(), false)
    } else if picker.initial_loading {
        ("Checking device time zone…".to_owned(), false)
    } else if let Some(error) = &picker.error {
        (error.clone(), true)
    } else if let Some(runtime_error) = &picker.runtime_error {
        (
            format!("Saved, waiting to apply system clock ({runtime_error})"),
            true,
        )
    } else if let Some(saved) = &picker.last_saved {
        (
            format!("Saved · {} ({saved})", friendly_zone_label(saved)),
            false,
        )
    } else {
        match picker.service_mode {
            ServiceMode::Checking => ("Checking device time zone…".to_owned(), false),
            ServiceMode::DesktopPreview => (
                "Device service unavailable · Read-only preview".to_owned(),
                false,
            ),
            ServiceMode::Unsupported => ("Device time zone service unavailable".to_owned(), true),
            ServiceMode::Writable => (
                "Tap or press A on a time zone to save immediately".to_owned(),
                false,
            ),
        }
    };
    window.set_timezone_status(status.into());
    window.set_timezone_error(is_error);

    publish_preview(window, picker, now, time_format);
}

fn publish_preview(
    window: &MainWindow,
    picker: &mut PickerState,
    now: jiff::Timestamp,
    time_format: ClockTimeFormat,
) {
    picker.last_preview_second = Some(now.as_second());
    let show_clock = picker.may_show_clock_time();
    let subtitle = if picker.initial_loading && picker.active_zone.is_none() {
        "Checking device time zone…".to_owned()
    } else if let Some(active) = picker.active_zone.as_deref() {
        let label = friendly_zone_label(active);
        if !show_clock {
            format!("Current: {label} · Time not yet synced")
        } else {
            match format_zone_preview(now, active, time_format) {
                Some(preview) if picker.can_save() => {
                    format!("Current: {label} · {}", preview.short_time)
                }
                Some(preview) => format!("Host: {label} · {}", preview.short_time),
                None => format!("Current: {label}"),
            }
        }
    } else if picker.service_mode == ServiceMode::Unsupported {
        "Time zone setting unavailable on this service".to_owned()
    } else {
        "Choose a local time zone".to_owned()
    };
    window.set_timezone_subtitle(subtitle.into());

    let focus = window.get_timezone_focus_index();
    let region = &REGIONS[picker.region_index];
    let preview_zone = if focus >= 1 && (focus as usize) <= region.zones.len() {
        Some(region.zones[(focus - 1) as usize].zone)
    } else {
        picker.active_zone.as_deref()
    };

    if let Some(zone) = preview_zone {
        let label = friendly_zone_label(zone);
        let heading = if label == zone {
            zone.to_owned()
        } else {
            format!("{label} · {zone}")
        };
        let clock_text = if !show_clock {
            if picker.initial_loading {
                "Checking device time…".to_owned()
            } else {
                "Time not yet synced (--:--)".to_owned()
            }
        } else {
            format_zone_preview(now, zone, time_format)
                .map(|preview| preview.full_line)
                .unwrap_or_else(|| "Preview unavailable".to_owned())
        };
        window.set_timezone_preview_title(heading.into());
        window.set_timezone_preview_time(clock_text.into());
    } else {
        window.set_timezone_preview_title("Select a region or time zone".into());
        window.set_timezone_preview_time(SharedString::default());
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ZonePreview {
    short_time: String,
    full_line: String,
    offset_badge: String,
}

fn format_zone_preview(
    now: jiff::Timestamp,
    zone: &str,
    time_format: ClockTimeFormat,
) -> Option<ZonePreview> {
    let tz = jiff::tz::TimeZone::get(zone).ok()?;
    let zoned = now.to_zoned(tz);
    let hour = zoned.hour();
    let minute = zoned.minute();
    let clock = match time_format {
        ClockTimeFormat::TwelveHour => {
            let (hour12, period) = match hour {
                0 => (12, "AM"),
                1..=11 => (hour, "AM"),
                12 => (12, "PM"),
                _ => (hour - 12, "PM"),
            };
            format!("{hour12}:{minute:02} {period}")
        }
        ClockTimeFormat::TwentyFourHour => format!("{hour:02}:{minute:02}"),
    };

    let weekday = match zoned.weekday() {
        jiff::civil::Weekday::Monday => "Mon",
        jiff::civil::Weekday::Tuesday => "Tue",
        jiff::civil::Weekday::Wednesday => "Wed",
        jiff::civil::Weekday::Thursday => "Thu",
        jiff::civil::Weekday::Friday => "Fri",
        jiff::civil::Weekday::Saturday => "Sat",
        jiff::civil::Weekday::Sunday => "Sun",
    };
    let month = match zoned.month() {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    };
    let day = zoned.day();
    let utc_offset = format_utc_offset(zoned.offset().seconds());
    let abbr = zoned.strftime("%Z").to_string();
    let has_alpha_abbr = !abbr.is_empty() && abbr.chars().any(|ch| ch.is_ascii_alphabetic());

    let short_time = if has_alpha_abbr {
        format!("{clock} {abbr}")
    } else {
        format!("{clock} {utc_offset}")
    };
    let full_line = format!("{short_time} · {weekday} {month} {day}");
    let offset_badge = if has_alpha_abbr && abbr != utc_offset {
        format!("{abbr} · {utc_offset}")
    } else {
        utc_offset
    };

    Some(ZonePreview {
        short_time,
        full_line,
        offset_badge,
    })
}

fn format_utc_offset(seconds: i32) -> String {
    if seconds == 0 {
        return "UTC".to_owned();
    }
    let sign = if seconds > 0 { '+' } else { '-' };
    let total_minutes = seconds.unsigned_abs() / 60;
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;
    if minutes == 0 {
        format!("UTC{sign}{hours}")
    } else {
        format!("UTC{sign}{hours}:{minutes:02}")
    }
}

pub(crate) fn handle_action(window: &MainWindow, action: UiAction) {
    let rows = window.get_timezone_rows();
    let row_count = rows.row_count() as i32;
    let total = row_count + 2;
    let index = window.get_timezone_focus_index().clamp(0, total - 1);
    match action {
        UiAction::Up | UiAction::Down => {
            let next = ui_navigation::moved_selection(
                index,
                total,
                if action == UiAction::Up { -1 } else { 1 },
            );
            window.set_timezone_focus_index(next);
            window.invoke_timezone_preview_refresh();
        }
        UiAction::Left | UiAction::Right if index == 0 => {
            window.invoke_timezone_region_step(if action == UiAction::Left { -1 } else { 1 });
        }
        UiAction::Confirm => {
            if index == 0 {
                window.invoke_timezone_region_step(1);
            } else if index >= 1 && index <= row_count {
                if let Some(row) = rows.row_data((index - 1) as usize) {
                    window.invoke_timezone_select(row.zone);
                }
            } else {
                window.invoke_timezone_close();
            }
        }
        UiAction::Back | UiAction::Controls => {
            window.invoke_timezone_close();
        }
        UiAction::Start => {
            window.invoke_timezone_close();
            window.set_sound_visible(false);
            if !window.get_launcher_visible() {
                window.invoke_ingame_resume();
            }
        }
        _ => {}
    }
}

pub(crate) fn inventory(window: &MainWindow) -> Vec<UiControl> {
    let region = window.get_timezone_region().to_string();
    let selectable = window.get_timezone_available() && !window.get_timezone_busy();
    let rows = window.get_timezone_rows();
    let mut controls = Vec::with_capacity(rows.row_count() + 4);
    controls.push(UiControl::new("timezone.region.previous", "‹", true).with_value(region.clone()));
    controls.push(UiControl::new("timezone.region.next", "›", true).with_value(region));
    for idx in 0..rows.row_count() {
        if let Some(row) = rows.row_data(idx) {
            let value = if row.active {
                "current".to_owned()
            } else {
                row.offset.to_string()
            };
            controls.push(
                UiControl::new(row.id.to_string(), row.label.to_string(), selectable)
                    .with_value(value),
            );
        }
    }
    controls.push(UiControl::new("timezone.back", "Back", true));
    let active = window.get_timezone_active_zone().to_string();
    let status = window.get_timezone_status().to_string();
    controls.push(
        UiControl::new("timezone.status", "Status", false).with_value(if !active.is_empty() {
            active
        } else {
            status
        }),
    );
    controls
}

pub(crate) fn selected_control(window: &MainWindow) -> Option<String> {
    let rows = window.get_timezone_rows();
    let row_count = rows.row_count() as i32;
    let index = window.get_timezone_focus_index();
    if index == 0 {
        Some("timezone.region".into())
    } else if index >= 1 && index <= row_count {
        rows.row_data((index - 1) as usize)
            .map(|row| row.id.to_string())
    } else if index == row_count + 1 {
        Some("timezone.back".into())
    } else {
        None
    }
}

pub(crate) fn activate(window: &MainWindow, control_id: &str) -> bool {
    if !window.get_timezone_visible() || window.get_install_fenced() {
        return false;
    }
    match control_id {
        "timezone.region.previous" => {
            window.set_timezone_focus_index(0);
            handle_action(window, UiAction::Left);
            true
        }
        "timezone.region.next" => {
            window.set_timezone_focus_index(0);
            handle_action(window, UiAction::Right);
            true
        }
        "timezone.back" => {
            let back_index = window.get_timezone_rows().row_count() as i32 + 1;
            window.set_timezone_focus_index(back_index);
            handle_action(window, UiAction::Confirm);
            true
        }
        _ => {
            if !window.get_timezone_available() || window.get_timezone_busy() {
                return false;
            }
            let rows = window.get_timezone_rows();
            for idx in 0..rows.row_count() {
                if let Some(row) = rows.row_data(idx)
                    && row.id.as_str() == control_id
                {
                    window.set_timezone_focus_index((idx + 1) as i32);
                    window.invoke_timezone_select(row.zone);
                    return true;
                }
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UserActivity;
    use std::cell::Cell;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[test]
    fn curated_catalog_has_unique_valid_iana_zones() {
        let mut seen = HashSet::new();
        let sample: jiff::Timestamp = "2026-07-04T18:30:00Z".parse().unwrap();
        for region in REGIONS {
            assert!(!region.zones.is_empty(), "empty region {}", region.name);
            for entry in region.zones {
                assert!(seen.insert(entry.zone), "duplicate timezone {}", entry.zone);
                assert!(
                    jiff::tz::TimeZone::get(entry.zone).is_ok(),
                    "zoneinfo missing curated timezone {}",
                    entry.zone
                );
                let preview =
                    format_zone_preview(sample, entry.zone, ClockTimeFormat::TwelveHour).unwrap();
                assert!(!preview.full_line.is_empty());
                assert!(!preview.offset_badge.is_empty());
            }
        }
        assert_eq!(find_zone("America/Los_Angeles"), Some((0, 0)));
        assert_eq!(find_zone("UTC"), Some((REGIONS.len() - 1, 0)));
    }

    #[test]
    fn preview_formats_twelve_and_twenty_four_hour_and_fractional_offsets() {
        let instant: jiff::Timestamp = "2026-01-15T18:05:00Z".parse().unwrap();
        let la_12 =
            format_zone_preview(instant, "America/Los_Angeles", ClockTimeFormat::TwelveHour)
                .unwrap();
        assert_eq!(la_12.short_time, "10:05 AM PST");
        assert_eq!(la_12.full_line, "10:05 AM PST · Thu Jan 15");
        assert_eq!(la_12.offset_badge, "PST · UTC-8");

        let la_24 = format_zone_preview(
            instant,
            "America/Los_Angeles",
            ClockTimeFormat::TwentyFourHour,
        )
        .unwrap();
        assert_eq!(la_24.short_time, "10:05 PST");

        let india =
            format_zone_preview(instant, "Asia/Kolkata", ClockTimeFormat::TwentyFourHour).unwrap();
        assert_eq!(india.short_time, "23:35 IST");
        assert_eq!(india.offset_badge, "IST · UTC+5:30");

        let utc = format_zone_preview(instant, "UTC", ClockTimeFormat::TwentyFourHour).unwrap();
        assert_eq!(utc.short_time, "18:05 UTC");
        assert_eq!(utc.offset_badge, "UTC");
    }

    struct TestPlatform(std::time::Instant);

    impl slint::platform::Platform for TestPlatform {
        fn create_window_adapter(
            &self,
        ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::platform::PlatformError>
        {
            use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
            Ok(MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer))
        }

        fn duration_since_start(&self) -> Duration {
            self.0.elapsed()
        }
    }

    fn test_window() -> MainWindow {
        let _ = slint::platform::set_platform(Box::new(TestPlatform(std::time::Instant::now())));
        let window = MainWindow::new().unwrap();
        window
            .window()
            .set_size(slint::LogicalSize::new(800.0, 480.0));
        window
    }

    fn wait_idle(window: &MainWindow) {
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while window.get_timezone_busy() {
            assert!(std::time::Instant::now() < deadline, "worker timed out");
            slint::platform::update_timers_and_animations();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn pump_until(predicate: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !predicate() {
            assert!(std::time::Instant::now() < deadline, "condition timed out");
            slint::platform::update_timers_and_animations();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn picker_round_trips_region_switch_focus_restore_and_save_via_exchange() {
        let saved_zone = Arc::new(std::sync::Mutex::new((
            1u64,
            "America/Los_Angeles".to_owned(),
        )));
        let store = Arc::clone(&saved_zone);
        let exchange: Exchange = Arc::new(move |command| match command {
            ServiceCommand::Read => {
                let (generation, zone) = store.lock().unwrap().clone();
                ServiceResponse::Read(Ok(DeviceClockSnapshot {
                    usable: true,
                    timezone: Some(DeviceTimezone {
                        generation,
                        zone,
                        runtime_error: None,
                    }),
                    network: None,
                }))
            }
            ServiceCommand::Save(zone) => {
                let mut guard = store.lock().unwrap();
                guard.0 += 1;
                guard.1 = zone.clone();
                ServiceResponse::Saved(Ok(DeviceTimezone {
                    generation: guard.0,
                    zone,
                    runtime_error: None,
                }))
            }
        });

        let window = test_window();
        let settings = Arc::new(RwLock::new(Settings::default()));
        install_with_exchange(&window, settings, exchange).unwrap();

        window.set_launcher_visible(true);
        window.set_sound_visible(true);
        // Simulate tapping Time Zone while System focus was still on Auto-start (4).
        window.set_sound_focus_index(4);
        window.invoke_timezone_open();
        assert!(window.get_timezone_visible());
        assert_eq!(window.get_sound_focus_index(), SYSTEM_TIMEZONE_FOCUS_INDEX);

        wait_idle(&window);
        assert!(window.get_timezone_available());
        assert_eq!(window.get_timezone_active_zone(), "America/Los_Angeles");
        assert_eq!(window.get_timezone_region(), "US & Canada");
        assert_eq!(
            selected_control(&window).as_deref(),
            Some("timezone.zone.America/Los_Angeles")
        );

        // Select Eastern (New York) via control ID activation.
        assert!(activate(&window, "timezone.zone.America/New_York"));
        wait_idle(&window);
        assert_eq!(window.get_timezone_active_zone(), "America/New_York");
        assert_eq!(saved_zone.lock().unwrap().1, "America/New_York");
        assert!(window.get_timezone_status().contains("Saved"));

        // Switch region to Europe via activation.
        assert!(activate(&window, "timezone.region.next"));
        assert_eq!(window.get_timezone_region(), "Americas");
        assert!(activate(&window, "timezone.region.next"));
        assert_eq!(window.get_timezone_region(), "Europe");
        assert!(
            inventory(&window)
                .iter()
                .any(|c| c.id == "timezone.zone.Europe/London" && c.enabled)
        );

        // Back closes Time Zone and leaves System focused on Time Zone.
        assert!(activate(&window, "timezone.back"));
        assert!(!window.get_timezone_visible());
        assert!(window.get_sound_visible());
        assert_eq!(window.get_sound_focus_index(), SYSTEM_TIMEZONE_FOCUS_INDEX);
    }

    #[test]
    fn picker_hides_untrusted_time_rejects_legacy_service_and_handles_errors() {
        // Kiosk with usable=false hides clock time/date but still allows picking a zone.
        let unsynced: Exchange = Arc::new(|command| match command {
            ServiceCommand::Read => ServiceResponse::Read(Ok(DeviceClockSnapshot {
                usable: false,
                timezone: Some(DeviceTimezone {
                    generation: 1,
                    zone: "America/Los_Angeles".into(),
                    runtime_error: None,
                }),
                network: None,
            })),
            ServiceCommand::Save(zone) => ServiceResponse::Saved(Ok(DeviceTimezone {
                generation: 2,
                zone,
                runtime_error: None,
            })),
        });
        let window = test_window();
        let settings = Arc::new(RwLock::new(Settings::default()));
        install_with_exchange(&window, Arc::clone(&settings), unsynced).unwrap();
        window.set_launcher_visible(true);
        window.set_sound_visible(true);
        window.invoke_timezone_open();
        wait_idle(&window);
        assert!(window.get_timezone_available());
        assert!(window.get_timezone_subtitle().contains("not yet synced"));
        assert!(window.get_timezone_preview_time().contains("--:--"));
        assert!(activate(&window, "timezone.zone.America/New_York"));
        wait_idle(&window);
        assert_eq!(window.get_timezone_active_zone(), "America/New_York");

        // Legacy schema-1 status without timezone disables saving cleanly.
        let legacy: Exchange = Arc::new(|command| match command {
            ServiceCommand::Read => ServiceResponse::Read(Ok(DeviceClockSnapshot {
                usable: true,
                timezone: None,
                network: None,
            })),
            ServiceCommand::Save(_) => ServiceResponse::Saved(Err("unavailable".into())),
        });
        let window_legacy = test_window();
        install_with_exchange(&window_legacy, Arc::clone(&settings), legacy).unwrap();
        window_legacy.set_launcher_visible(true);
        window_legacy.set_sound_visible(true);
        window_legacy.invoke_timezone_open();
        wait_idle(&window_legacy);
        assert!(!window_legacy.get_timezone_available());
        assert!(window_legacy.get_timezone_error());
        assert!(!activate(&window_legacy, "timezone.zone.America/New_York"));

        // Desktop without device socket enters read-only preview.
        let unavailable: Exchange = Arc::new(|command| match command {
            ServiceCommand::Read => ServiceResponse::Read(Err("No such file or directory".into())),
            ServiceCommand::Save(_) => {
                ServiceResponse::Saved(Err("No such file or directory".into()))
            }
        });
        let window_desktop = test_window();
        install_with_exchange(&window_desktop, Arc::clone(&settings), unavailable).unwrap();
        window_desktop.set_launcher_visible(true);
        window_desktop.set_sound_visible(true);
        window_desktop.invoke_timezone_open();
        wait_idle(&window_desktop);
        assert!(!window_desktop.get_timezone_available());
        assert!(window_desktop.get_timezone_status().contains("unavailable"));
        assert!(activate(&window_desktop, "timezone.region.next"));
        assert_eq!(window_desktop.get_timezone_region(), "Americas");
        assert!(!activate(
            &window_desktop,
            "timezone.zone.America/Mexico_City"
        ));
        assert!(activate(&window_desktop, "timezone.back"));
        assert!(!window_desktop.get_timezone_visible());

        // Save error keeps the previous active zone and reports the error.
        let failing_save: Exchange = Arc::new(|command| match command {
            ServiceCommand::Read => ServiceResponse::Read(Ok(DeviceClockSnapshot {
                usable: true,
                timezone: Some(DeviceTimezone {
                    generation: 1,
                    zone: "America/Chicago".into(),
                    runtime_error: None,
                }),
                network: None,
            })),
            ServiceCommand::Save(_) => ServiceResponse::Saved(Err("permission denied".into())),
        });
        let window2 = test_window();
        install_with_exchange(&window2, settings, failing_save).unwrap();
        window2.set_launcher_visible(true);
        window2.set_sound_visible(true);
        window2.invoke_timezone_open();
        wait_idle(&window2);
        assert_eq!(window2.get_timezone_active_zone(), "America/Chicago");
        assert!(activate(&window2, "timezone.zone.America/New_York"));
        wait_idle(&window2);
        assert!(window2.get_timezone_error());
        assert!(window2.get_timezone_status().contains("Could not save"));
        assert_eq!(window2.get_timezone_active_zone(), "America/Chicago");
    }

    #[test]
    fn rapid_open_close_reopen_coalesces_reads_and_refreshes_fresh_zone() {
        let current = Arc::new(std::sync::Mutex::new((1u64, "America/St_Johns".to_owned())));
        let reads = Arc::new(AtomicUsize::new(0));
        let slow = Arc::new(AtomicBool::new(true));
        let store = Arc::clone(&current);
        let read_count = Arc::clone(&reads);
        let slow_flag = Arc::clone(&slow);
        let exchange: Exchange = Arc::new(move |command| match command {
            ServiceCommand::Read => {
                read_count.fetch_add(1, Ordering::SeqCst);
                if slow_flag.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(80));
                }
                let (generation, zone) = store.lock().unwrap().clone();
                ServiceResponse::Read(Ok(DeviceClockSnapshot {
                    usable: true,
                    timezone: Some(DeviceTimezone {
                        generation,
                        zone,
                        runtime_error: None,
                    }),
                    network: None,
                }))
            }
            ServiceCommand::Save(_) => ServiceResponse::Saved(Err("unused".into())),
        });

        let window = test_window();
        let settings = Arc::new(RwLock::new(Settings::default()));
        install_with_exchange(&window, settings, exchange).unwrap();
        window.set_launcher_visible(true);
        window.set_sound_visible(true);

        // Queue several open/close cycles without pumping the event loop in between.
        for _ in 0..4 {
            window.invoke_timezone_open();
            handle_action(&window, UiAction::Back);
            assert!(!window.get_timezone_visible());
        }
        // Switch service zone before the final reopen.
        *current.lock().unwrap() = (2, "Asia/Tokyo".to_owned());
        slow.store(false, Ordering::SeqCst);
        window.invoke_timezone_open();

        pump_until(|| window.get_timezone_active_zone() == "Asia/Tokyo");
        assert!(
            reads.load(Ordering::SeqCst) <= 2,
            "expected coalesced reads, got {}",
            reads.load(Ordering::SeqCst)
        );
    }

    #[test]
    fn touching_a_timezone_row_reports_user_activity_and_postpones_countdown() {
        use slint::platform::{PointerEventButton, WindowEvent};

        let saves = Arc::new(AtomicUsize::new(0));
        let save_count = Arc::clone(&saves);
        let exchange: Exchange = Arc::new(move |command| match command {
            ServiceCommand::Read => ServiceResponse::Read(Ok(DeviceClockSnapshot {
                usable: true,
                timezone: Some(DeviceTimezone {
                    generation: 1,
                    zone: "America/Los_Angeles".into(),
                    runtime_error: None,
                }),
                network: None,
            })),
            ServiceCommand::Save(zone) => {
                save_count.fetch_add(1, Ordering::SeqCst);
                ServiceResponse::Saved(Ok(DeviceTimezone {
                    generation: 2,
                    zone,
                    runtime_error: None,
                }))
            }
        });

        let window = test_window();
        let settings = Arc::new(RwLock::new(Settings::default()));
        install_with_exchange(&window, settings, exchange).unwrap();
        window.set_launcher_visible(true);
        window.set_sound_visible(true);
        window.show().unwrap();
        window.invoke_timezone_open();
        wait_idle(&window);
        window.window().take_snapshot().unwrap();

        // Simulate an active unattended install countdown that consumes the first tap.
        let notifications = Rc::new(Cell::new(0usize));
        let consume = Rc::new(Cell::new(true));
        let n_cb = Rc::clone(&notifications);
        let c_cb = Rc::clone(&consume);
        window.global::<UserActivity>().on_notify(move || {
            n_cb.set(n_cb.get() + 1);
            c_cb.get()
        });

        // First timezone row sits at MenuPage y = 12 (800x480 -> height 456) + 184 + 22 = 218.
        let pos = slint::LogicalPosition::new(400.0, 218.0);
        window.window().dispatch_event(WindowEvent::PointerPressed {
            position: pos,
            button: PointerEventButton::Left,
        });
        // Slint's Flickable briefly delays forwarding PointerEventKind.down to child
        // TouchAreas while disambiguating a tap from a drag.
        pump_until(|| window.global::<UserActivity>().get_pointer_held());
        assert!(notifications.get() >= 1);

        window
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position: pos,
                button: PointerEventButton::Left,
            });
        assert!(!window.global::<UserActivity>().get_pointer_held());
        assert!(notifications.get() >= 2);
        // Because notify() returned true (postponing an install countdown), the tap did not save.
        assert_eq!(saves.load(Ordering::SeqCst), 0);

        // Once no countdown is active, tapping the row saves normally.
        consume.set(false);
        window.window().dispatch_event(WindowEvent::PointerPressed {
            position: pos,
            button: PointerEventButton::Left,
        });
        window
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position: pos,
                button: PointerEventButton::Left,
            });
        pump_until(|| saves.load(Ordering::SeqCst) == 1);
    }
}
