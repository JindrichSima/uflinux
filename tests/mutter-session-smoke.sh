#!/bin/sh
# Exercise installed clients on an isolated bus and two software monitors.
set -eu
runtime=$(mktemp -d)
trap 'rm -rf "$runtime"' EXIT
export HOME=$runtime XDG_RUNTIME_DIR=$runtime GSETTINGS_BACKEND=memory
export XDG_CONFIG_HOME=$runtime/config XDG_STATE_HOME=$runtime/state XDG_CACHE_HOME=$runtime/cache
export XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=UFlinux GDK_BACKEND=wayland GTK_A11Y=none
export LIBGL_ALWAYS_SOFTWARE=1 GSK_RENDERER=cairo
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY XAUTHORITY
timeout 30 dbus-run-session -- /usr/bin/uflinux-compositor --headless \
    --virtual-monitor 1280x720@60 --virtual-monitor 1024x768@60 --no-x11 --role=test -- sh -ec '
    windows() {
        gdbus call --session --dest org.uflinux.Compositor1 --object-path /org/uflinux/Compositor1 \
            --method org.uflinux.Compositor1.ListWindows
    }
    await_file() {
        for i in $(seq 100); do
            if [ -e "$1" ]; then return 0; fi
            sleep .05
        done
        return 1
    }
    gtk4-demo &
    demo=$!
    swayidle timeout 1 "touch $XDG_RUNTIME_DIR/idle" &
    idle=$!
    trap "kill $demo $idle || :" EXIT
    await_file "$XDG_RUNTIME_DIR/idle"
    windows | grep -q "true, false, true, false"
    for n in 1 2; do
        uflinux-lockscreen --lock > "$XDG_RUNTIME_DIR/locked-$n" &
        locker=$!
        for i in $(seq 100); do
            if grep -qx locked "$XDG_RUNTIME_DIR/locked-$n"; then break; fi
            sleep .05
        done
        grep -qx locked "$XDG_RUNTIME_DIR/locked-$n"
        kill -KILL "$locker"
        wait "$locker" || :
        if windows >"$XDG_RUNTIME_DIR/reply" 2>&1; then exit 1; fi
        grep -q "Session locked" "$XDG_RUNTIME_DIR/reply"
    done'
