#!/usr/bin/env bash
# Exercise real Avahi in a private Linux network. Build outside the namespace
# so Cargo and its cache operate as the normal user.
set -euo pipefail
cd "$(dirname "$0")/.."
test_bin=$(cargo test --locked -p engine-client --test ui_control_functional \
    --no-run --message-format=json-render-diagnostics |
    jq -er 'select(.target.name == "ui_control_functional" and .executable != null) | .executable')
test -x "$test_bin"
if [[ $# -eq 1 ]]; then
    SPACEWARS_NEWER_CLIENT=$(realpath "$1")
    test -x "$SPACEWARS_NEWER_CLIENT"
    export SPACEWARS_NEWER_CLIENT
elif [[ $# -gt 1 ]]; then
    echo "Usage: $0 [client-with-newer-protocol]" >&2
    exit 2
fi

# The first namespace owns a dummy interface with no route to the LAN.
# Run D-Bus, Avahi and clients as the same unprivileged user in the second
# namespace. Avahi expects its own uid and gid for its runtime directory.
# The inner shells expand these arguments after entering their namespaces.
# shellcheck disable=SC2016
exec unshare --user --map-root-user --net --mount --uts --pid --fork --kill-child --mount-proc \
    bash -eu -c '
    hostname station-test
    mount -t tmpfs tmpfs /run/avahi-daemon
    mount -t tmpfs tmpfs /run/dbus
    ip link set lo up
    ip link add swtest type dummy
    export SPACEWARS_TEST_LAN=192.168.75.1
    ip address add "$SPACEWARS_TEST_LAN/24" dev swtest
    ip link set swtest up multicast on
    exec unshare --user --map-user=avahi --map-group=avahi bash -eu -c "$1" -- "$2"
' -- '
    export DBUS_SYSTEM_BUS_ADDRESS=unix:path=/run/dbus/stations-test
    dbus-daemon --session --fork --address="$DBUS_SYSTEM_BUS_ADDRESS" --nopidfile
    printf "[server]\nuse-ipv6=no\nallow-interfaces=swtest\n" > /run/avahi-daemon/test.conf
    avahi-daemon --no-drop-root --no-chroot --no-rlimits -f /run/avahi-daemon/test.conf &
    for i in {1..50}; do
        if avahi-browse -ck _spacewars._tcp >/dev/null 2>&1; then break; fi
        sleep .1
    done
    avahi-browse -ck _spacewars._tcp >/dev/null
    timeout 120 xvfb-run -a "$1" --ignored --exact stations::stations_require_approval_and_track_three_clients_across_page_changes
' "$test_bin"
