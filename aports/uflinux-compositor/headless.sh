#!/bin/sh
# Source inside a private dbus-run-session. The caller reaps $compositor.
uflinux_headless_start() {
    : "${XDG_RUNTIME_DIR:?}"
    export XDG_STATE_HOME="$XDG_RUNTIME_DIR/state" XDG_CURRENT_DESKTOP=UFlinux
    export XDG_SESSION_TYPE=wayland UFLINUX_COMPOSITOR=mutter LIBGL_ALWAYS_SOFTWARE=1
    export LP_NUM_THREADS="${LP_NUM_THREADS:-2}" GSK_RENDERER="${GSK_RENDERER:-cairo}"
    unset UFLINUX_RDS_SESSION WAYLAND_SOCKET DISPLAY
    export WAYLAND_DISPLAY="wayland-uflinux-$$"
    uflinux-compositor --headless --virtual-monitor "${1:-1920x1080@60}" --no-x11 \
        --wayland-display "$WAYLAND_DISPLAY" --role=test >"${2:-$XDG_RUNTIME_DIR/compositor.log}" 2>&1 &
    compositor=$!
    export UFLINUX_COMPOSITOR_PID="$compositor"
    for _ in $(seq 600); do
        kill -0 "$compositor" 2>/dev/null || break
        if [ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ] &&
            gdbus call --session --dest org.uflinux.Compositor1 --object-path /org/uflinux/Compositor1 \
                --method org.uflinux.Compositor1.ListWindows >/dev/null 2>&1; then return 0; fi
        sleep .1
    done
    cat "${2:-$XDG_RUNTIME_DIR/compositor.log}" >&2
    return 1
}
