# Internet Play over a WireGuard Tunnel

Space-Wars cabinets and Clocks play over the internet by enrolling each unit
into a private RFC 1918 WireGuard tunnel managed directly by NetworkManager.
No game port is forwarded to the internet, no extra background daemon is added,
and the game's own station protocol stays unchanged.

## Why a Kernel WireGuard Profile

- **Already in the image:** the Raspberry Pi image kernel (`6.12.93-v8`) ships
  `wireguard.ko.xz` and NetworkManager `1.46.6`, which loads WireGuard profiles
  natively from `/data/NetworkManager/system-connections/`. No kernel rebuild
  or extra package is required on deployed units.
- **No new TCP listeners:** WireGuard runs in the kernel over UDP, so
  `network-session-probe` (`crates/engine-os-manager/src/network_sessions.rs`)
  sees zero added TCP listeners when checking idle state for updates.
- **Wi-Fi policy stays intact:** each generated profile sets
  `ipv4.never-default=true`, `ipv6.method=disabled`, and routes only the tunnel
  subnet (`allowed-ips=10.77.0.0/24;`). Wi-Fi (`802-11-wireless`) remains
  NetworkManager's `PrimaryConnection`, OTA traffic still goes directly over
  local internet, and Wi-Fi reconnect candidate selection ignores WireGuard
  profiles.
- **Private addresses only:** `engine-client` accepts RFC 1918 private
  addresses (such as `10.77.0.x:43587`) in `stations.toml` `[[saved]]` entries
  and refuses public IPv4 addresses. Because multicast discovery does not cross
  a tunnel, enrolled peers appear in the Stations / Multiplayer list via their
  saved tunnel addresses.

## Choosing a Meeting Point

