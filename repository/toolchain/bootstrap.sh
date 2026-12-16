#!/bin/sh
# Run as root on Alpine 3.25-based UFLinux, from a trusted copy of this script.
# Dependencies provided by the original image: apk, curl, openssl, sha256sum.
set -eu
[ "$(id -u)" = 0 ] || { echo "Run the verified bootstrap as root" >&2; exit 1; }
arch=$(apk --print-arch)
case "$arch" in x86_64|aarch64|ppc64le|riscv64) ;; *) exit 1;; esac
version=3.0.12-r100
base="https://github.com/UFlinux-project/uflinux/releases/download/apk-tools-$version"
repo=https://repo.uflinux.org/apk/v3.25/uflinux
key=uflinux-2026.ec384.pub
fingerprint=c0889f8c7cf1fcc23effb93bf58eba4673334ffa8bf238fb42f8f647d42718c5
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
get() {
    curl --proto '=https' --retry 3 -fsSL "$base/$1" -o "$1"
}
get "$key"
printf '%s  %s\n' "$fingerprint" "$key" | sha256sum -c -
get SHA256SUMS
get SHA256SUMS.sig
openssl dgst -sha384 -verify "$key" -signature SHA256SUMS.sig SHA256SUMS
get "apk.static-$arch"
awk -v file="apk.static-$arch" '$2==file {print; n++} END {exit n!=1}' SHA256SUMS >selected
sha256sum -c selected
chmod 700 "apk.static-$arch"
static="./apk.static-$arch"
mkdir keys
cp "$key" keys/
curl --proto '=https' --retry 3 -fsSL "$repo/$arch/Packages.adb" -o Packages.adb
"$static" --keys-dir "$tmp/keys" verify Packages.adb
# Resolve dependencies against Alpine with its existing keys. Use only the
# new EC key for the UFLinux feed. Check the transaction before changing trust.
for item in /etc/apk/keys/alpine-*.pub; do
    [ ! -f "$item" ] || cp "$item" keys/
done
printf '%s\n' "v3 $repo" https://cdn.alpinelinux.org/v3.25/main https://cdn.alpinelinux.org/v3.25/community >repositories
install_tools() {
    "$static" --no-cache --keys-dir "$tmp/keys" --repositories-file "$tmp/repositories" \
        add "$@" uflinux-apk-zstd apk-tools libapk
}
install_tools --simulate
install_tools
install -m644 "$key" "/etc/apk/keys/$key"
for old in uflinux.ec.pub uflinux3.ec384.pub uflinux-kernel.ec.pem.pub uflinux-webbrowser.ec384.pub; do
    path="/etc/apk/keys/$old"
    [ -f "$path" ] || continue
    case "$(sha256sum "$path" | cut -d' ' -f1)" in
        1c97e84817f9928d0aa973d6ab8da406f0e66dccaa3a720d232caa36db9cc12e|177cc07de9e57fa1a66faa57a21221e7099f6024564ff75ac2991553cb5799e8)
            rm "$path" ;;
    esac
done
grep -qxF "v3 $repo" /etc/apk/repositories || printf '\nv3 %s\n' "$repo" >> /etc/apk/repositories
/sbin/apk verify Packages.adb
/sbin/apk --no-cache update
/sbin/apk --no-cache upgrade
