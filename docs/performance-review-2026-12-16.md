# UFlinux performance review · 16 December 2026

**Start with the live package set.** Standard boots into a small Cage installer, yet Alpine first installs the full desktop into RAM. For installed systems, measure device discovery and renderer startup separately. For everyday responsiveness, eliminate redundant GTK work and keep unrelated probes out of the desktop process.

I reviewed the working tree at `01186f2`, including local edits to session startup and home seeding. The recipes specify UFlinux r75, Settings r58 and Pila r8. I generated all four live package lists and the GRUB variants, inspected Alpine service scripts, measured isolated package installs and verified the 44 checksums in the saved VM results. All 78 targeted tests passed across boot, build inputs, compositor, live session and idle accounting. No current ISO was present in the workspace. The guest figures below describe an earlier build. No boot, package or desktop defaults changed.

## What to do first

| Priority | Change to test | Expected effect | Main trade-off |
| --- | --- | --- | --- |
| 1 | Give the live installer its own package set | Less RAM, fewer files and earlier welcome screen | Try UFlinux has to load the remaining packages |
| 2 | Offer a shorter unattended live menu | 30 → 5 seconds removes 25 seconds of waiting if nobody touches GRUB | Less time to find Debug or the text installer |
| 3 | Skip duplicate Start resets and limit Settings probes to their consumers | Less work during interactions, especially on slower CPUs and NVIDIA machines | Verify immediate reopen, accessibility and fresh device state |
| 4 | Measure overlapping driver discovery and the software GPU fallback | Potentially faster installed boot and login | Hardware coverage and recovery matter more than small VM gains |
| 5 | Reduce memory retained after use and test swap under load | More headroom on small systems | Rebuilding UI or compressing pages can hurt latency |

## Live boot and image size

[The live package list](../profiles/genapkovl-uflinux.sh) requests `uflinux`, `uflinux-live`, the browser and 104 firmware packages on **each** architecture. Both UFlinux packages pull in [the desktop metapackage](../aports/uflinux/APKBUILD). [The session](../aports/uflinux/uflinux-live-session) already waits for Try UFlinux to launch Pila. That saves running processes while installing, but leaves the cost of extracting their files. The [live root](../profiles/mkimg.uflinux.sh) can grow to 75% of memory. The [VM harness](../scripts/vm_control.py) now allocates 8 GiB for live tests and 512 MiB for installed tests.

### Measured extraction cost

I installed verified local Alpine packages into a fresh tmpfs directory four times per case. Each row includes musl. Time is the median for the entire local APK transaction. Space is allocated filesystem blocks reported by `du -sk`, including APK's database. Entries include directories and symlinks.

| Installed set | Median seconds | Allocated MiB | Entries |
| --- | ---: | ---: | ---: |
| musl | 0.006 | 0.7 | 17 |
| musl + Papirus | 1.037 | 275.2 | 115,943 |
| musl + rclone | 0.276 | 115.2 | 23 |
| musl + both | 1.301 | 389.7 | 115,948 |

Papirus and rclone together added **389.1 MiB** of allocated blocks over the control. Their installed sizes in the APK index sum to just 229.4 MiB. Small files occupy whole pages on this tmpfs. The measurement excludes additional kernel memory for filesystem metadata. It also excludes package scripts, media reads and the rest of the distribution. These timings cannot be subtracted from a UFlinux boot.

Repeating the four cases with the command below reproduced the block and entry counts exactly. The combined install took 1.296 seconds at the median. As a separate check, I packed the first combined root with `mksquashfs -comp zstd`. It occupied 64.7 MiB, and four in-memory BusyBox SHA-256 passes took a median of 0.195 seconds each. This measures only the verification step on a small image. It excludes media latency, mounting and reading the desktop.

The x86_64 indexes cached in `.cache/build/x86_64/apk` gave these direct package totals. I matched the [firmware list](../config/firmware-packages.txt) against the APKINDEX package names and summed the S and I fields. All 104 matched, version 20261124-r0.

| Package group | APK MiB | Installed payload MiB |
| --- | ---: | ---: |
| All selected firmware | 633.7 | 633.4 |
| Intel, NVIDIA, Mellanox and Marvell firmware, included above | 415.7 | 415.7 |
| Papirus | 37.1 | 114.9 |
| rclone | 38.0 | 114.5 |
| Noto CJK | 71.6 | 88.8 |
| Ubuntu Nerd and Ubuntu Mono Nerd | 38.7 | 69.5 |

On an installed disk these are primarily storage costs. Removing an unused font or executable does not free its full size in resident process memory.

### Implementation sequence

