#!/bin/sh
set -eu
runtime=$(mktemp -d)
trap 'rm -rf "$runtime"' EXIT
export XDG_RUNTIME_DIR="$runtime" GSETTINGS_BACKEND=memory
export LIBGL_ALWAYS_SOFTWARE=1 GSK_RENDERER=cairo
export GSETTINGS_SCHEMA_DIR="$PWD/output/data"
glib-compile-schemas "$GSETTINGS_SCHEMA_DIR"
bin=output/src/uflinux-compositor
readelf -d "$bin" >"$runtime/deps"
if grep -E 'NEEDED.*(mutter|clutter|cogl)' "$runtime/deps"; then exit 1; fi
headless() {
	timeout 30 dbus-run-session -- "$bin" --headless --virtual-monitor 1280x720@60 --no-x11 "$@"
}
headless --role=installer -- python3 "$1"
headless --role=test -- sh -ec '
	test "$UFLINUX_COMPOSITOR" = mutter
	test -n "$UFLINUX_RENDERER"
	gtk4-demo &
	pid=$!
	trap "kill $pid || :" EXIT
	for i in $(seq 100); do
		if gdbus call --session --dest org.uflinux.Compositor1 --object-path /org/uflinux/Compositor1 \
			--method org.uflinux.Compositor1.ListWindows | grep -q "true, false, true, false"; then
			gdbus call --session --dest org.uflinux.Compositor1 --object-path /org/uflinux/Compositor1 \
				--method org.uflinux.Compositor1.ListPointing
			gdbus call --session --dest org.uflinux.Compositor1 --object-path /org/uflinux/Compositor1 \
				--method org.uflinux.Compositor1.Preferences true false 0 200 4 \
				"[[(0, 0, 6000, 12000), (6000, 0, 12000, 12000)]]"
			control() {
				gdbus call --session --dest org.uflinux.Compositor1 --object-path /org/uflinux/Compositor1 \
					--method org.uflinux.Compositor1."$@"
			}
			control Configure "{\"motion\": 1}"
			control Bindings "{}"
			control WindowRules "[]"
			control InputProfiles "{}"
			control TestOutput 1024 768
			control TestState | grep -q Meta-1
			control TestOutput 0 0
			control TestState | grep -q Meta-0
			for action in overview overview snap snap show-desktop show-desktop; do
				gdbus call --session --dest org.uflinux.Compositor1 --object-path /org/uflinux/Compositor1 \
					--method org.uflinux.Compositor1.WindowAction 0 "$action"
				sleep .1
			done
			gdbus call --session --dest org.gnome.Shell.Introspect --object-path /org/gnome/Shell/Introspect \
				--method org.gnome.Shell.Introspect.GetWindows | grep -q "app-id"
			exit 0
		fi
		sleep .1
	done
	exit 1'
