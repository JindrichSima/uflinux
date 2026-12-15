#!/bin/sh
# Preserve the packaged translations, icon and MIME types, including on upgrade.
# Direct D-Bus activation bypasses Exec, so route the desktop entry through
# the first-launch wrapper. The normal Amberol executable is unchanged.
id=io.bassi.Amberol.desktop
entry=/usr/share/applications/$id
override=/usr/share/uflinux/desktop-session/applications/$id
if [ -f "$entry" ] && [ -x /usr/libexec/uflinux-amberol ]; then
	sed -e 's|^Exec=amberol |Exec=/usr/libexec/uflinux-amberol |' \
		-e 's/^DBusActivatable=true$/DBusActivatable=false/' "$entry" > "$override.tmp" &&
		mv "$override.tmp" "$override"
else
	rm -f "$override"
fi
# Flatpak imports the bundled definitions and their keys while opening the repo.
# The poke is a head start, not a guarantee: flatpak reads the same directory
# whenever a user next asks it for a list of remotes. So a poke that fails is
# worth reading in the log and not worth failing the installation over, which is
# what it did on RISC-V, where flatpak answers `error: GPG: Unable to export
# keys: GPGME: No data` and apk counts the trigger as an error of its own.
[ -x /usr/bin/flatpak ] || exit 0
/usr/bin/flatpak remotes --system --columns=name >/dev/null
exit 0
