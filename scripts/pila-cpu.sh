#!/bin/sh
# Run in a terminal in the affected UFlinux session. No root or trace tools.
set -eu
export LC_ALL=C
pid=${UFLINUX_COMPOSITOR_PID:-}
case "$pid" in
    ''|*[!0-9]*) echo "Run inside the UFlinux desktop session." >&2; exit 1 ;;
esac
proc=/proc/$pid
if [ "$(cat "$proc/comm" 2>/dev/null)" != pila ]; then
    echo "The session compositor PID does not identify a running Pila." >&2
    exit 1
fi
duration=${1:-15}
set_phases=${2:-basic}
case "$duration" in
    ''|*[!0-9]*|0|0*|????*) echo "Usage: sh pila-cpu.sh [seconds per phase, 1-999] [basic|full]" >&2; exit 1 ;;
esac
case "$set_phases" in
    basic|full) ;;
    *) echo "Choose basic or full." >&2; exit 1 ;;
esac
hz=$(getconf CLK_TCK)
main=$proc/task/$pid

snapshot() {
    # Process stat includes workers. The leader's task stat covers only
    # the main loop. Strip the parenthesized comm before indexing fields.
    awk '
        FILENAME == ARGV[1] { time = $1; next }
        FILENAME == ARGV[2] { sub(/^.*\) /, ""); total = $12 + $13; start = $20; next }
        FILENAME == ARGV[3] { sub(/^.*\) /, ""); leader = $12 + $13; next }
        /^(non)?voluntary_ctxt_switches:/ { switches += $2 }
        END { print time, start, total, leader, switches + 0 }
    ' /proc/uptime "$proc/stat" "$main/stat" "$main/status"
}

measure() {
    printf '\n%s (%s seconds, starting in 3 seconds)\n' "$1" "$duration"
    sleep 3
    before=$(snapshot)
    initial_pss=$(awk '/^Pss:/ {print $2}' "$proc/smaps_rollup" 2>/dev/null || :)
    sleep "$duration"
    after=$(snapshot)
    final_pss=$(awk '/^Pss:/ {print $2}' "$proc/smaps_rollup" 2>/dev/null || :)
    if [ -n "$initial_pss" ] && [ -n "$final_pss" ]; then
        printf 'PSS %s -> %s KiB\n' "$initial_pss" "$final_pss"
    fi
    awk -v hz="$hz" -v before="$before" -v after="$after" 'BEGIN {
        split(before, a); split(after, b)
        seconds = b[1] - a[1]
        if (seconds <= 0 || a[2] != b[2] || b[3] < a[3] || b[4] < a[4] || hz <= 0)
            exit 1
        scale = 100 / (hz * seconds)
        total = (b[3] - a[3]) * scale
        leader = (b[4] - a[4]) * scale
        printf "Pila %.2f%%   main %.2f%%   workers ~%.2f%%   main context switches/s %.1f\n",
            total, leader, (total > leader ? total - leader : 0), (b[5] - a[5]) / seconds
    }'
}

printf 'Kernel %s   Renderer %s\n' "$(uname -r)" "${UFLINUX_RENDERER:-unknown}"
for device in /sys/class/drm/card[0-9]*/device; do
    [ -r "$device/vendor" ] && [ -r "$device/device" ] || continue
    printf '%s %s %s\n' "$device" "$(cat "$device/vendor")" "$(cat "$device/device")"
done
echo "CPU is measured as a percentage of one logical CPU."
measure "Leave the desktop still, with video and live monitors paused"
measure "Move only the pointer across the desktop"
measure "Drag a window continuously"
if [ "$set_phases" = full ]; then
    measure "Resize a window continuously"
    measure "Scroll the same local document"
    measure "Play the same local video in a window"
    measure "Drag another window across the playing video"
fi
