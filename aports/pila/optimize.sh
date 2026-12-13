#!/bin/sh
# Use the distribution's pinned LLVM tools and replayable per-origin profile archive.
set -eu
target=$1
work=$2
profiles=${UFLINUX_APORT_PROFILES:?}
export PATH="$UFLINUX_APORT_BOLT_DIR:/usr/lib/llvm23/bin:$PATH"
test "$(rustc -vV | sed -n 's/^host: //p')" = "$target"
test -z "${CARGO_ENCODED_RUSTFLAGS:-}"
flags="$RUSTFLAGS -Csymbol-mangling-version=v0 -Clink-arg=-Wl,--emit-relocs,-z,nopack-relative-relocs"
case "$target" in
    x86_64-*) ;;
    aarch64-*) flags="$flags -Clink-arg=-Wl,-fini,0" ;;
    *) exit 2 ;;
esac
bolt() {
    case "$target" in
        aarch64-*) set -- --drop-cortex-a53-843419-veneers "$@" ;;
    esac
    llvm-bolt "$@"
}
compile() {
    RUSTFLAGS="$flags $1" cargo auditable build --frozen --release --target "$target" --bin pila
}
train() {
    timeout -k 10 150 dbus-run-session -- python3 "$work/pgo-train.py" "$1"
}
mkdir -p "$profiles" "$work/raw"
exe=${CARGO_TARGET_DIR:-target}/$target/release/pila
if [ "${UFLINUX_APORT_PROFILE_REPLAY:-0}" != 1 ]; then
    compile "-Cprofile-generate=$work/raw"
    train "$exe"
    llvm-profdata merge -o "$profiles/pila.profdata" "$work"/raw/*.profraw
fi
test -s "$profiles/pila.profdata"
compile "-Cprofile-use=$profiles/pila.profdata"
if [ "${UFLINUX_APORT_PROFILE_REPLAY:-0}" != 1 ]; then
    bolt "$exe" --instrument --no-huge-pages -o "$work/instrumented" \
        --instrumentation-file="$work/raw/pila.fdata" --instrumentation-file-append-pid \
        --instrumentation-binpath="$work/instrumented"
    train "$work/instrumented"
    merge-fdata "$work"/raw/pila.fdata.* > "$profiles/pila.fdata"
fi
test -s "$profiles/pila.fdata"
bolt "$exe" --data="$profiles/pila.fdata" -o "$work/pila" --no-huge-pages \
    --reorder-blocks=ext-tsp --reorder-functions=cdsort --update-debug-sections --dyno-stats
readelf -SW "$work/pila" | grep -q '\.dep-v0'
train "$work/pila"
