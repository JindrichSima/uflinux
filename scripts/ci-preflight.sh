#!/usr/bin/env bash
set -euo pipefail
arch=${1:?architecture required}
packages=(qemu-user-binfmt binfmt-support)
if [[ ${2:-} == device ]]; then
    packages+=(dosfstools mtools e2fsprogs f2fs-tools xfsprogs zstd)
    if [[ $arch == x86_64 ]]; then packages+=(grub-pc-bin); fi
fi
sudo python3 scripts/apt-install.py "${packages[@]}"
python3 scripts/preflight.py --arch "$arch"
