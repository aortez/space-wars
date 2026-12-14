use crate::{
    MainWindow, NetworkRow,
    stations::{Command, Station, View, Worker},
};
use sha2::{Digest, Sha256};
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use spacewars_control::{UiAction, UiControl};
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

fn join_id(station: &Station) -> String {
    let digest = Sha256::digest(format!("{}@{}", station.name, station.address));
    format!("stations.join.{}", &format!("{digest:x}")[..16])
}

pub(crate) fn publish(window: &MainWindow, view: &View) {
    let peer = view.nes.as_ref();
    let connection = peer.map(|p| p.connection.to_string()).unwrap_or_default();
    if window.get_nes_connection().as_str() != connection {
        window.set_nes_linked(false);
        window.set_nes_connection(connection.into());
    }
    window.set_nes_peer(peer.map(|p| p.name.as_str()).unwrap_or_default().into());
    let guest_names: Vec<slint::SharedString> = if view.is_host {
        view.connected_peers
            .iter()
            .map(|(name, _)| slint::SharedString::from(name.as_str()))
            .collect()
    } else {
        Vec::new()
    };
    window.set_stations_remote_guests(ModelRc::new(VecModel::from(guest_names.clone())));
    // Reset any stale remote seat choice in the launcher if its guest left.
    for (current, fallback, setter) in [
        (
            window.get_launcher_p1_controller().to_string(),
            "human",
            MainWindow::set_launcher_p1_controller as fn(&MainWindow, slint::SharedString),
        ),
        (
            window.get_launcher_p2_controller().to_string(),
            "human",
            MainWindow::set_launcher_p2_controller as fn(&MainWindow, slint::SharedString),
        ),
        (
            window.get_launcher_p3_controller().to_string(),
            "value v13",
            MainWindow::set_launcher_p3_controller as fn(&MainWindow, slint::SharedString),
        ),
        (
            window.get_launcher_p4_controller().to_string(),
            "value v13",
            MainWindow::set_launcher_p4_controller as fn(&MainWindow, slint::SharedString),
        ),
    ] {
        if let Some((station, _)) = current.split_once(" · P")
            && !guest_names.iter().any(|g| g.as_str() == station)
        {
            setter(window, fallback.into());
        }
    }
    let mut rows = Vec::new();
    let mut add = |id: String, label: &str, detail: &str| {
        rows.push(NetworkRow {
            id: id.into(),
            label: label.into(),
            detail: detail.into(),
            enabled: true,
            ..NetworkRow::default()
        });
    };
    let mut status = view.status.clone();
    let mut notice = String::new();
    let mut chess_notice = false;
    if let Some((id, name)) = &view.request {
        status = format!("{name} wants to join. Only accept a request you expect.");
        notice = format!("{name} wants to join. Open Stations in App Settings.");
        // A newly arrived request must never put Accept under the cursor.
        add(format!("stations.decline.{id}"), "Decline", "");
        add(format!("stations.accept.{id}"), "Accept", "");
    } else if !view.members.is_empty() {
        status = format!("Connected · {}", view.members.join(" · "));
        if !view.status.is_empty() {
            status.push('\n');
            status.push_str(&view.status);
        }
        if let Some((peer, _, crate::stations::chess::Invitation::Received)) =
            &view.chess.invitation
        {
            chess_notice = true;
            notice = format!("{peer} invited you to play. Open Chess to reply.");
            status.push_str(&format!("\n{notice}"));
        }
        if let Some(peer) = peer.filter(|p| p.invited) {
            notice = format!(
                "{} is waiting. Open NES Library and choose Play with {}.",
                peer.name, peer.name
            );
            status.push_str(&format!("\n{notice}"));
        }
        if !view.is_host
            && let Some(offer) = &view.remote_offer
            && !window.get_remote_guest_active()
        {
            let my_seats = offer.seats_for_station(&view.name);
            let (action_label, detail, banner) = if !my_seats.is_empty() {
                let seat_text = my_seats
                    .iter()
                    .map(|s| format!("Player {}", s + 1))
                    .collect::<Vec<_>>()
                    .join(" & ");
                (
                    format!("Play {}", offer.scenario_name),
                    format!("Hosted by {} · {}", offer.host_name, seat_text),
                    format!(
                        "{} is running {} ({}). Open Stations to join.",
                        offer.host_name, offer.scenario_name, seat_text
                    ),
                )
            } else if offer.scenario_id == "pizza" {
                (
                    format!("Play {}", offer.scenario_name),
                    format!("Hosted by {} · Shared sandbox", offer.host_name),
                    format!(
                        "{} is running {} (shared sandbox). Open Stations to join.",
                        offer.host_name, offer.scenario_name
                    ),
                )
            } else {
                (
                    format!("Watch {}", offer.scenario_name),
                    format!("Hosted by {}", offer.host_name),
                    format!(
                        "{} is running {}. Open Stations to watch.",
                        offer.host_name, offer.scenario_name
                    ),
                )
            };
            notice = banner;
            add("stations.remote.join".into(), &action_label, &detail);
        }
        add("stations.leave".into(), "Leave session", "");
    } else if view.waiting {
        status = "Waiting for the other station…".into();
        add("stations.cancel".into(), "Cancel request", "");
    } else {
        for (station, saved) in &view.stations {
            add(
                join_id(station),
                &station.name,
                if *saved {
                    "Saved · Ask to join"
                } else {
                    "Nearby · Ask to join"
                },
            );
        }
    }
    add("stations.back".into(), "Back", "");
    window.set_stations_active(window.get_stations_visible() || !view.members.is_empty());
    window.set_stations_notice(notice.into());
    window.set_stations_chess_notice(chess_notice);
    window.set_stations_name(view.name.clone().into());
    window.set_stations_status(status.into());
    let previous = window
        .get_stations_rows()
        .row_data(window.get_stations_focus_index() as usize);
    let focus = rows
        .iter()
        .position(|r| previous.as_ref().is_some_and(|p| p.id == r.id))
        .unwrap_or(0);
    window.set_stations_rows(ModelRc::new(VecModel::from(rows)));
    window.set_stations_focus_index(focus as i32);
}

