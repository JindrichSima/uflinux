# Startup animation

On supported displays Plymouth keeps the firmware logo when BGRT is available,
with a spinner and UFLinux logotype below it. Installed GRUB configurations
default to a hidden menu to preserve the firmware mode. Settings → Performance
can restore the five-second menu. Firmware resets, GPU driver changes, display
link training and compositor mode changes may still produce visible transitions.

The theme uses Plymouth's `two-step` module with `UseFirmwareBackground=true`,
which is the only Plymouth plugin that reads
`/sys/firmware/acpi/bgrt/{status,xoffset,yoffset,image}`. On machines without
BGRT — BIOS firmware, most ARM boards, virtual machines — `bgrt-fallback.png`
occupies exactly the same slot, so the simplified website leaf logo appears
where the firmware logo would have been and nothing shifts. The firmware
supplies its own logo. The leaf and logotype use pinned upstream artwork;
provenance is in
`config/artwork.lock.json` and `artwork-NOTICE`.

Packaging keeps the upstream bootloader splash unaltered as
`uflinux-splash-original.png`. `uflinux-boot-assets.py` (standard library only)
copies only its logotype box to `watermark.png`, converting the black background
into alpha without resampling. The old leaf in the splash is not used.
`rsvg-convert` renders the simplified website SVG into `bgrt-fallback.png` at its
native 220 × 220 size, retaining the white circle and black leaf. The spinner is
rasterized into 24 `throbber-NNNN.png` frames at a 15-degree step, which the
`two-step` module animates itself; `lock.png`, `entry.png` and `bullet.png`
cover the passphrase and filesystem-check dialogs. `rsvg-convert` is build-only.
The theme lives in `/usr/share/plymouth/themes/uflinux`; its packaged
configuration is `/etc/plymouth/plymouthd.conf`.

## Boot menu

GRUB on new images uses the Setup colours, leaf, Dark Ivy wallpaper and
Ubuntu Sans. The build freezes the variable fonts at weights 450 and 650 and
Ubuntu Sans Mono at 400, then converts printable ASCII to PF2. The menu
needs no access to the installed root filesystem. GRUB chooses a compact,
normal or large layout from the actual framebuffer dimensions and the
number of available entries. Both BIOS and UEFI can use the graphical menu.

When video setup fails, theme files are unavailable or the screen is
smaller than 640×480, GRUB offers the same choices on the console. The
console uses the terminal's own glyphs. Small or limited terminals retain
GRUB's standard text viewer. GRUB probes COM1 only when early platform
configuration sets `uflinux_serial=1`. Kernel serial logging and serial
logins work independently.

