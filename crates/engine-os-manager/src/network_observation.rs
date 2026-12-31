//! Read-only, uncached NetworkManager observations. This does not establish
//! session safety or permission to change the radio; it never scans/connects.
use crate::network_reconnect::{self, Candidate, Wifi};
use crate::network_wireguard::{self, ProfileIdentity, WireGuardProbe, WireGuardStatus};
use crate::{Error, Result};
use engine_ota::Sha256;
use serde::Serialize;
use std::collections::HashMap;
use std::time::Duration;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

const NAME: &str = "org.freedesktop.NetworkManager";
const OBJECT: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const PROFILE: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const DEADLINE: Duration = Duration::from_secs(5);
/// `NM_DEVICE_TYPE_WIFI`.
const WIFI: u32 = 2;
/// Generated, volatile and external profiles aren't saved choices.
const UNSAVED: u32 = 0x2 | 0x4 | 0x8;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Observation {
    pub schema: u32,
    pub bus_owner: String,
    pub pid: u32,
    pub networking_enabled: bool,
    pub wireless_enabled: bool,
    pub wireless_hardware_enabled: bool,
    pub startup: bool,
    pub checkpoint_count: usize,
    /// NetworkManager's overall state, not a claim that Wi-Fi is connected.
    pub state: u32,
    /// Digest of sorted profile object paths and per-profile VersionId values.
    pub profile_revision: Sha256,
    pub profile_count: usize,
    /// An activated primary Ethernet connection; not proof of Internet access.
    pub ethernet_available: bool,
    /// An activated primary Wi-Fi connection; not proof of Internet access.
    pub wireless_available: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Properties {
    networking: bool,
    wireless: bool,
    hardware: bool,
    startup: bool,
    checkpoints: Vec<OwnedObjectPath>,
    state: u32,
    primary_type: String,
}

fn parse(mut values: HashMap<String, OwnedValue>) -> Result<Properties> {
    if values.len() > 128 {
        return Err(invalid("NetworkManager property count exceeds limit"));
    }
    let flag = |values: &mut HashMap<String, OwnedValue>, name: &str| -> Result<bool> {
        values
            .remove(name)
            .ok_or_else(|| invalid("NetworkManager omitted a required radio property"))?
            .try_into()
            .map_err(|_| invalid("NetworkManager radio property has the wrong type"))
    };
    let networking = flag(&mut values, "NetworkingEnabled")?;
    let wireless = flag(&mut values, "WirelessEnabled")?;
    let hardware = flag(&mut values, "WirelessHardwareEnabled")?;
    let startup = flag(&mut values, "Startup")?;
    let mut checkpoints: Vec<OwnedObjectPath> = values
        .remove("Checkpoints")
        .ok_or_else(|| invalid("NetworkManager omitted checkpoint information"))?
        .try_into()
        .map_err(|_| invalid("NetworkManager checkpoint property has the wrong type"))?;
    if checkpoints.len() > 32
        || checkpoints.iter().any(|p| {
            p.as_str().len() > 256
                || !p
                    .as_str()
                    .starts_with("/org/freedesktop/NetworkManager/Checkpoint/")
        })
    {
        return Err(invalid(
            "NetworkManager checkpoint inventory exceeds bounds",
        ));
    }
    checkpoints.sort_by(|left, right| left.as_str().cmp(right.as_str()));
    if checkpoints.windows(2).any(|v| v[0] == v[1]) {
        return Err(invalid("duplicate NetworkManager checkpoint"));
    }
    let state: u32 = values
        .remove("State")
        .ok_or_else(|| invalid("NetworkManager omitted its state"))?
        .try_into()
        .map_err(|_| invalid("NetworkManager state has the wrong type"))?;
    if ![0, 10, 20, 30, 40, 50, 60, 70].contains(&state) {
        return Err(invalid("unsupported NetworkManager state"));
    }
    let primary_type: String = values
        .remove("PrimaryConnectionType")
        .ok_or_else(|| invalid("NetworkManager omitted its primary connection type"))?
        .try_into()
        .map_err(|_| invalid("NetworkManager primary connection type is invalid"))?;
    if primary_type.len() > 64
        || !primary_type
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(invalid(
            "NetworkManager primary connection type exceeds bounds",
        ));
    }
    Ok(Properties {
        networking,
        wireless,
        hardware,
        startup,
        checkpoints,
        state,
        primary_type,
    })
}

