//! The NetworkManager writes used by the radio coordinator: the radio switch,
//! and activating a saved Wi-Fi profile after NetworkManager stops trying.
//! Callers of `set_wireless` must hold its transition journal and
//! operation/admission guards before calling.
use crate::Result;
use crate::network_controller::WriteResult;
use crate::network_observation::{self, Observation, bounded, bus_error, connection_observation};
use crate::network_reconnect::{DISCONNECTED, Wifi};
use std::cell::Cell;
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