1. **Separate media contents, live packages and target packages.** Keep the complete signed repository on the ISO. Split the dependency on `uflinux-desktop-meta` out of the live installer path and omit `uflinux` and the browser from the initial live world. Keep Cage, greetd, the installer, its network and storage tools, graphics drivers, fonts, translations, boot tools and service dependencies. Check every runlevel link against the reduced root. The [installer package](../aports/uflinux-install/APKBUILD) already declares its own dependencies.
2. **Load the full desktop when requested.** Before the existing Cage-to-Pila handoff, install the remaining packages from verified offline media with progress, space checks and a retry path. Keep direct offline installation independent of that step. Test the fallback when the graphical installer fails, the text installer, OEM setup and reopening the installer from Pila. Measure the extra Try delay explicitly.
3. **Use Adwaita during installation.** The ppc64le packaging already switches away from Papirus. Apply equivalent settings to the installer session on other architectures and restore the chosen desktop theme for Try. Keep multilingual coverage. For a permanently smaller desktop profile, rclone is also required by the Files APK in the sibling apps repository, so changing only the OS metapackage would leave it installed.
4. **Start firmware specialization with the VM image.** [The builder](../scripts/builder.py) appends the generic list even to the virt kernel profile. Test a VM-specific list, with an explicit option for passed-through hardware. Keep broad support on generic PC media. [The installer](../aports/uflinux-install/uflinux-install) copies firmware from the live world and falls back to the full metapackage if that list is empty. Give the target a separate manifest before shrinking the live selection. The builder also strips device firmware from the modloop. Verify early graphics, Wi-Fi, Bluetooth, audio, suspend and hotplug.
5. **Compare the existing compressed-root candidate.** [The build flag](compression.md) `UFLINUX_COMPRESSED_LIVE=1` adds a Zstandard SquashFS desktop alongside the offline APKs. [Early init](../aports/uflinux/uflinux-initramfs-splash) hashes the entire image before mounting it, so cold USB reads still matter. The earlier 1,587.7 MiB ISO had only 460.3 MiB below the builder's 2 GiB limit. Check the current artifact size first. A smaller installer-only lower layer is worth testing if duplicating the full desktop exceeds the limit. Require an overlay root on success and a signed APK fallback on corrupt media. Preserve verification.

### Boot menu

I rendered [the GRUB configuration](../aports/uflinux/uflinux-boot-menu). Live always shows a 30-second menu. A shorter live profile would require updating the 30-second check in [builder.py](../scripts/builder.py), [the menu test](../tests/test_device_pc_profile.py) and [documentation](bootsplash.md). Keep keyboard selection and a longer accessible option. Normal fresh installations already hide the menu and have zero countdown. Explicitly visible menus use five seconds, including the driver's menu when selected by the installer. Do not count the live saving toward installed boot.

## Installed system

### What the saved guests show

Local records under `out/pila-validation/x86_64/vm-recheck/kvm/{bios,uefi}` describe ISO commit `1003f9a`, UFlinux r62, desktop r46 and Pila r2. Each used two vCPUs, one 1280 × 800 llvmpipe display and 512 MiB installed RAM. Each firmware has one run. The old live tests used 4 GiB. Keep the two firmware modes separate.

| Measurement | BIOS | UEFI |
| --- | ---: | ---: |
| Launch through installed handoff checks | 4.91 s | 4.79 s |
| Automated graphical login to panel observation | 1.47 s | 1.46 s |
| Whole-system memory cost, initial → warmed | 195.3 → 219.3 MiB | 174.6 → 219.4 MiB |
| Graphical account PSS, initial → warmed | 57.5 → 94.4 MiB | 46.1 → 94.7 MiB |
| Pila anonymous PSS | 7.3 → 23.6 MiB | 7.3 → 23.4 MiB |
| Desktop and supervisor anonymous PSS | 6.8 → 16.0 MiB | 6.3 → 15.3 MiB |
| Physical memory used by zram | 43.8 → 26.3 MiB | 35.0 → 29.8 MiB |

Whole-system cost is MemTotal minus MemAvailable. Proportional set size (PSS) divides shared pages among processes. These figures overlap. The warmed run follows menu exercises and full Settings use, including portal activation. In both runs Pila and the desktop together gained about **25 MiB of anonymous PSS**, while zram use fell. Pages returning from swap, renderer caches and reusable widgets can all contribute. This comparison alone cannot establish a leak.

### Installed boot and login experiments

