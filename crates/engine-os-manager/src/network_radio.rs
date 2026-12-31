//! The NetworkManager writes used by the radio coordinator: the radio switch,
//! and activating a saved Wi-Fi profile after NetworkManager stops trying.
//! Callers of `set_wireless` must hold its transition journal and
//! operation/admission guards before calling.
use crate::Result;
use crate::network_controller::WriteResult;
use crate::network_observation::{self, Observation, bounded, bus_error, connection_observation};
use crate::network_reconnect::{DISCONNECTED, Wifi};
use crate::network_wireguard::{RecoveryAction, WireGuardRefresh};
use std::cell::Cell;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use zbus::zvariant::{ObjectPath, OwnedObjectPath};

const NAME: &str = "org.freedesktop.NetworkManager";
const OBJECT: &str = "/org/freedesktop/NetworkManager";
const DEADLINE: Duration = Duration::from_secs(5);

/// A method reply is not availability; the coordinator must read back actual
/// state. A timeout is ambiguous even if the radio still appears unchanged.
pub fn set_wireless(expected: &Observation, enabled: bool) -> Result<WriteResult> {
    let submitted = Cell::new(false);
    let result = futures_lite::future::block_on(bounded(DEADLINE, async {
        let connection = zbus::connection::Builder::system()
            .map_err(bus_error)?
            .method_timeout(DEADLINE)
            .build()
            .await
            .map_err(bus_error)?;
        write_attempt(&connection, 0, expected, enabled, &submitted).await
    }));
    complete_attempt(result, submitted.get())
}

fn complete_attempt(result: Result<WriteResult>, submitted: bool) -> Result<WriteResult> {
    match result {
        Err(_) if !submitted => Ok(WriteResult::NotSubmitted),
        result => result,
    }
}

#[cfg(test)]
pub(crate) async fn write(
    connection: &zbus::Connection,
    uid: u32,
    expected: &Observation,
    enabled: bool,
) -> Result<WriteResult> {
    let submitted = Cell::new(false);
    let result = write_attempt(connection, uid, expected, enabled, &submitted).await;
    complete_attempt(result, submitted.get())
}

async fn write_attempt(
    connection: &zbus::Connection,
    uid: u32,
    expected: &Observation,
    enabled: bool,
    submitted: &Cell<bool>,
) -> Result<WriteResult> {
    let actual = connection_observation(connection, uid).await?;
    if actual != *expected
        || !actual.networking_enabled
        || !actual.wireless_hardware_enabled
        || actual.startup
        || actual.checkpoint_count != 0
    {
        return Ok(WriteResult::Rejected);
    }
    if actual.wireless_enabled == enabled {
        return Ok(WriteResult::Returned);
    }
    // Address the verified unique owner, never an alias that could be replaced
    // between observation and dispatch. The command has no caller-chosen path,
    // interface, property, connection ID or arbitrary NetworkManager method.
    let proxy = zbus::Proxy::new(
        connection,
        actual.bus_owner.as_str(),
        OBJECT,
        "org.freedesktop.DBus.Properties",
    )
    .await
    .map_err(bus_error)?;
    submitted.set(true);
    let result: zbus::Result<()> = proxy
        .call(
            "Set",
            &(
                NAME,
                "WirelessEnabled",
                zbus::zvariant::Value::Bool(enabled),
            ),
        )
        .await;
    match result {
        Ok(()) => Ok(WriteResult::Returned),
        Err(zbus::Error::MethodError(name, _, _))
            if matches!(
                name.as_str(),
                "org.freedesktop.DBus.Error.AccessDenied"
                    | "org.freedesktop.NetworkManager.PermissionDenied"
            ) =>
        {
            Ok(WriteResult::Rejected)
        }
        Err(error) => Err(bus_error(error)),
    }
}

/// Asks NetworkManager to activate a saved profile on the Wi-Fi device, after
/// rechecking the radio against `expected`, and that the device is still
/// disconnected with its autoconnect on and `profile` available. A reply means
/// only that NetworkManager accepted the request, not that Wi-Fi connected.
pub fn activate(expected: &Observation, wifi: &Wifi, profile: &str) -> Result<WriteResult> {
    let submitted = Cell::new(false);
    let result = futures_lite::future::block_on(bounded(DEADLINE, async {
        let connection = zbus::connection::Builder::system()
            .map_err(bus_error)?
            .method_timeout(DEADLINE)
            .build()
            .await
            .map_err(bus_error)?;
        activate_attempt(&connection, 0, expected, wifi, profile, &submitted).await
    }));
    complete_attempt(result, submitted.get())
}

#[cfg(test)]
pub(crate) async fn activation(
    connection: &zbus::Connection,
    uid: u32,
    expected: &Observation,
    wifi: &Wifi,
    profile: &str,
) -> Result<WriteResult> {
    let submitted = Cell::new(false);
    let result = activate_attempt(connection, uid, expected, wifi, profile, &submitted).await;
    complete_attempt(result, submitted.get())
}

