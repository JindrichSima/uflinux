#!/bin/sh
# Use a private bus and home for both services and test clients. Run after install.
set -eu
if [ "${1:-}" != --isolated ]; then
    exec dbus-run-session -- sh "$0" --isolated
fi
cd "$(dirname "$0")"
export DBUS_SYSTEM_BUS_ADDRESS="${DBUS_SESSION_BUS_ADDRESS:?}"
export UFLINUX_TEST_CONNMAN_FIXTURE=1 UFLINUX_TEST_BUS=1 UFLINUX_TEST_WATCH=1 UFLINUX_TEST_OBEX=1
XDG_RUNTIME_DIR=$(mktemp -d)
export XDG_RUNTIME_DIR HOME="$XDG_RUNTIME_DIR/home" XDG_CONFIG_HOME="$XDG_RUNTIME_DIR/conf"
export XDG_DATA_HOME="$HOME/.local/share" XDG_CACHE_HOME="$HOME/.cache"
mkdir -p "$HOME"
pids=""
cleanup() {
    for pid in $pids; do kill "$pid" 2>/dev/null || :; done
    wait || :
    rm -rf "$XDG_RUNTIME_DIR"
}
trap cleanup EXIT
python3 mock-connman.py & pids="$! $pids"
python3 mock-bluez.py & pids="$! $pids"
gdbus wait --session --timeout 5 net.connman
gdbus wait --session --timeout 5 org.bluez
uflinux-desktop --headless-settings & pids="$! $pids"
gdbus wait --session --timeout 10 org.uflinux.Settings1
python3 settings-vpn-bluetooth-protocol.py
