#!/bin/sh
set -eu
build=${1:?A private build directory is required}
mkdir -p "$build"
source_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
for driver in keyboard pointer; do
    printf '#!/bin/sh\nexec python3 "%s/compositor_control.py" %s "$@"\n' "$source_dir" "$driver" >"$build/$driver-driver"
    chmod 755 "$build/$driver-driver"
done