async fn activate_attempt(
    connection: &zbus::Connection,
    uid: u32,
    expected: &Observation,
    wifi: &Wifi,
    profile: &str,
    submitted: &Cell<bool>,
) -> Result<WriteResult> {
    let actual = connection_observation(connection, uid).await?;
    if actual != *expected
        || !actual.networking_enabled
        || !actual.wireless_enabled
        || !actual.wireless_hardware_enabled
        || actual.startup
        || actual.checkpoint_count != 0
    {
        return Ok(WriteResult::NotSubmitted);
    }
    let device = network_observation::device(connection, &actual.bus_owner, &wifi.device).await?;
    if !device.wifi
        || device.state != DISCONNECTED
        || !device.autoconnect
        || !device.available.iter().any(|path| path.as_str() == profile)
    {
        return Ok(WriteResult::NotSubmitted);
    }
    let proxy = zbus::Proxy::new(connection, actual.bus_owner.as_str(), OBJECT, NAME)
        .await
        .map_err(bus_error)?;
    let arguments = (
        ObjectPath::try_from(profile).map_err(bus_error)?,
        ObjectPath::try_from(wifi.device.as_str()).map_err(bus_error)?,
        ObjectPath::from_static_str_unchecked("/"),
    );
    submitted.set(true);
    // Only these two paths, both read from NetworkManager itself; no settings.
    let result: zbus::Result<OwnedObjectPath> = proxy.call("ActivateConnection", &arguments).await;
    match result {
        Ok(_) => Ok(WriteResult::Returned),
        // NetworkManager answered, so nothing is left in flight.
        Err(zbus::Error::MethodError(..)) => Ok(WriteResult::Rejected),
        Err(error) => Err(bus_error(error)),
    }
}

const DNS_TIMEOUT: Duration = Duration::from_secs(3);
const WG_REFRESH_DEADLINE: Duration = Duration::from_secs(10);
static DNS_RESOLVE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// Resolves the configured WireGuard endpoint hostname with a bounded 3 s timeout.
pub fn resolve_wireguard_endpoint(endpoint: &str) -> Option<Vec<SocketAddr>> {
    resolve_endpoint_bounded(endpoint, DNS_TIMEOUT)
}

/// Reactivates `spacewars-wg` through NetworkManager after endpoint DNS has
/// already resolved so kernel WireGuard picks up rotated DDNS IPs or a fresh
/// UDP NAT mapping (#1281).
pub fn refresh_wireguard(
    expected: &Observation,
    action: &RecoveryAction,
    resolved: &[SocketAddr],
) -> Result<WireGuardRefresh> {
    let submitted = Cell::new(false);
    let deactivation_dispatched = Cell::new(false);
    let result = futures_lite::future::block_on(bounded(WG_REFRESH_DEADLINE, async {
        let connection = zbus::connection::Builder::system()
            .map_err(bus_error)?
            .method_timeout(DEADLINE)
            .build()
            .await
            .map_err(bus_error)?;
        refresh_wireguard_attempt(
            &connection,
            0,
            expected,
            action,
            resolved,
            &submitted,
            &deactivation_dispatched,
        )
        .await
    }));
    complete_wireguard_refresh(result, submitted.get(), deactivation_dispatched.get())
}

#[cfg(test)]
pub(crate) async fn refresh_wireguard_with(
    connection: &zbus::Connection,
    uid: u32,
    expected: &Observation,
    action: &RecoveryAction,
    resolved: &[SocketAddr],
) -> Result<WireGuardRefresh> {
    let submitted = Cell::new(false);
    let deactivation_dispatched = Cell::new(false);
    let result = refresh_wireguard_attempt(
        connection,
        uid,
        expected,
        action,
        resolved,
        &submitted,
        &deactivation_dispatched,
    )
    .await;
    complete_wireguard_refresh(result, submitted.get(), deactivation_dispatched.get())
}

fn complete_wireguard_refresh(
    result: Result<WireGuardRefresh>,
    submitted: bool,
    deactivation_dispatched: bool,
) -> Result<WireGuardRefresh> {
    match result {
        Err(_) if deactivation_dispatched => Ok(WireGuardRefresh::DeactivatedThenFailed),
        Err(_) if !submitted => Ok(WireGuardRefresh::NotSubmitted),
        result => result,
    }
}

