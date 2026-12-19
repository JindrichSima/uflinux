#!/bin/sh
# Run in a fresh Alpine 3.25 container. Only build outputs leave the container.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
arch=$(apk --print-arch)
apk add --no-cache build-base meson linux-headers openssl-dev openssl-libs-static zlib-dev zlib-static \
    zstd-dev zstd-static clang23 llvm23 lld23 compiler-rt cmocka-dev openssl lua5.5 lua5.5-lzlib curl
tmp=$(mktemp -d)
cd "$tmp"
# The version, our own revision and the Alpine series all come from the source lock: the
# recipe builds the same version this script publishes, and a toolchain built from a
# version the recipe does not name cannot be rebuilt by abuild. This runs in a container
# that mounts only repository/toolchain at /src, so the workflow has to mount the
# checkout's config directory at /config as well; SOURCES_LOCK names another copy.
lock=${SOURCES_LOCK:-$here/../../config/sources.lock.json}
if [ ! -f "$lock" ]; then
    echo "No source lock at $lock: mount the checkout's config directory or set SOURCES_LOCK." >&2
    exit 1
fi
# Reads one pinned value out of the source lock: lock_value apk-tools version.
lock_value() {
    python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))[sys.argv[2]][sys.argv[3]])' \
        "$lock" "$1" "$2"
}
pkgver=$(lock_value apk-tools version)
pkgrel=$(lock_value apk-tools revision)
series=$(lock_value alpine branch)
archive=apk-tools-v$pkgver.tar.gz
curl --retry 4 -fsSLo "$archive" "https://distfiles.alpinelinux.org/distfiles/$series/$archive"
cp "$here/repo-hash-sha1.patch" .
sha512sum -c "$here/SHA512SUMS"
tar xzf "$archive"
cd "apk-tools-v$pkgver"
patch -p1 < ../repo-hash-sha1.patch
chmod 755 "$tmp"
chown -R nobody .
su -s /bin/sh nobody -c "sh '$here/build.sh'"
DESTDIR="$PWD/stage" meson install --no-rebuild -C shared
mkdir -p root/sbin root/lib/apk/db root/lib/apk/exec root/etc/apk/keys root/etc/apk/protected_paths.d \
    root/var/cache/apk lib/usr/lib static/sbin /out
install -m755 stage/sbin/apk root/sbin/
install -m755 stage/usr/lib/libapk.so.3.0.0 lib/usr/lib/
strip root/sbin/apk lib/usr/lib/libapk.so.3.0.0
install -m755 standalone/src/apk static/sbin/apk.static
install -m755 standalone/src/apk "/out/apk.static-$arch"
version=$pkgver-r$pkgrel
make_package() {
    name=$1 dir=$2
    shift 2
    find "$dir" -exec touch -d "@$SOURCE_DATE_EPOCH" {} +
    standalone/src/apk mkpkg --compression zstd:9 --files "$dir" --info "name:$name" \
        --info "version:$version" --info "arch:$arch" --info origin:apk-tools \
        --info "description:UFLinux Alpine Package Keeper with Zstandard ($name)" \
        --info "url:https://gitlab.alpinelinux.org/alpine/apk-tools" --info license:GPL-2.0-only \
        --info "build-time:$SOURCE_DATE_EPOCH" --output "/out/$name-$version.$arch.apk" "$@"
}
make_package libapk lib --info 'depends:musl libcrypto3>=3.5 libssl3 zlib zstd-libs' \
    --info "provides:so:libapk.so.3.0.0=3.0.0 libapk2=$version"
make_package apk-tools root --info "depends:musl>=1.2.3_git20230424 libcrypto3>=3.5 libapk=$version ca-certificates-bundle" \
    --info "provides:cmd:apk=$version apk-tools3=$version uflinux-apk-zstd=$version" --info replaces:apk-tools3
make_package apk-tools-static static --info "provides:cmd:apk.static=$version"