The unit-side profile is endpoint-agnostic (`endpoint = <host_or_ip>:<port>`
plus the hub's public key), so switching meeting points only changes one field
in your local workstation registry:

- **Home router UDP port forward (recommended when available):** forward one
  UDP port (for example `51820`) to a WireGuard-capable home router or always-on
  home host (with DDNS or a static public IPv4). Zero monthly cost and direct
  latency to home cabinets and Clocks.
- **Small WireGuard VPS:** best when the home ISP uses CGNAT or when you prefer
  a fixed public IP without router forwarding. Enable IPv4 forwarding
  (`net.ipv4.ip_forward=1`) so enrolled stations can reach each other across
  the tunnel subnet.

## Enrollment, Syncing, and Revocation

All private keys, preshared keys, endpoints, and peer addresses stay strictly
in `yocto/wireguard-peers.local.json` (`0600`, gitignored). Never commit keys
or unit addresses to the repository or `docs/`.

Run all commands from `yocto/`:

```sh
# 1. Initialize the local registry (omit --hub-pubkey to generate a hub keypair,
#    or pass --hub-pubkey <base64> if your router already has one).
npm run wireguard -- init --endpoint vpn.example.invalid:51820 --subnet 10.77.0.0/24

# 2. Enroll each cabinet or Clock (generates X25519 keys via Node crypto;
#    station names use ASCII [A-Za-z0-9_-] matching stations/wire.rs).
npm run wireguard -- enroll sw-picade --station-name Picade-1 --ssh-host sw-picade.local --psk
npm run wireguard -- enroll sw-clock --station-name Living-Room-Clock --ssh-host sw-clock.local --psk

# 3. Print the hub config (add --include-private-key only when piping straight
#    to your hub host) and apply it on your router or VPS.
npm run wireguard -- hub-config

# 4. Push spacewars-wg.nmconnection (0600 root:root) and merge tunnel peers
#    into /data/spacewars/config/stations.toml without touching LAN [[saved]]
#    entries, then reload and activate the tunnel over SSH as swadmin.
npm run wireguard -- sync --all --dry-run
npm run wireguard -- sync --all

# 5. Check tunnel addresses, active connections, and PrimaryConnectionType.
npm run wireguard -- status --all
```

### Rotating or Revoking a Unit

- **Rotate a keypair:** `npm run wireguard -- enroll <unit-id> --rotate`, then
  update the hub config and `sync <unit-id>`.
- **Revoke a lost or retired unit:**
  ```sh
  npm run wireguard -- revoke <unit-id> --push
  ```
  Apply the updated `npm run wireguard -- hub-config` on the hub immediately so
  the revoked unit's public key is dropped even if the unit is offline. Passing
  `--push` also deletes `spacewars-wg.nmconnection` and tunnel `[[saved]]`
  entries on the unit if reachable, and updates peer lists on remaining units.

### Flash-Time Injection

When flashing a new card or drive with `npm run flash`, if
`yocto/wireguard-peers.local.json` contains an active unit matching the
flashed `--hostname` (or an explicit `--wireguard-unit <unit-id>`), the flash
tool automatically injects `/data/NetworkManager/system-connections/spacewars-wg.nmconnection`
(`0600`, `root:root`) and merges tunnel `[[saved]]` entries into
`/data/spacewars/config/stations.toml` (`0644`, `spacewars:spacewars`).
`/data` backup and restore preserves both files across reflashes and OTA
updates, and Wi-Fi backup detection ignores WireGuard-only profiles.

## Stale-Handshake and DDNS Endpoint Recovery

NetworkManager `1.46.6` already schedules periodic endpoint DNS re-resolution
after 30 minutes and on DNS configuration changes, while kernel WireGuard
keeps sending packets to its active numeric endpoint IP until refreshed. If a
home hub's ISP rotates its public IPv4 address or a remote NAT router drops the
UDP mapping, `engine-os-manager` accelerates recovery from a dedicated
background worker without blocking the network coordinator, disturbing
Wi-Fi/OTA downloads, or rebooting the device:

- **Eligibility:** runs only for a saved, `ipv4.never-default=true`,
  `ipv6.method=disabled` `spacewars-wg` (`wg-sw`) profile that has
  `persistent-keepalive` enabled (`> 0`). Idle tunnels configured with
  `--keepalive 0` are left untouched. Recovery stays inactive while primary
  networking (`802-11-wireless` or `802-3-ethernet`) is down, NetworkManager
  has an active checkpoint, or the in-app **Settings → Network** setup flow is
  open.
- **How it detects a stale tunnel:** every 30 seconds the worker inspects the
  saved `spacewars-wg` profile via NetworkManager (never reading or storing
  secrets) and reads the kernel `wg-sw` peer handshake timestamp via read-only
  Generic Netlink (parsing in place and zeroizing receive buffers on drop).
  With `persistent-keepalive=25`, a healthy peer rekeys every ~2 minutes. If
  the handshake stays at zero or stops advancing for **5 minutes** of monotonic
  uptime while primary networking stays continuously up, recovery triggers.
- **How it recovers:** it re-resolves the configured endpoint hostname with a
  bounded 3-second timeout (if DNS is unavailable, it keeps the tunnel intact
  and backs off rather than churning the interface), re-checks coordinator
  authorization, and deactivates and reactivates `spacewars-wg` through
  NetworkManager so kernel WireGuard picks up any rotated IP and a fresh
  ephemeral UDP source port. If reactivation fails or completes asynchronously
  into an inactive state, retries track the original profile identity and keep
  trying until `spacewars-wg` reaches a confirmed active state.
- **Bounded backoff:** retries back off exponentially from 2 minutes to 4, 8,
  16, and a 30-minute ceiling, resetting once a fresh handshake completes or
  primary networking reconnects. Recovery logs at `WARN` level (visible under
  the default `spacewars-system.service` journal filter), never reboots the
  unit, never changes `PrimaryConnectionType`, and never opens a TCP listener
  (`other_tcp_listeners: 0`).

## Recommended Hub Firewall Isolation

Keep remote gifted units isolated to the tunnel subnet so a compromised remote
device cannot reach your home LAN **or** hub-local services (SSH, management
APIs, DNS, etc.), while still allowing Clock-to-Clock peer traffic inside
`10.77.0.0/24` and outbound admin SSH into the tunnel.

Because enrolled units restrict `allowed-ips=10.77.0.0/24;` on `wg-sw`, Linux
drops packets arriving over `wg-sw` whose source IP is outside `10.77.0.0/24`.
Run admin SSH either **from the hub itself** (using its `10.77.0.1` tunnel
address), from an **enrolled workstation** with its own `10.77.0.x` peer
address, or from a home-LAN host only if your hub applies explicit constrained
routing plus SNAT/masquerade to `10.77.0.1` for outbound `wg-sw` traffic.

### RouterOS (MikroTik) Hub Example

Place these rules **above** your default `input` and `forward` drop/accept
rules, adjusting `wg-sw`, `WAN`, and `10.77.0.0/24` to match your router and
local registry:

```routeros
# 1. Input chain: accept WireGuard UDP handshakes on WAN only.
/ip firewall filter add chain=input in-interface-list=WAN protocol=udp dst-port=51820 \
    action=accept comment="Allow WireGuard UDP on WAN"

# 2. Input chain: allow established/related replies to hub-initiated connections,
#    then drop all new connections from remote tunnel units to hub-local services.
/ip firewall filter add chain=input in-interface=wg-sw connection-state=established,related \
    action=accept comment="Allow WireGuard established replies to hub"
/ip firewall filter add chain=input in-interface=wg-sw action=drop \
    comment="Block remote Space-Wars tunnel units from hub-local services"

# 3. Forward chain: allow replies to admin SSH initiated toward the tunnel,
#    allow peer-to-peer Clock traffic inside 10.77.0.0/24, and drop everything else.
/ip firewall filter add chain=forward in-interface=wg-sw connection-state=established,related \
    action=accept comment="Allow WireGuard established/related replies"
/ip firewall filter add chain=forward in-interface=wg-sw out-interface=wg-sw \
    src-address=10.77.0.0/24 dst-address=10.77.0.0/24 action=accept \
    comment="Allow Space-Wars tunnel peer-to-peer"
/ip firewall filter add chain=forward in-interface=wg-sw action=drop \
    comment="Isolate remote Space-Wars tunnel units from home LAN and WAN"
```

### Linux Hub (`nftables`) Example

When hosting the hub on a dedicated Linux box inside your LAN with IPv4
forwarding enabled (`net.ipv4.ip_forward=1`):

```nft
table inet spacewars_wg {
    chain input {
        type filter hook input priority 0; policy accept;
        iifname "wg0" ct state established,related accept
        iifname "wg0" counter drop
    }
    chain forward {
        type filter hook forward priority 0; policy accept;
        iifname "wg0" ct state established,related accept
        iifname "wg0" oifname "wg0" ip saddr 10.77.0.0/24 ip daddr 10.77.0.0/24 accept
        iifname "wg0" counter drop
    }
}
```

## Phone-Hotspot Pre-Ship Rehearsal

Before gifting or shipping an enrolled unit, test it off your home Wi-Fi using a
mobile phone hotspot (or a second external ISP) so packets genuinely traverse
your hub's public DDNS endpoint and NAT:

1. **Enroll and sync:** ensure the unit has `spacewars-wg.nmconnection` and the
   home Clock's tunnel address in `/data/spacewars/config/stations.toml`, and
   forget your home Wi-Fi on the unit (**Settings → Network → Saved networks… →
   Forget network…**).
2. **Connect to the phone hotspot:** join the hotspot using the touchscreen,
   tap **Keep this network**, and confirm the Clock syncs local time.
3. **Verify remote SSH diagnostics and hub isolation:** from the hub (or an
   enrolled workstation inside `10.77.0.0/24`), SSH over the tunnel as
   `swadmin@10.77.0.<unit>` and verify:
   - `engine-os-manager network-probe` shows `"wireless_available": true`.
   - `busctl get-property org.freedesktop.NetworkManager /org/freedesktop/NetworkManager org.freedesktop.NetworkManager PrimaryConnectionType`
     returns `s "802-11-wireless"`.
   - `engine-os-manager network-session-probe` shows `"other_tcp_listeners": 0`.
   - From the remote unit, probe a hub-local TCP port on `10.77.0.1` (for
     example SSH port `22`, which definitely routes across `wg-sw`) and confirm
     it times out while the hub's `input` drop counter increments.
4. **Verify Clock-to-Clock traffic:** open **More… → System → Multiplayer** (or
   trigger a visiting duck between the two Clocks) and confirm both Clocks show
   **Connected** and exchange a visiting duck cleanly across the external link.
5. **Rehearse stale-handshake recovery (optional before first release):**
   temporarily block UDP `51820` on the hub (or rotate a test endpoint record)
   for >5 minutes, restore it, and verify:
   - `journalctl -u spacewars-system.service` on the unit records
     `NetworkManager accepted WireGuard tunnel reactivation after stale handshake`.
   - The hub shows a fresh advancing WireGuard handshake (`wg show` or
     RouterOS peer `last-handshake`) and remote SSH + Multiplayer reconnect
     cleanly without rebooting the unit.
6. **Clean up:** forget the phone hotspot via **Saved networks… → Forget
   network…** (and rejoin a temporary test network before any overnight soak,
   or shut down cleanly for final handoff).

## Expected Behavior over WAN Latency

- **Chess, Clock visiting ducks, and two-Clock birds' chess:** TCP event-driven;
  tolerant of 100+ ms RTT with no timing changes.
- **Remote seats (Spacewars, Pizza, Scorched Earth):** UDP frame fragments cap
  at 1200 bytes (clearing WireGuard's 1280/1420-byte MTU with no IP
  fragmentation), and held-state input expires only after 300 ms of silence.
  Rehearsed in `stations::remote::tests::remote_seats_streaming_and_held_input_survive_simulated_wan_rtt`
  at ~50 ms RTT with steady frame delivery and zero dropped held inputs.
- **NES multiplayer:** uses 1–2 frames of lockstep delay plus 4-frame rollback,
  with its link-health gate currently requiring worst probe RTT <= 49.9 ms and
  at most 1 lost probe out of 90. Metro/nearby links under that bound work as
  on LAN; higher-RTT links decline cleanly at the link probe instead of
  stuttering.

## Hardware Qualification Summary

Verified end-to-end on two Raspberry Pi cabinets (`sw-picade` and `sw-picade-3`,
kernel `6.12.93-v8`, NetworkManager `1.46.6`) against a temporary WireGuard hub
on a RouterOS `7.21.5` router:

- `npm run wireguard -- init`, `enroll --psk`, `sync --all`, and `revoke --push`
  activated and later removed `wg-sw` (`mtu 1420`) cleanly over SSH without
  rebooting or disrupting Wi-Fi.
- Tunnel routing kept the default route on `wlan0` and routed only the RFC 1918
  tunnel subnet across `wg-sw`; two-hop encrypted pings between the two
  cabinets through the hub saw 0% loss (`16.1 ms` average RTT, TTL 63).
- `engine-os-manager network-probe` reported `wireless_available: true` and
  `PrimaryConnectionType: "802-11-wireless"` on both cabinets while the tunnel
  was active, and `engine-os-manager network-session-probe` reported
  `other_tcp_listeners: 0`.
- Opening the in-app Stations page loaded the saved tunnel peer, connected
  directly over the tunnel subnet on TCP port `43587` (`Connected` on both
  cabinets with live WireGuard rx/tx traffic on the hub), and the in-app
  Network page continued showing the active Wi-Fi connection normally.
- Revoking both units with `revoke --push` removed `spacewars-wg.nmconnection`
  and restored both cabinets and the router to their original configurations.
