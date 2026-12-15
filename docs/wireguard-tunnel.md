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