#[derive(Clone, Default)]
pub struct Link(pub Rc<RefCell<Option<Worker>>>);

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Stations")
    }
}

pub(crate) fn install(window: &MainWindow, dir: PathBuf, link: Link) {
    let weak = window.as_weak();
    window.on_stations_open(move || {
        if let Some(w) = weak.upgrade() {
            w.set_sound_focus_index(10);
            w.set_stations_visible(true);
        }
    });
    let worker = link.0;
    let weak = window.as_weak();
    let session = worker.clone();
    window.on_stations_command(move |id| {
        let Some(w) = weak.upgrade() else { return };
        if !w.get_stations_visible() || w.get_install_fenced() {
            return;
        }
        if id == "stations.back" {
            w.set_stations_visible(false);
            return;
        }
        if id == "stations.remote.join" {
            w.invoke_stations_watch_remote();
            return;
        }
        let session = session.borrow();
        let Some(worker) = session.as_ref() else {
            return;
        };
        let view = worker.snapshot();
        if let Some((request, _)) = view.request {
            if id.as_str() == format!("stations.accept.{request}")
                || id.as_str() == format!("stations.decline.{request}")
            {
                worker.send(Command::Decide(request, id.starts_with("stations.accept.")));
            }
        } else if (id == "stations.leave" && !view.members.is_empty())
            || (id == "stations.cancel" && view.waiting)
        {
            worker.send(Command::Leave);
        } else if let Some((station, _)) = view
            .stations
            .into_iter()
            .find(|(s, _)| id.as_str() == join_id(s))
        {
            worker.send(Command::Join(station));
        }
    });

    let weak = window.as_weak();
    let timer = Rc::new(Timer::default());
    window.on_stations_visibility_changed(move || {
        let Some(w) = weak.upgrade() else { return };
        let visible = w.get_stations_visible();
        if visible && worker.borrow().as_ref().is_none_or(Worker::stopped) {
            *worker.borrow_mut() = Some(Worker::start(dir.clone()));
        }
        let Some(view) = worker.borrow().as_ref().map(|worker| {
            worker.show(visible);
            worker.snapshot()
        }) else {
            return;
        };
        publish(&w, &view);
        let mut last = view;
        let mut last_remote_guest = w.get_remote_guest_active();
        let session = worker.clone();
        let weak = w.as_weak();
        let stop = Rc::downgrade(&timer);
        timer.start(TimerMode::Repeated, Duration::from_millis(80), move || {
            let Some(w) = weak.upgrade() else { return };
            let mut session = session.borrow_mut();
            let Some(worker) = session.as_ref() else {
                return;
            };
            let view = worker.snapshot();
            let remote_guest = w.get_remote_guest_active();
            if view != last || remote_guest != last_remote_guest {
                publish(&w, &view);
                last = view;
                last_remote_guest = remote_guest;
            }
            if worker.stopped() && !w.get_stations_visible() {
                session.take();
                if let Some(timer) = stop.upgrade() {
                    timer.stop();
                }
            }
        });
    });
}

pub(crate) fn inventory(window: &MainWindow) -> Vec<UiControl> {
    if !window.get_stations_visible() {
        return Vec::new();
    }
    let mut controls: Vec<_> = window
        .get_stations_rows()
        .iter()
        .map(|row| {
            UiControl::new(row.id.to_string(), row.label.to_string(), true)
                .with_value(row.detail.to_string())
        })
        .collect();
    controls.push(
        UiControl::new("stations.status", "Session", false)
            .with_value(window.get_stations_status().to_string()),
    );
    controls.push(
        UiControl::new("stations.name", "This station", false)
            .with_value(window.get_stations_name().to_string()),
    );
    controls
}

pub(crate) fn handle_action(window: &MainWindow, action: UiAction) {
    let rows = window.get_stations_rows();
    let index = window.get_stations_focus_index();
    match action {
        UiAction::Up | UiAction::Down if rows.row_count() > 0 => {
            let delta = if action == UiAction::Up { -1 } else { 1 };
            window.set_stations_focus_index((index + delta).rem_euclid(rows.row_count() as i32));
        }
        UiAction::Confirm => {
            if let Some(row) = rows.row_data(index as usize) {
                window.invoke_stations_command(row.id);
            }
        }
        UiAction::Back => window.set_stations_visible(false),
        _ => {}
    }
}
