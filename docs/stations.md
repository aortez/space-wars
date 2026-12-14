# Stations on a home network

Open **App Settings → Stations** on both devices. Choose the other station by
name. The person there checks the request and presses **Accept** or **Decline**.
A request expires after a minute. Only accept requests you expect. Display
names and saved addresses do not prove identity, and the connection is
unencrypted. Use a trusted home network.

The station that accepts hosts the session. A third station can ask that host
to join. If the host is playing or showing the Clock, a notice directs the
person to Stations. The request cannot open a menu, pause a game or start a
scenario. This page establishes the session. Individual games still need
their own multiplayer support.

**Back** keeps a connected session. **Leave session** on the host disconnects
everyone. A guest can leave on its own. Losing the host ends the session. A
fresh connection always needs another press.

## Finding stations

Linux clients use the Avahi daemon through `avahi-browse` and
`avahi-publish-service`. If a host discovered over IPv4 resolves to an IPv6
address, the client asks `avahi-resolve-host-name` for its IPv4 address.
If the list stays empty, the client checks again after four seconds and
every thirty seconds after that. The host advertises `_spacewars._tcp` while it can
take a guest. A guest or a full host withdraws its advertisement and closes
its listener. With Stations closed and no session, the client has no station
sockets. The default port is TCP 43587. This first implementation accepts
private and link-local IPv4 addresses.

Each client keeps up to twelve recent peers in `recent-stations.json` beside
its settings. Only accepted sessions add entries. Manually configured
stations have a separate list. If discovery is unavailable, use a saved
entry. To configure a station before its first connection, create
`stations.toml` in the same directory. All fields are optional.

- `name` defaults to the short hostname on Linux. Choose a distinct name of
  up to 32 ASCII letters, digits, hyphens or underscores, starting with a
  letter or digit.
- `port` selects a listening port from 1024 through 65535.
- Each of up to twenty `[[saved]]` tables has a `name` and an `address` string containing
  the peer's IPv4 address and port, separated by a colon.
- `loopback_only = true` restricts local tests to the same computer and
  disables Avahi. Use separate configuration directories and ports.

Keep these files on the device. A saved address changes neither the version
check nor the requirement to accept on the host.

## Session behavior

Each guest has one ordered TCP connection to the host. Both ends send a
versioned greeting first. On mismatch both identify the older station.
The host publishes a numbered membership list for every join or departure.
Readers reject invalid ordering, duplicate names and records over 1024 bytes.
Protocol version 3 adds NES play to the Chess support from version 2.
All stations need the same version. For Chess, the host checks each guest's
messages against the sender's connection and confirms that the destination
belongs to the session. Two guests can play through a host that has no copy
of their game.

[Chess](chess-standalone.md#playing-another-station) offers a connected
station under **New Game → Play a station**. Joining allows invitations.
Starting a match still needs acceptance inside Chess.

[NES Library](nes-rom-library.md#play-at-two-stations) needs exactly two
stations. The host plays port 1 and the guest plays port 2. Starting a linked
game closes the host to further joins. The two clients exchange cartridge
identities, core and state format versions, game IDs and temporary UDP ports
over the accepted TCP connection. Each station runs its own copy from reset.
Each UDP packet carries the newest buttons, seven previous samples, and a
one-byte frame-advantage hint for gentle clock pacing. Each client predicts up
to four frames ahead by repeating the last confirmed remote input, restoring a
pre-allocated rollback slot and replaying headlessly on misprediction. Pauses,
confirmed 120-frame state hashes and any repair travel over TCP. A repair can
transfer a host savestate from the confirmed checkpoint after a mismatch. The
cartridge image stays on each station.

On the kiosk the Stations worker takes the OS manager's renewable setup hold
before opening a socket. It releases the hold after closing the session and
its Avahi helpers. The idle probe still counts every listener. Automatic
installation sees no idle time while the page is open or a session is active.

## Checks

The control API exposes `launcher.stations` and `pause.stations`. Activate
`settings.stations` from App Settings. Read the current controls for the
join or response ID. A response belongs to one request.

Run the save and Stations worker tests with
`cargo test --locked -p engine-chess-save -p engine-client --lib`.
The loopback tests use temporary configuration directories. One restarts
two workers in separate processes with a saved move still to send. Another
routes between two guests and interrupts a write before acknowledgement.

Run the three-client session test and the two-client Chess and NES tests
on Linux with a virtual display.

```sh
xvfb-run -a cargo test --locked -p engine-client --test ui_control_functional -- --ignored stations::
```

This uses saved addresses on loopback. To exercise discovery, run
[`tools/test-stations-lan.sh`](../tools/test-stations-lan.sh) on Linux with
unprivileged user namespaces, `iproute2`, `jq`, Xvfb, D-Bus, the Avahi daemon
and its command-line utilities installed. The script runs the same workflow
with an isolated network interface and a private bus and daemon. The clients
start without saved addresses. The test checks that guests and a full host
stop listening and advertising, and that the host can take a request while
showing the Clock. Pass a path to a client built with a newer station protocol
to also check that both ends identify the older station and refuse the join.

On hardware, repeat with Avahi on each pair of devices. Verify that a third
station can join, both guests notice host loss, and the listener disappears
after the last session and page close. Check Wi-Fi retention in partial offline mode, automatic
installation deferral and subsequent idle detection. Exercise both renderers
and the physical controls on each screen.
