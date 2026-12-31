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

Linux kernel WireGuard resolves a DNS endpoint hostname only once when
NetworkManager activates `spacewars-wg`. If the hub runs behind a dynamic home
IPv4 address and the ISP rotates its address — or if an upstream NAT router
drops the UDP mapping — `wg-sw` would otherwise keep sending packets to the
stale IP or dead NAT tuple until manually reconnected.

`engine-os-manager` monitors `spacewars-wg` automatically inside the existing
network coordinator without rebooting the device or disturbing Wi-Fi/OTA policy:

- **When it runs:** only while primary networking (`802-11-wireless` or
  `802-3-ethernet`) is connected, NetworkManager has no active checkpoint, and
  the in-app **Settings → Network** setup flow is not open.
- **How it detects a stale tunnel:** every 30 seconds it reads the saved,
  `ipv4.never-default=true` `spacewars-wg` profile from NetworkManager (without
  reading private or preshared keys) and queries the kernel `wg-sw` peer
  handshake timestamp directly via read-only Generic Netlink. With
  `persistent-keepalive=25`, a healthy peer rekeys every ~2 minutes. If the
  handshake stays at zero or stops advancing for **5 minutes** of monotonic
  uptime while primary networking is up, recovery triggers.
- **How it recovers:** it re-resolves the configured endpoint hostname with a
  bounded 3-second timeout (if DNS itself is unavailable, it keeps the existing
  tunnel untouched and backs off rather than churning the interface), then
  deactivates and reactivates `spacewars-wg` through NetworkManager so kernel
  WireGuard adopts the refreshed IP and a fresh ephemeral UDP source port.
- **Bounded backoff:** retries back off exponentially from 2 minutes to 4, 8,
  16, and a 30-minute ceiling, resetting immediately once a fresh handshake
  completes or Wi-Fi reconnects. Recovery never reboots the unit, never
  changes `PrimaryConnectionType`, and never opens a TCP listener
  (`other_tcp_listeners: 0`).

## Recommended Hub Firewall Isolation

Keep remote gifted units isolated to the tunnel subnet so a compromised remote
device cannot reach your home LAN, while still allowing Clock-to-Clock peer
traffic inside `10.77.0.0/24` and outbound admin SSH from your LAN into the
tunnel.

### RouterOS (MikroTik) Hub Example

Adjust the interface name (`wg-sw`) and subnet (`10.77.0.0/24`) to match your
local registry:

```routeros
# Allow incoming WireGuard UDP handshakes on WAN.
/ip firewall filter add chain=input protocol=udp dst-port=51820 action=accept \
    comment="Allow WireGuard UDP to hub"

# Allow established/related return traffic across the tunnel (e.g., replies to
# admin SSH initiated from the home LAN).
/ip firewall filter add chain=forward in-interface=wg-sw connection-state=established,related \
    action=accept comment="Allow WireGuard established/related replies"

# Allow peer-to-peer game/Clock traffic inside the tunnel subnet only.
/ip firewall filter add chain=forward in-interface=wg-sw out-interface=wg-sw \
    src-address=10.77.0.0/24 dst-address=10.77.0.0/24 action=accept \
    comment="Allow Space-Wars tunnel peer-to-peer"

# Drop all other new connections initiated from remote tunnel units toward your
# home LAN or WAN.
/ip firewall filter add chain=forward in-interface=wg-sw action=drop \
    comment="Isolate remote Space-Wars tunnel units from home LAN"
```

### Linux Hub (`nftables`) Example

When hosting the hub on a dedicated Linux box inside your LAN with IPv4
forwarding enabled (`net.ipv4.ip_forward=1`):

```nft
table inet spacewars_wg {
    chain forward {
        type filter hook forward priority 0; policy accept;
        iifname "wg0" ct state established,related accept
        iifname "wg0" oifname "wg0" ip saddr 10.77.0.0/24 ip daddr 10.77.0.0/24 accept
        iifname "wg0" drop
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
3. **Verify remote SSH diagnostics:** from your workstation on the home LAN (or
   hub), SSH over the tunnel subnet as `swadmin@10.77.0.<unit>` and verify:
   - `engine-os-manager network-probe` shows `wireless_available: true` and
     `PrimaryConnectionType: "802-11-wireless"`.
   - `engine-os-manager network-session-probe` shows `other_tcp_listeners: 0`.
   - The remote unit cannot open new connections to unrelated home-LAN hosts
     (confirming hub firewall isolation).
4. **Verify Clock-to-Clock traffic:** open **More… → System → Stations** (or
   trigger a visiting duck between the two Clocks) and confirm both Clocks show
   **Connected** and exchange a visiting duck cleanly across the external link.
5. **Rehearse stale-handshake recovery (optional before first release):**
   temporarily drop or block UDP `51820` on the hub (or rotate the hub's DDNS
   test record) for >5 minutes, restore it, and check
   `journalctl -u spacewars-system.service` on the unit for
   `refreshed WireGuard tunnel after stale handshake` followed by automatic
   reconnection without rebooting.
6. **Clean up:** forget the phone hotspot via **Saved networks… → Forget
   network…** before shutting down and boxing the Clock.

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
