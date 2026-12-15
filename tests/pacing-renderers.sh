#!/bin/sh
# Compare graphics paths in fresh private Pila sessions on a render node.
# This never switches the active display or tests DRM presentation timing.
set -eu
if [ "${1:-}" = --session ]; then
    side=$2 pair=$3
    shift 3
    export XDG_RUNTIME_DIR="$run" XDG_STATE_HOME="$run/state" XDG_CONFIG_HOME="$run/config"
    export HOME="$run" XDG_CACHE_HOME="$run/cache" XDG_DATA_HOME="$run/data"
    export XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=pila GSK_RENDERER=cairo
    export DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"
    unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET PILA_SOCKET PILA_HEADLESS_DEVICE UFLINUX_PILA_DEFAULTS
    unset MESA_LOADER_DRIVER_OVERRIDE GALLIUM_DRIVER LIBGL_ALWAYS_SOFTWARE UFLINUX_PILA_ZINK UFLINUX_PILA_ATTEMPT
    mkdir -p "$XDG_CONFIG_HOME"
    printf '%s\n' 'autostart=[]' 'tool-configs=false' '[xwayland]' 'enabled=false' \
        '[animations]' 'enabled=false' '[shadow]' 'enabled=false' >"$run/pila.toml"
    cat >"$run/client" <<'CLIENT'
#!/bin/sh
printf '%s %s %s\n' "$WAYLAND_DISPLAY" "$$" "$UFLINUX_RENDERER" >"$XDG_RUNTIME_DIR/starting"
mv "$XDG_RUNTIME_DIR/starting" "$XDG_RUNTIME_DIR/ready"
exec "${UFLINUX_DESKTOP_BIN:-uflinux-desktop}" --daemon
CLIENT
    chmod 700 "$run/client"
    (
        binary=pila
        if [ -n "${UFLINUX_PILA_BASELINE:-}" ]; then
            binary=$UFLINUX_PILA_BASELINE
            if [ "$side" = candidate ]; then binary=$UFLINUX_PILA_CANDIDATE; fi
        elif [ "$side" = candidate ]; then
            export MESA_LOADER_DRIVER_OVERRIDE=zink UFLINUX_PILA_ZINK=1
        fi
        exec sh -c 'export UFLINUX_COMPOSITOR_PID=$$; exec "$@"' pila "$binary" \
            --backend headless --headless-outputs HEADLESS-1:1920x1080@60/fixed \
            --config "$run/pila.toml" --command "$run/client"
    ) >"$dest/$side-$pair.log" 2>&1 &
    pid=$!
    trap 'kill "$pid" 2>/dev/null || :; wait "$pid" 2>/dev/null || :' EXIT
    for _ in $(seq 1 200); do
        [ ! -s "$run/ready" ] || break
        kill -0 "$pid" 2>/dev/null || { tail "$dest/$side-$pair.log" >&2; exit 1; }
        sleep .1
    done
    read -r WAYLAND_DISPLAY desktop UFLINUX_RENDERER <"$run/ready"
    export WAYLAND_DISPLAY UFLINUX_RENDERER UFLINUX_COMPOSITOR_PID="$pid"
    case "$UFLINUX_RENDERER" in
        ''|*llvmpipe*|*softpipe*|*swrast*|*lavapipe*) echo "No hardware renderer" >&2; exit 1 ;;
    esac
    echo "$side $pair $UFLINUX_RENDERER"
    sleep 2
    python3 scripts/compositor-performance.py record "$side" --pair "$pair" \
        --desktop-pid "$desktop" --hz 60 --setup "headless 1920x1080 1x" \
        --scene overlap "$@" >"$run/report.json"
    mv "$run/report.json" "$dest/$side-$pair.json"
    exit
fi
: "${1:?Usage: tests/pacing-renderers.sh NEW_RESULTS_DIRECTORY [recorder options]}"
if [ -n "${UFLINUX_PILA_BASELINE:-}${UFLINUX_PILA_CANDIDATE:-}" ]; then
    for bin in "${UFLINUX_PILA_BASELINE:-}" "${UFLINUX_PILA_CANDIDATE:-}"; do
        if [ ! -x "$bin" ] || [ "${bin##*/}" != pila ]; then
            echo "Set both UFLINUX_PILA_BASELINE and UFLINUX_PILA_CANDIDATE to executable pila paths" >&2
            exit 1
        fi
    done
fi
dest=$1
shift
umask 077
mkdir "$dest"
export dest
for pair in 1 2 3; do
    for side in baseline candidate; do
        run=$(mktemp -d /tmp/uflinux-pacing.XXXXXXXX)
        export run
        trap 'rm -rf "$run"' EXIT
        dbus-run-session -- sh "$0" --session "$side" "$pair" "$@"
        rm -rf "$run"
        trap - EXIT
    done
done
