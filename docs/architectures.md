# Architecture and boot coverage

| Alpine architecture | Package build | Required VM boot tests |
| --- | --- | --- |
| x86_64 | native (q35 machine) | BIOS and UEFI |
| aarch64 | native ARM64 runner | UEFI, serial installer and installed XFS reboot |
| ppc64le | qemu-ppc64le | PowerPC firmware, serial installer and installed XFS reboot |
| riscv64 | qemu-riscv64 | UEFI, serial installer, F2FS installation and reboot |

Pull requests and main pushes exercise x86_64. Version tags and manual
full-matrix runs exercise all four architectures. RISC-V also checks the GRUB menu before starting the installer.

Each installed test boots the machine the installer left and requires the boot
runlevel to finish: the splash has to hand over to the greeter, and the root has
to be mounted as the filesystem the installer wrote. That filesystem is XFS
except on riscv64, whose Alpine `linux-lts` kernel has no XFS at all, so the
installer writes F2FS there and the test asks the installer which one to format.

## Device image targets

| Board id | Package build | Boot firmware | Status |
| --- | --- | --- | --- |
| `pc-f2fs` | native x86_64 runner | BIOS and UEFI GRUB | supported |
| `pc-xfs` | native x86_64 runners | BIOS and UEFI GRUB | supported |
| `qcs6490` | native ARM64 runner | board UEFI plus GRUB | experimental |
| `rpi` | native ARM64 runner | VideoCore firmware with `config.txt` | supported |
| `spacemit-k1` | qemu-riscv64 | U-Boot distro boot with `extlinux` | experimental |
| `vm` | native x86_64 and ARM64 runners | UEFI with GRUB | supported |

Device images are built on tags and on full-matrix manual runs with device
images enabled. QEMU checks the x86_64 and aarch64 VM images in UEFI and both
x86_64 PC images in BIOS and UEFI. See [device images](device-images.md).

Publication requires the build and ISO boot reports listed above. Device-image
results are supplementary. The ISO test harnesses look up their QEMU firmware
explicitly and fail if it is missing.

UEFI tests use Secure Boot disabled. These images do not provide enrolled UEFI
Secure Boot signatures; APK and modloop signatures are separate mechanisms.

The x86_64 UEFI test uses the OVMF firmware from the runner's current Ubuntu
packages.

An architecture name does not guarantee an ISO can boot every board using that
CPU. Generic ARM ISOs require appropriate firmware and do not replace Alpine's
board-specific Raspberry Pi tarballs. Mainframes commonly lack a local display;
UFLinux provides a serial console, while the desktop can be tested with a headless
Wayland backend. No remote-desktop service is enabled by default.

Every target runs the Settings workspace unit tests during compilation
(`cargo test --workspace --frozen`). Verification checks a headless labwc compositor, foreign-toplevel
protocol availability, terminal mapping, minimizing/focusing, panel survival,
screenshot creation, and memory reporting. Missing physical battery/network/audio
hardware is not represented as physical-device testing. The VM tests exercise real
OpenRC boot, networking for package access, installer validation, XFS mounting,
user/password setup, preservation of an unrelated partition, and installed boot.

The graphical stack uses packaged Mesa and Alpine kernels/firmware. Physical GPU,
Wi-Fi, suspend, multiple displays, Bluetooth, and proprietary drivers require
separate hardware testing. Bluetooth (BlueZ) and ConnMan's WireGuard VPN
service ship in the desktop meta but have only fixture-level verification.

Local checks:

```sh
python3 scripts/check.py
shellcheck -S warning scripts/*.sh profiles/*.sh tests/*.sh
actionlint -config-file .github/actionlint.yaml .github/workflows/build.yml
python3 scripts/vm-test.py --arch x86_64 --mode bios \
  --iso out/images/x86_64/uflinux-0.1.0-x86_64.iso
```

The actionlint config recognizes the documented Ubuntu 26.04 labels because its
built-in runner list can lag GitHub's runner releases. It does not provision
self-hosted runners; the workflow continues to request GitHub-hosted runners.