async fn property(
    connection: &zbus::Connection,
    owner: &str,
    path: &str,
    interface: &str,
    name: &str,
) -> Result<OwnedValue> {
    let proxy = zbus::Proxy::new(connection, owner, path, "org.freedesktop.DBus.Properties")
        .await
        .map_err(bus_error)?;
    let reply = proxy
        .call_method("Get", &(interface, name))
        .await
        .map_err(bus_error)?;
    if reply.data().len() > 16 * 1024 {
        return Err(invalid(
            "NetworkManager settings revision reply exceeds limit",
        ));
    }
    reply.body().deserialize().map_err(bus_error)
}

fn profile_paths(value: OwnedValue) -> Result<Vec<OwnedObjectPath>> {
    let mut paths: Vec<OwnedObjectPath> = value
        .try_into()
        .map_err(|_| invalid("NetworkManager profile inventory is unavailable"))?;
    if paths.len() > 64
        || paths.iter().any(|path| {
            path.as_str().len() > 128
                || !path
                    .as_str()
                    .strip_prefix("/org/freedesktop/NetworkManager/Settings/")
                    .is_some_and(|suffix| {
                        !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
                    })
        })
    {
        return Err(invalid("NetworkManager profile inventory exceeds bounds"));
    }
    paths.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    if paths.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(invalid(
            "NetworkManager profile inventory contains duplicates",
        ));
    }
    Ok(paths)
}

async fn profile_revision(connection: &zbus::Connection, owner: &str) -> Result<(Sha256, usize)> {
    let paths = profile_paths(
        property(
            connection,
            owner,
            "/org/freedesktop/NetworkManager/Settings",
            "org.freedesktop.NetworkManager.Settings",
            "Connections",
        )
        .await?,
    )?;
    let mut versions = Vec::with_capacity(paths.len());
    for path in paths {
        // NM 1.46.6 implements VersionId on Settings.Connection, despite its
        // generated introspection docs listing it on the Settings interface.
        let version: u64 = property(
            connection,
            owner,
            path.as_str(),
            "org.freedesktop.NetworkManager.Settings.Connection",
            "VersionId",
        )
        .await?
        .try_into()
        .map_err(|_| invalid("NetworkManager profile revision is unavailable"))?;
        versions.push((path, version));
    }
    Ok((
        Sha256::digest(&serde_json::to_vec(&versions)?),
        versions.len(),
    ))
}

async fn properties(connection: &zbus::Connection, owner: &str) -> Result<Properties> {
    let proxy = zbus::Proxy::new(connection, owner, OBJECT, "org.freedesktop.DBus.Properties")
        .await
        .map_err(bus_error)?;
    let reply = proxy
        .call_method("GetAll", &(NAME,))
        .await
        .map_err(bus_error)?;
    if reply.data().len() > 128 * 1024 {
        return Err(invalid("NetworkManager property reply exceeds limit"));
    }
    parse(reply.body().deserialize().map_err(bus_error)?)
}

pub(crate) async fn connection_observation(
    connection: &zbus::Connection,
    expected_uid: u32,
) -> Result<Observation> {
    let bus = zbus::fdo::DBusProxy::new(connection)
        .await
        .map_err(bus_error)?;
    let (owner, pid) = verified_owner(&bus, expected_uid).await?;
    let revision = profile_revision(connection, owner.as_str()).await?;
    let first = properties(connection, owner.as_str()).await?;
    let second = properties(connection, owner.as_str()).await?;
    if first != second
        || revision != profile_revision(connection, owner.as_str()).await?
        || bus
            .get_name_owner(NAME.try_into().map_err(bus_error)?)
            .await
            .map_err(bus_error)?
            != owner
    {
        return Err(invalid("NetworkManager changed during observation"));
    }
    Ok(Observation {
        schema: 1,
        bus_owner: owner.to_string(),
        pid,
        networking_enabled: first.networking,
        wireless_enabled: first.wireless,
        wireless_hardware_enabled: first.hardware,
        startup: first.startup,
        checkpoint_count: first.checkpoints.len(),
        state: first.state,
        profile_revision: revision.0,
        profile_count: revision.1,
        ethernet_available: first.networking
            && first.state >= 50
            && first.primary_type == "802-3-ethernet",
        wireless_available: first.networking
            && first.wireless
            && first.hardware
            && !first.startup
            && first.state >= 50
            && first.primary_type == "802-11-wireless",
    })
}

