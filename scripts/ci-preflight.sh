#!/bin/sh
set -eu
arch=${1:?architecture required}
stage=${2:-}
set -- qemu-user-binfmt binfmt-support
if [ "$stage" = device ]; then
    set -- "$@" dosfstools mtools e2fsprogs lvm2 thin-provisioning-tools xfsprogs zstd
    if [ "$arch" = x86_64 ]; then set -- "$@" grub-pc-bin; fi
fi
sudo python3 scripts/apt-install.py "$@"
python3 scripts/preflight.py --arch "$arch"