Live media shows the menu for 30 seconds. On installed systems the
[boot menu setting](settings.md#startup-menu) controls visibility.
The normal boot keeps the framebuffer for Plymouth or selects a 32-bit
VBE mode on BIOS without a graphics terminal. Debug and text modes
disable Plymouth.

## Boot lifecycle and fallback

`uflinux-initramfs-init` runs Alpine's own init with boot hooks. First it
prepares `/run` before the kernel options are read, starts the splash as soon as
the boot-driver module probes finish (right after `simpledrm`, so the animation
is up before root probing or the live image's APK unpacking), repeats that start
at both single-user checkpoints for slow device nodes, and calls
`plymouth update-root-fs` at each root handoff so the daemon survives
`switch_root`. If Alpine's init no longer has the expected structure, the
wrapper boots it unmodified and the OpenRC services take over.

`uflinux-splash` starts in OpenRC's sysinit runlevel after udev/hardware
discovery and `uflinux-splash-stop` releases the display before greetd starts.
Plymouth deactivates before greetd starts. The greeter or live installer signals
its first paint through a private writable marker. The helper then requests
a retained frame on quit. After 15 seconds without a signal it quits normally.
Live, installed and device images enable these services, which also cover the
case where the initramfs hooks were skipped. The existing Zstandard boot
artifacts are retained.

Alpine's early userspace uses mdev. Before the udev database exists,
the helper passes `plymouth.ignore-udev` and `plymouth.use-legacy-input`
directly to the daemon so it can open the available graphics device.
On x86_64 the live image includes i915 for early Intel graphics. The installed
system includes the detected GPU modules. If a native driver replaces simpledrm
and leaves only card1, the helper temporarily links card0 to the available
device during direct startup. After udev settles it checks the actual renderer
held by the daemon and restarts Plymouth if that device disappeared.
The renderer uses the local VT and DRM/framebuffer device. Serial output remains
available. Machines without a local VT or graphics device skip the splash. Add
`splash=no`, `nosplash`, or `plymouth.enable=0` to the kernel command line to disable
it and retain normal boot output. Renderer detection waits at most half a second after the splash request.

Daemon startup and client calls are bounded. Renderer failure continues boot and
records a short message; details are in `/run/uflinux-splash/daemon.log`. Runtime
state is private to root. Cleanup records the daemon's PID and process start
time at launch and waits for that process to exit before marking the handoff
complete, including when Plymouth was started in the initramfs.

## Validation

Fast tests run the production lifecycle with isolated fake devices/commands,
covering opt-out flags, serial-only boot, renderer failure, private runtime state,
idempotent start/stop and cleanup. They never open host DRM devices.

The x86_64 VM test requires a moving spinner during the original live and installed boots, temporarily stops greetd inside
the disposable live guest, starts the splash, and captures two QMP screenshots.
It requires moving frames, blue spinner pixels and the original white logo, then
checks daemon exit and restarts greetd. The installed 512 MiB acceptance test also
runs through the normal splash-to-greetd handoff. Other graphics hardware requires
separate validation; architecture support does not guarantee a usable local GPU.

QMP samples during actual boots record resolution, black frames and colour
counts in `*-frames.json`. Inspect the screenshots and verify transitions on
physical displays with a camera. Sampling can miss brief black frames.

### Isolated early boot checks, 15 December 2026

QEMU with SeaBIOS and OVMF, standard VGA and VirtIO graphics showed a moving
spinner with Alpine linux-virt 7.3.9. A separate minimal ext4 root exercised
the installed GRUB configuration, switch_root, renderer check and simulated
first-paint handoff. These tests do not cover the full installer, physical
firmware or the ThinkPad T430.

### Isolated early boot checks, 12 December 2026

A 512 MiB x86_64 QEMU guest with Alpine linux-virt 7.3.8, mkinitfs 3.15
and UFLinux assets produced animated 1280 × 800 frames with both VirtIO GPU
and standard VGA. The test deliberately omitted a root disk to exercise serial
recovery. Another boot simulated the first-paint marker and verified Plymouth
deactivation and exit. This leaves real greeter, physical display transitions,
and complete ISO and board boots for the release matrix.

## Historical results

Completed locally on 8 November 2026, against the 22 custom APKs of that build and
the Ironbar taskbar it shipped: 48 Python regression checks, ShellCheck,
actionlint, package availability checks for all seven targets, native UFLinux
package compilation, and fresh-root signature/ELF/library/headless desktop checks.
Existing unchanged ConnMan, Ironbar and Settings APKs were
reused and their original signatures verified before development signing.

Both x86_64 BIOS and UEFI runs passed animation capture, live and installed
handoff, XFS installation/reboot and unrelated-partition preservation. Settings,
flyout, GTK authorization, TLP and ACPI tests passed at 512 MiB with no swap or OOM.
These runs did not repeat hwsim network tests or validate physical GPU coverage.
The other six architecture images have not been rebuilt/boot-tested locally for
this change. No boot-speed or byte-identical rebuild claim is made.

Development ISO: `.cache/splash-final-out/images/x86_64/uflinux-0.1.0-x86_64.iso`
(987,758,592 bytes, 942 MiB).

SHA-256: `c7bee52757977e453d1610a283d7d07b7d84eaad517fcb269c5ac528aa485b4c`.

Reports, captured PPM frames and consoles are in
`.cache/splash-vm/x86_64/{native,uefi}/`; a PNG preview is
`.cache/splash-vm/x86_64/native/bootsplash.png`. Fresh-root reports are under
`.cache/splash-final-out/checks/x86_64/`. Build logs use `.cache/splash-final-*.log`.