async fn verified_owner(
    bus: &zbus::fdo::DBusProxy<'_>,
    expected_uid: u32,
) -> Result<(zbus::names::OwnedUniqueName, u32)> {
    let owner = bus
        .get_name_owner(NAME.try_into().map_err(bus_error)?)
        .await
        .map_err(bus_error)?;
    let uid = bus
        .get_connection_unix_user(owner.clone().into())
        .await
        .map_err(bus_error)?;
    let pid = bus
        .get_connection_unix_process_id(owner.clone().into())
        .await
        .map_err(bus_error)?;
    if uid != expected_uid || pid == 0 {
        return Err(invalid("NetworkManager has an unexpected owner"));
    }
    Ok((owner, pid))
}

/// Reads the only managed Wi-Fi device and, while it's disconnected, the saved
/// automatic profiles NetworkManager lists as available on it. Reads no
/// secrets and changes nothing. None when there isn't exactly one device.
pub fn wifi() -> Result<Option<Wifi>> {
    futures_lite::future::block_on(bounded(DEADLINE, async {
        let connection = zbus::connection::Builder::system()
            .map_err(bus_error)?
            .method_timeout(DEADLINE)
            .build()
            .await
            .map_err(bus_error)?;
        connection_wifi(&connection, 0).await
    }))
}

pub(crate) async fn connection_wifi(
    connection: &zbus::Connection,
    expected_uid: u32,
) -> Result<Option<Wifi>> {
    let bus = zbus::fdo::DBusProxy::new(connection)
        .await
        .map_err(bus_error)?;
    let (owner, _) = verified_owner(&bus, expected_uid).await?;
    let owner = owner.as_str();
    let reply = zbus::Proxy::new(connection, owner, OBJECT, NAME)
        .await
        .map_err(bus_error)?
        .call_method("GetDevices", &())
        .await
        .map_err(bus_error)?;
    if reply.data().len() > 16 * 1024 {
        return Err(invalid("NetworkManager device reply exceeds limit"));
    }
    let paths: Vec<OwnedObjectPath> = reply.body().deserialize().map_err(bus_error)?;
    if paths.len() > 32
        || paths
            .iter()
            .any(|path| !numbered(path.as_str(), "/org/freedesktop/NetworkManager/Devices/"))
    {
        return Err(invalid("NetworkManager device inventory exceeds bounds"));
    }
    let mut found = None;
    for path in paths {
        let device = device(connection, owner, path.as_str()).await?;
        if !device.wifi {
            continue;
        }
        if found.is_some() {
            // Which adapter to use is the owner's choice, so leave it to NM.
            return Ok(None);
        }
        found = Some(device);
    }
    let Some(device) = found else {
        return Ok(None);
    };
    let mut candidates = Vec::new();
    if device.state == network_reconnect::DISCONNECTED {
        for path in &device.available {
            if let Some(candidate) = candidate(connection, owner, path.as_str()).await {
                candidates.push(candidate);
            }
        }
        network_reconnect::rank(&mut candidates);
    }
    Ok(Some(Wifi {
        device: device.path,
        state: device.state,
        autoconnect: device.autoconnect,
        candidates,
    }))
}

pub(crate) struct Device {
    pub path: String,
    /// A Wi-Fi device that NetworkManager manages.
    pub wifi: bool,
    pub state: u32,
    pub autoconnect: bool,
    pub available: Vec<OwnedObjectPath>,
}

pub(crate) async fn device(
    connection: &zbus::Connection,
    owner: &str,
    path: &str,
) -> Result<Device> {
    let reply = zbus::Proxy::new(connection, owner, path, "org.freedesktop.DBus.Properties")
        .await
        .map_err(bus_error)?
        .call_method("GetAll", &(DEVICE,))
        .await
        .map_err(bus_error)?;
    if reply.data().len() > 128 * 1024 {
        return Err(invalid("NetworkManager device reply exceeds limit"));
    }
    let mut values: HashMap<String, OwnedValue> = reply.body().deserialize().map_err(bus_error)?;
    let kind: u32 = take(&mut values, "DeviceType")?;
    let managed: bool = take(&mut values, "Managed")?;
    let state: u32 = take(&mut values, "State")?;
    let autoconnect: bool = take(&mut values, "Autoconnect")?;
    let available: Vec<OwnedObjectPath> = take(&mut values, "AvailableConnections")?;
    if available.len() > 64
        || available
            .iter()
            .any(|path| !numbered(path.as_str(), "/org/freedesktop/NetworkManager/Settings/"))
    {
        return Err(invalid(
            "NetworkManager available connections exceed bounds",
        ));
    }
    Ok(Device {
        path: path.into(),
        wifi: kind == WIFI && managed,
        state,
        autoconnect,
        available,
    })
}

