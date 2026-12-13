#!/bin/sh
# Flatpak imports the bundled definitions and their keys while opening the repo.
# The poke is a head start, not a guarantee: flatpak reads the same directory
# whenever a user next asks it for a list of remotes. So a poke that fails is
# worth reading in the log and not worth failing the installation over, which is
# what it did on RISC-V, where flatpak answers `error: GPG: Unable to export
# keys: GPGME: No data` and apk counts the trigger as an error of its own.
[ -x /usr/bin/flatpak ] || exit 0
/usr/bin/flatpak remotes --system --columns=name >/dev/null
exit 0
