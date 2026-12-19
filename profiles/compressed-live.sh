#!/bin/sh
# Keep the signed, complete offline repository on the ISO.
set -eu
media=$1
initrd=$2
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/root"
tar -xOzf "$media"/*.apkovl.tar.gz etc/apk/world > "$work/world"
# Leave live-only changes and accounts to the normal Alpine boot transaction.
grep -v '^uflinux-live$' "$work/world" > "$work/base"
xargs apk --root "$work/root" --keys-dir "${APKROOT:?}/etc/apk/keys" --initdb --no-network \
    --repositories-file /dev/null --repository "$media/apks/${ARCH:?}/Packages.adb" add < "$work/base"
rm -f "$work/root/etc/machine-id" "$work/root/var/lib/dbus/machine-id"
mksquashfs "$work/root" "$media/desktop.squashfs" -noappend -comp zstd -Xcompression-level 9 -b 256K -no-progress
sum=$(sha256sum "$media/desktop.squashfs")
printf '%s\n' "${sum%% *}" > "$work/desktop.sha256"
# Linux unpacks concatenated initramfs archives. Keep the digest inside the
# boot artifact so substituting a desktop on another attached drive fails.
(cd "$work"; echo desktop.sha256 | cpio -o -H newc > digest.cpio)
zstd -q -c "$work/digest.cpio" >> "$initrd"