/// A profile that disappears or can't be read is skipped, not fatal.
async fn candidate(connection: &zbus::Connection, owner: &str, path: &str) -> Option<Candidate> {
    let reply = zbus::Proxy::new(connection, owner, path, PROFILE)
        .await
        .ok()?
        .call_method("GetSettings", &())
        .await
        .ok()?;
    if reply.data().len() > 64 * 1024 {
        return None;
    }
    let settings: Settings = reply.body().deserialize().ok()?;
    let flags: u32 = property(connection, owner, path, PROFILE, "Flags")
        .await
        .ok()?
        .try_into()
        .ok()?;
    parse_candidate(path, &settings, flags)
}

type Settings = HashMap<String, HashMap<String, OwnedValue>>;

fn parse_candidate(path: &str, settings: &Settings, flags: u32) -> Option<Candidate> {
    let connection = settings.get("connection")?;
    let wireless = settings.get("802-11-wireless")?;
    let autoconnect = match connection.get("autoconnect") {
        Some(value) => bool::try_from(value).ok()?,
        None => true,
    };
    if flags & UNSAVED != 0
        || text(connection, "type")? != "802-11-wireless"
        || !autoconnect
        || text(wireless, "mode").is_some_and(|mode| mode != "infrastructure")
    {
        return None;
    }
    let uuid = text(connection, "uuid")?;
    if uuid.len() != 36 || !uuid.bytes().all(|b| b == b'-' || b.is_ascii_hexdigit()) {
        return None;
    }
    Some(Candidate {
        path: path.into(),
        uuid: uuid.into(),
        priority: match connection.get("autoconnect-priority") {
            Some(value) => i32::try_from(value).ok()?,
            None => 0,
        },
        timestamp: match connection.get("timestamp") {
            Some(value) => u64::try_from(value).ok()?,
            None => 0,
        },
    })
}

fn text<'a>(values: &'a HashMap<String, OwnedValue>, name: &str) -> Option<&'a str> {
    values
        .get(name)
        .and_then(|value| <&str>::try_from(value).ok())
}

fn take<T: TryFrom<OwnedValue>>(values: &mut HashMap<String, OwnedValue>, name: &str) -> Result<T> {
    values
        .remove(name)
        .ok_or_else(|| invalid("NetworkManager omitted a device property"))?
        .try_into()
        .map_err(|_| invalid("NetworkManager device property has the wrong type"))
}