/// Resolves an endpoint `"host:port"` or `"[ipv6]:port"` with a bounded timeout.
/// IP literals return immediately without DNS; at most one background lookup
/// runs at a time so a stalled resolver can never accumulate threads.
pub(crate) fn resolve_endpoint_bounded(
    endpoint: &str,
    timeout: Duration,
) -> Option<Vec<SocketAddr>> {
    if let Ok(addr) = endpoint.parse::<SocketAddr>() {
        return Some(vec![addr]);
    }
    if DNS_RESOLVE_IN_FLIGHT
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return None;
    }
    struct ReleaseGuard;
    impl Drop for ReleaseGuard {
        fn drop(&mut self) {
            DNS_RESOLVE_IN_FLIGHT.store(false, Ordering::Release);
        }
    }
    let endpoint_owned = endpoint.to_string();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let spawn = std::thread::Builder::new()
        .name("wg-dns-resolve".into())
        .spawn(move || {
            let _guard = ReleaseGuard;
            let addrs = endpoint_owned
                .to_socket_addrs()
                .ok()
                .map(|iter| iter.take(8).collect::<Vec<_>>())
                .filter(|v| !v.is_empty());
            let _ = tx.send(addrs);
        });
    if spawn.is_err() {
        DNS_RESOLVE_IN_FLIGHT.store(false, Ordering::Release);
        return None;
    }
    rx.recv_timeout(timeout).ok().flatten()
}

async fn refresh_wireguard_attempt(
    connection: &zbus::Connection,
    uid: u32,
    expected: &Observation,
    action: &RecoveryAction,
    resolved: &[SocketAddr],
    submitted: &Cell<bool>,
    deactivation_dispatched: &Cell<bool>,
) -> Result<WireGuardRefresh> {
    let actual = connection_observation(connection, uid).await?;
    if actual != *expected
        || !actual.networking_enabled
        || actual.startup
        || actual.checkpoint_count != 0
        || !(actual.wireless_available || actual.ethernet_available)
    {
        return Ok(WireGuardRefresh::NotSubmitted);
    }
    // Re-verify the exact profile path and UUID still belong to the eligible
    // saved, never-default IPv4 / IPv6-disabled `spacewars-wg` profile.
    let Some(info) =
        network_observation::wireguard_profile(connection, &actual.bus_owner, &action.profile.path)
            .await
    else {
        return Ok(WireGuardRefresh::NotSubmitted);
    };
    if info.identity != action.profile {
        return Ok(WireGuardRefresh::NotSubmitted);
    }

    let proxy = zbus::Proxy::new(connection, actual.bus_owner.as_str(), OBJECT, NAME)
        .await
        .map_err(bus_error)?;

    if let Some(active_path) = action.active_connection.as_deref() {
        let active_obj = ObjectPath::try_from(active_path).map_err(bus_error)?;
        submitted.set(true);
        deactivation_dispatched.set(true);
        let deactivate: zbus::Result<()> = proxy.call("DeactivateConnection", &(active_obj,)).await;
        match deactivate {
            Ok(()) => {
                wait_for_deactivation(connection, &actual.bus_owner, active_path).await;
            }
            Err(zbus::Error::MethodError(name, _, _))
                if name.as_str() == "org.freedesktop.NetworkManager.ConnectionNotActive" =>
            {
                // Already deactivated; continue straight to ActivateConnection.
            }
            Err(zbus::Error::MethodError(..)) => {
                deactivation_dispatched.set(false);
                return Ok(WireGuardRefresh::Rejected);
            }
            Err(error) => return Err(bus_error(error)),
        }
    }

    let profile_obj = ObjectPath::try_from(action.profile.path.as_str()).map_err(bus_error)?;
    let root_obj = ObjectPath::from_static_str_unchecked("/");
    submitted.set(true);
    let activate: zbus::Result<OwnedObjectPath> = proxy
        .call(
            "ActivateConnection",
            &(profile_obj, root_obj.clone(), root_obj),
        )
        .await;
    match activate {
        Ok(_) => {
            let resolved_first = resolved.first().copied();
            let endpoint_changed = match action.current_endpoint {
                Some(current) if !resolved.is_empty() => !resolved.contains(&current),
                _ => false,
            };
            Ok(WireGuardRefresh::Refreshed {
                resolved: resolved_first,
                endpoint_changed,
            })
        }
        Err(zbus::Error::MethodError(..)) => {
            if deactivation_dispatched.get() {
                Ok(WireGuardRefresh::DeactivatedThenFailed)
            } else {
                Ok(WireGuardRefresh::Rejected)
            }
        }
        Err(error) => Err(bus_error(error)),
    }
}

async fn wait_for_deactivation(connection: &zbus::Connection, owner: &str, active_path: &str) {
    for _ in 0..15 {
        let proxy =
            match zbus::Proxy::new(connection, owner, OBJECT, "org.freedesktop.DBus.Properties")
                .await
            {
                Ok(proxy) => proxy,
                Err(_) => return,
            };
        let Ok(reply) = proxy.call_method("Get", &(NAME, "ActiveConnections")).await else {
            return;
        };
        let Ok(value) = reply.body().deserialize::<zbus::zvariant::OwnedValue>() else {
            return;
        };
        let Ok(paths) = Vec::<OwnedObjectPath>::try_from(value) else {
            return;
        };
        if !paths.iter().any(|p| p.as_str() == active_path) {
            return;
        }
        async_io::Timer::after(Duration::from_millis(100)).await;
    }
}