- **Trace driver discovery before changing dependencies.** All three profiles enable `udev-trigger`, `udev-settle` and `hwdrivers`. In Alpine 3.25's OpenRC 0.64.3-r1, `hwdrivers` scans device aliases twice and runs modprobe. The udev-init-scripts 35-r1 trigger also sends add events, which eudev 3.2.15-r0 handles through its kmod rule. These paths can overlap. On disposable VM boots, compare the default with the `hwdrivers` service's `noautodetect` path while keeping udev coldplug and settle. Trace module loads and readiness of storage, DRM and input. Only pursue a narrower wait if it delays the greeter. [Splash startup](../aports/uflinux/uflinux-splash.initd) needs hwdrivers and follows settle. Removing its ordering line alone leaves the sysinit barrier in place.
- **Measure software rendering separately.** [The compositor wrapper](../aports/uflinux/uflinux-compositor) can start Pila, reject a software GLES result, probe Vulkan for Zink and launch Pila again for software rendering. Record attempts, renderer names, elapsed time and peak memory. On confirmed software-only VMs, test reusing a working software context when hardware Zink is unavailable. Also compare Cage/ReGreet with Pixman and GTK Cairo, as used by the live installer on software displays. Keep 3D-enabled virtio, native GPU, multi-GPU and user overrides working. A four-second probe timeout is an upper bound.
- **Defer first-login sample copies.** [The login script](../aports/uflinux/uflinux-session) runs [seed-home](../settings/daemon/src/ctl.rs) before starting the session bus. The five media files total 10.69 MiB. Keep shortcuts and templates early, then copy media after the first panel paint. Preserve localized XDG paths, exclusive creation and retry markers. Measure first login separately from subsequent logins.
- **Separate first-boot disk work.** [The zram service](../aports/uflinux/uflinux-zram.initd) already starts disk swap creation in the background on eligible systems above 4 GiB. F2FS can still incur a 2–8 GiB zero fill. Check I/O contention on first boot and test lower I/O priority if needed. This cannot explain the 512 MiB results.

## Everyday responsiveness and memory

1. **Avoid redundant Start work.** In [App::toggle and defer_close](../settings/desktop/src/app.rs), closing Start calls `menu.hide()` and then schedules another hide. Opening quick controls also schedules a hide even when Start is already hidden. [Menu::hide](../settings/start-menu/src/menu.rs) resets search, rebuilds rows, measures and allocates the hidden layout and reports status. Skip duplicate resets, guard deferred work against a newer presentation and prepare the hidden layout only when its inputs change. Keep the catalog available for taskbar icons. Test rapid Super presses, typing, Escape and switching panels.
2. **Make status reads cheap.** The first [GetState](../settings/daemon/src/session.rs) calls `start_details()`, triggering capture, remote desktop, printing, NVIDIA and boot queries. Even [the screenshot preference reader](../settings/screencapture/src/prefs.rs) takes this path. Add a cached read for narrow clients and use the existing page refresh mechanism for expensive probes. On NVIDIA systems [query](../settings/daemon/src/nvidia.rs) reads the entire installed APK database synchronously before its first await on the desktop event loop. Move PCI and file reads to a worker and stream the matching stanza. Preserve full-status compatibility and explicit refresh.
3. **Measure hidden panels.** [Quick controls](../settings/shared/desktop_quick.rs) retain one window per opened panel. [Snapshot delivery](../settings/shared/app.rs) clones the state and visits registered bindings even when panels are hidden. Count callback work during Wi-Fi changes and audio updates. Refresh hidden content upon reopening while keeping taskbar indicators and authentication live. If memory pressure warrants eviction, release the least recently used hidden panel and its bindings together. Compare first and warm opens. The GNU-only allocator trim in the desktop is a no-op on musl.
4. **Bound preview peaks.** A 3840 × 2160 four-byte source needs 31.6 MiB before scaling to a small thumbnail. Test the existing [UFLINUX_PREVIEW_LOW_MEMORY=1](../settings/shared/wayland_capture.rs) option on constrained high-resolution machines. It rejects preview sources above 16 MiB, so check the fallback card. It does not affect a 1280 × 800 source. Keep full screenshot capture intact.
5. **Tune swap with a workload.** The older idle windows recorded 0.025% of one core for Pila and 0.008% for the desktop group. The first 120-second windows also saw 14,596 and 23,401 background reclaim scans, versus zero in the warmed windows. Investigate login bursts and reclaim before chasing idle timers. Compare LZ4 and Zstandard under the same browser, file-copy and window-drag workload. Record swap-ins, direct reclaim, major faults, p99 frame intervals and completion time. On eligible larger machines compare disk-backed swap with and without zswap. Keep the current policy on an inconclusive result.

## How to verify a change

[The VM tests](../scripts/vm-test.py) start their timer after ISO preparation. Installed handoff includes serial login, package and filesystem checks, doas and splash checks. Graphical login includes a scripted click and a process check polling at one-second intervals. Live installer readiness is observed after serial login and splash handoff. These are useful acceptance checks with limited timing precision.