fn numbered(path: &str, prefix: &str) -> bool {
    path.len() <= 128
        && path
            .strip_prefix(prefix)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

pub(crate) async fn bounded<T>(
    duration: Duration,
    task: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    futures_lite::future::or(task, async {
        async_io::Timer::after(duration).await;
        Err(invalid("NetworkManager observation exceeded its deadline"))
    })
    .await
}

pub fn observe() -> Result<Observation> {
    futures_lite::future::block_on(bounded(DEADLINE, async {
        let connection = zbus::connection::Builder::system()
            .map_err(bus_error)?
            .method_timeout(DEADLINE)
            .build()
            .await
            .map_err(bus_error)?;
        connection_observation(&connection, 0).await
    }))
}

/// Reads the saved `spacewars-wg` WireGuard profile, its NetworkManager active
/// state, and kernel peer handshake timestamps for `wg-sw`. Reads no secrets
/// and mutates nothing. Runs synchronous Netlink queries outside the async
/// D-Bus deadline so blocking socket reads enforce their own bounded timeout.
pub fn wireguard() -> Result<WireGuardProbe> {
    let nm_info = futures_lite::future::block_on(bounded(DEADLINE, async {
        let connection = zbus::connection::Builder::system()
            .map_err(bus_error)?
            .method_timeout(DEADLINE)
            .build()
            .await
            .map_err(bus_error)?;
        connection_wireguard_nm(&connection, 0).await
    }))?;
    let Some(nm) = nm_info else {
        return Ok(WireGuardProbe::Absent);
    };
    let peers = if nm.active_connection.is_some() && !nm.activating {
        match crate::network_wireguard_netlink::read_peers(network_wireguard::INTERFACE_NAME)? {
            Some(peers) => peers,
            None => Vec::new(),
        }
    } else {
        Vec::new()
    };
    Ok(WireGuardProbe::Present(WireGuardStatus {
        profile: nm.profile,
        active_connection: nm.active_connection,
        activating: nm.activating,
        configured_endpoint: nm.configured_endpoint,
        peers,
    }))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct WireGuardProfileInfo {
    pub(crate) identity: ProfileIdentity,
    pub(crate) endpoint: String,
}

struct WireGuardNmState {
    profile: ProfileIdentity,
    active_connection: Option<String>,
    activating: bool,
    configured_endpoint: String,
}

#[cfg(test)]
pub(crate) async fn connection_wireguard(
    connection: &zbus::Connection,
    expected_uid: u32,
    read_peers: impl FnOnce(&str) -> Result<Option<Vec<crate::network_wireguard::WireGuardPeer>>>,
) -> Result<WireGuardProbe> {
    let Some(nm) = connection_wireguard_nm(connection, expected_uid).await? else {
        return Ok(WireGuardProbe::Absent);
    };
    let peers = if nm.active_connection.is_some() && !nm.activating {
        read_peers(network_wireguard::INTERFACE_NAME)?.unwrap_or_default()
    } else {
        Vec::new()
    };
    Ok(WireGuardProbe::Present(WireGuardStatus {
        profile: nm.profile,
        active_connection: nm.active_connection,
        activating: nm.activating,
        configured_endpoint: nm.configured_endpoint,
        peers,
    }))
}

async fn connection_wireguard_nm(
    connection: &zbus::Connection,
    expected_uid: u32,
) -> Result<Option<WireGuardNmState>> {
    let bus = zbus::fdo::DBusProxy::new(connection)
        .await
        .map_err(bus_error)?;
    let (owner, _) = verified_owner(&bus, expected_uid).await?;
    let owner = owner.as_str();
    let Some(profile) = find_wireguard_profile(connection, owner).await? else {
        return Ok(None);
    };

    let active_paths: Vec<OwnedObjectPath> =
        property(connection, owner, OBJECT, NAME, "ActiveConnections")
            .await?
            .try_into()
            .map_err(|_| invalid("NetworkManager active connection inventory is unavailable"))?;
    if active_paths.len() > 32
        || active_paths.iter().any(|path| {
            !numbered(
                path.as_str(),
                "/org/freedesktop/NetworkManager/ActiveConnection/",
            )
        })
    {
        return Err(invalid(
            "NetworkManager active connection inventory exceeds bounds",
        ));
    }

    let mut active_connection = None;
    let mut activating = false;
    for path in active_paths {
        let Ok(conn_val) = property(
            connection,
            owner,
            path.as_str(),
            "org.freedesktop.NetworkManager.Connection.Active",
            "Connection",
        )
        .await
        else {
            continue;
        };
        let Ok(conn_path) = OwnedObjectPath::try_from(conn_val) else {
            continue;
        };
        if conn_path.as_str() != profile.identity.path {
            continue;
        }
        let Ok(state_val) = property(
            connection,
            owner,
            path.as_str(),
            "org.freedesktop.NetworkManager.Connection.Active",
            "State",
        )
        .await
        else {
            continue;
        };
        let Ok(state) = u32::try_from(state_val) else {
            continue;
        };
        // NM_ACTIVE_CONNECTION_STATE: 1 = Activating, 2 = Activated, 3 = Deactivating.
        match state {
            2 => {
                active_connection = Some(path.to_string());
                break;
            }
            1 | 3 => {
                activating = true;
                break;
            }
            _ => {}
        }
    }

    Ok(Some(WireGuardNmState {
        profile: profile.identity,
        active_connection,
        activating,
        configured_endpoint: profile.endpoint,
    }))
}

pub(crate) async fn find_wireguard_profile(
    connection: &zbus::Connection,
    owner: &str,
) -> Result<Option<WireGuardProfileInfo>> {
    let paths = profile_paths(
        property(
            connection,
            owner,
            "/org/freedesktop/NetworkManager/Settings",
            "org.freedesktop.NetworkManager.Settings",
            "Connections",
        )
        .await?,
    )?;
    for path in paths {
        if let Some(info) = wireguard_profile(connection, owner, path.as_str()).await {
            return Ok(Some(info));
        }
    }
    Ok(None)
}

/// Validates that `path` is the saved, `wg-sw`, never-default IPv4, IPv6-disabled
/// `spacewars-wg` profile with persistent keepalive enabled and a valid peer
/// endpoint. Reads no secrets.
pub(crate) async fn wireguard_profile(
    connection: &zbus::Connection,
    owner: &str,
    path: &str,
) -> Option<WireGuardProfileInfo> {
    let reply = zbus::Proxy::new(connection, owner, path, PROFILE)
        .await
        .ok()?
        .call_method("GetSettings", &())
        .await
        .ok()?;
    if reply.data().len() > 64 * 1024 {
        return None;
    }
    let settings: Settings = reply.body().deserialize().ok()?;
    let flags: u32 = property(connection, owner, path, PROFILE, "Flags")
        .await
        .ok()?
        .try_into()
        .ok()?;
    parse_wireguard_profile(path, &settings, flags)
}

/// `NM_SETTINGS_CONNECTION_FLAG_UNSAVED` (`0x01`) plus generated/volatile/external.
const WG_UNSAVED_FLAGS: u32 = 0x1 | UNSAVED;

pub(crate) fn parse_wireguard_profile(
    path: &str,
    settings: &Settings,
    flags: u32,
) -> Option<WireGuardProfileInfo> {
    if flags & WG_UNSAVED_FLAGS != 0 {
        return None;
    }
    let connection = settings.get("connection")?;
    if text(connection, "type")? != "wireguard"
        || text(connection, "id")? != network_wireguard::PROFILE_ID
        || text(connection, "interface-name")? != network_wireguard::INTERFACE_NAME
    {
        return None;
    }
    let uuid = text(connection, "uuid")?;
    if uuid.len() != 36 || !uuid.bytes().all(|b| b == b'-' || b.is_ascii_hexdigit()) {
        return None;
    }
    let autoconnect = match connection.get("autoconnect") {
        Some(value) => bool::try_from(value).ok()?,
        None => true,
    };
    if !autoconnect {
        return None;
    }
    // Preserve Wi-Fi primary-route and IPv6-disabled invariants from wireguard.mjs.
    let never_default = settings
        .get("ipv4")
        .and_then(|ipv4| ipv4.get("never-default"))
        .and_then(|value| bool::try_from(value).ok())
        .unwrap_or(false);
    if !never_default {
        return None;
    }
    let ipv6_disabled = settings
        .get("ipv6")
        .and_then(|ipv6| text(ipv6, "method"))
        .is_some_and(|method| method == "disabled");
    if !ipv6_disabled {
        return None;
    }

    // Require an eligible peer with a valid endpoint AND persistent-keepalive > 0;
    // idle tunnels explicitly configured with --keepalive 0 legitimately have no
    // recent handshake and must not be cycled.
    let peers_val = settings.get("wireguard")?.get("peers")?;
    let endpoint = extract_eligible_peer_endpoint(peers_val)?;
    Some(WireGuardProfileInfo {
        identity: ProfileIdentity {
            path: path.into(),
            uuid: uuid.into(),
        },
        endpoint,
    })
}

fn extract_eligible_peer_endpoint(peers_val: &OwnedValue) -> Option<String> {
    let peers: Vec<HashMap<String, OwnedValue>> = if let Ok(typed) =
        Vec::<HashMap<String, OwnedValue>>::try_from(peers_val.try_clone().ok()?)
    {
        typed
    } else {
        Vec::<OwnedValue>::try_from(peers_val.try_clone().ok()?)
            .ok()?
            .into_iter()
            .take(16)
            .filter_map(|v| HashMap::<String, OwnedValue>::try_from(v).ok())
            .collect()
    };
    peers.into_iter().take(16).find_map(|peer| {
        let keepalive = peer.get("persistent-keepalive").and_then(|val| {
            u32::try_from(val)
                .ok()
                .or_else(|| u16::try_from(val).ok().map(u32::from))
        })?;
        if keepalive == 0 {
            return None;
        }
        let raw = text(&peer, "endpoint")?;
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.len() > 255
            || !trimmed
                .bytes()
                .all(|b| b.is_ascii_graphic() && !b.is_ascii_whitespace())
        {
            return None;
        }
        Some(trimmed.to_string())
    })
}

fn invalid(value: &str) -> Error {
    Error::Invalid(value.into())
}
pub(crate) fn bus_error(_: impl std::fmt::Display) -> Error {
    // D-Bus errors can include arbitrary peer text; status must not echo it.
    invalid("NetworkManager observation is unavailable")
}

#[cfg(test)]
#[path = "network_observation_tests.rs"]
mod tests;