- Record separate timestamps for GRUB selection, live APK start/end, OpenRC phases, greeter or installer paint, password submission, panel paint and first working Start interaction. Put monotonic timestamps at the existing paint callbacks in test builds. Keep guest and host clocks separate. Use QMP frames for independent visual checks.
- Alternate at least three fresh control/candidate pairs per firmware and renderer. Keep the kernel, vCPU count, storage, output and workload fixed. Separate cold media from warm cache, and new accounts from returning ones. Report medians and spread.
- For live images try 8, 4 and 2 GiB. Capture root and upper-layer blocks and inodes, MemAvailable, Shmem and slab at welcome, after Try and during offline installation. Verify XFS and F2FS install/reboot, missing or corrupt compressed media and the package inventory. Test the other architectures before changing the generic ISO.
- For installed systems repeat [idle collection](../tests/session-idle-baseline.py) before use, after one panel, after 100 cycles and after Settings. Its final display query calls `settingsctl status`, which can start details after the snapshot. Isolate that probe before attributing the next sample to the UI. Compare like-for-like runs with [session-idle-summary.py](../scripts/session-idle-summary.py). Use [the frame probe](../tests/desktop-frame-probe.py) and the [existing latency budgets](desktop-smoothness-plan.md) to catch slower first opens and frame regressions.

### Package experiment details

The host was an x86_64 Ryzen 7 9800X3D with 4 KiB pages. The disposable Alpine 3.25.1 container used stock apk-tools 3.0.12-r0, musl 1.2.6-r7, papirus-icon-theme 20250201-r0 and rclone 1.76.0-r0. UFlinux ships a custom APK client. The following reproduces the isolated comparison with the versions available in the Alpine image's repositories. It writes only inside the disposable container.

```sh
podman run --rm -i --tmpfs /sample:rw,size=1g alpine:3.25 sh -eu <<'SH'
apk add --no-cache python3
cd /sample
apk fetch --no-cache --recursive papirus-icon-theme rclone
apk verify *.apk
python3 - <<'PY'
from pathlib import Path
import shutil, statistics, subprocess, time

root = Path('/sample/root')
packages = sorted(Path.cwd().glob('*.apk'))
for icons, cloud in [(False, False), (True, False), (False, True), (True, True)]:
    selected = [p for p in packages if (icons or not p.name.startswith('papirus-'))
                and (cloud or not p.name.startswith('rclone-'))]
    times = []
    for trial in range(4):
        root.mkdir()
        start = time.perf_counter()
        subprocess.run(['apk', '--root', root, '--keys-dir', '/etc/apk/keys',
                        '--initdb', '--no-network', '--no-scripts', '--force-non-repository',
                        '--repositories-file', '/dev/null', 'add', *selected],
                       stdout=subprocess.DEVNULL, check=True)
        times.append(time.perf_counter() - start)
        if trial == 3:
            kib = int(subprocess.check_output(['du', '-sk', root]).split()[0])
            print(icons, cloud, statistics.median(times), kib / 1024,
                  sum(1 for _ in root.rglob('*')), flush=True)
        shutil.rmtree(root)
PY
SH
```

## Follow-up measurements on 16 December

The live world continues to request the desktop and browser explicitly. The
live installer package declares its own dependencies. No image variant, boot
menu, desktop handoff, firmware selection or installed world changed.

### Coldplug and graphics

On x86_64 KVM with QEMU 11.1.3, two host vCPUs, 768 MiB RAM and Alpine 3.25.1
linux-virt 7.3.9-0, seven alternating pairs of disposable boots compared the
stock hwdrivers start function with its noautodetect branch. All 14 boots
exposed vda, eth0, input events, card0 and renderD128 after udev coldplug.
The default runs gained no modules or devices from the extra two passes. The
median interval between coldplug and hwdrivers snapshots was 20 ms with the
scan and 10 ms without, including snapshot overhead at 10 ms clock resolution.

Two noautodetect runs hit the 10-second settle limit *before* entering
hwdrivers. One lacked the DRM by-path link and the mousedev module. These
observations do not establish causality. Keep coldplug, settlement and the
Plymouth dependencies unchanged. Test USB storage, physical GPUs, early input
and the ThinkPad T430 before reconsidering this on generic images.

To reproduce, assemble a disposable initramfs from alpine-base, eudev,
eudev-openrc, kmod and linux-virt with tests/driver-discovery.sh as executable
/init. Include module indexes. Direct-boot the matching kernel with console=ttyS0,
virtio-blk, virtio-keyboard, virtio-net and virtio-gpu. Alternate the default
command line with noautodetect, recording serial output. The probe isolates
the coldplug sequence and does not measure a complete UFlinux ISO boot.

The compositor tests exercise successful GLES, rejected GLES followed by
Vulkan probing and Zink, and final software fallback. Retrying is limited to
status 75 before the ready marker. Session failures and explicit overrides
stay independent. The tests simulate driver outcomes and do not establish a
hardware speedup. The production renderer order remains unchanged.
