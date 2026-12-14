# Pila on UFlinux

UFlinux ships [Pila 0.15.0](https://github.com/igalmarino/pila/tree/v0.15.0).
The local session uses DRM/KMS, RDP uses a private headless display sized and
paced for the client, and Moonlight supplies a parent Wayland socket for the
nested backend. The greeter still runs in Cage. The desktop supervises its
services using the PID of the session compositor.

Pila schedules rendering late in the refresh cycle and can scan out eligible
fullscreen buffers directly. Tearing, animations, shadows, blur, rounded corners
and the overview hot corner default to off. Alt+Tab thumbnails follow the
Window previews preference. Software GL sessions default to GTK Cairo.
Pila supplies ScreenCast, Screenshot and GlobalShortcuts portals. UFlinux
provides the remaining desktop portals.

Pila 0.15 uses SDR. Settings disables HDR and rejects HDR requests. VRR depends
on the output advertising adaptive sync. Touchscreen and drawing tablet support
are missing in this version. Use a keyboard and mouse for installation and login.
For RDP, log out to end the session. Pila rejects virtual keyboard input
while locked, so the RDP desktop disables Lock and warns on Super+L.
Local and nested sessions retain the normal lock screen.

## Adaptive VBlank scheduling

On local fixed-refresh displays, `render-late = true` uses the UFlinux
adaptation of [Gamescope's VBlank scheduler](https://github.com/ValveSoftware/gamescope/blob/3b7dddb3841989c48c5a47f3c9675e46ceb9754c/src/vblankmanager.cpp).
Pila learns how early to start each frame from the time between the scheduled
wake and the later of KMS submission and GPU fence completion. This includes
time lost when the event loop wakes late. Direct scanout measures submission
alone and preserves the estimate for when compositing resumes.

Each output starts with a 3 ms estimate. A sample more than 0.825 ms above
the estimate replaces it immediately. Otherwise the new sample contributes
2%. Composited samples have a 2.4 ms floor. Pila adds a 1.65 ms safety margin
and allows for the busiest other output with a redraw pending. A mode change
resets the estimates. This replaces two 128-frame histories and their scans
with fixed-size state per output. It reuses the event loop's one-shot timer
and adds no periodic wake-ups.

If there is too little time left, Pila draws immediately. A held frame that
misses its refresh disables holding on that output for two seconds. Locks,
animations, newly opened or resized windows, missing GPU timing and stale
VBlank timestamps retain Pila's early drawing safeguards. VRR and tearing
bypass fixed-refresh scheduling. Headless and nested sessions are unchanged.
Set `render-late = false` in your personal configuration for immediate drawing.

### Defaults worth testing

These are candidates for specific hardware profiles. The shipped settings
are unchanged.

* **Low-power or software rendering** — Turn off **Window previews** in
  Settings. This also sets `switcher-previews = false`, avoiding live Alt+Tab
  thumbnail rendering and frame callbacks to otherwise hidden windows.
* **High-refresh panels** — If the preferred mode is 60 Hz and the native
  resolution supports 120 Hz, try 120 Hz in Displays on mains power. Check
  missed refreshes and power use before saving that mode as a default.
  At 120 Hz the compositor has 8.33 ms per frame, half the 60 Hz budget.
* **VRR displays** — Try **Variable refresh rate** per monitor for
  variable-rate fullscreen workloads. Check desktop flicker at low frame
  rates and transitions out of fullscreen before making it the default
  for that display.

## Local GPU selection

Pila 0.15 renders with OpenGL ES. On local DRM sessions UFlinux first checks
for a hardware Vulkan device with graphics queues, DMA-BUF sharing and DRM
modifiers. Mesa Zink translates Pila's GLES calls to Vulkan. Check the renderer
in Displays for `zink Vulkan` and the GPU name. Applications keep their own
driver selection.

If the probe fails, UFlinux uses direct GLES. If the Zink context is software
rendered or DRM setup fails, the launcher retries once with direct GLES before
starting the desktop. An established session is never restarted by this logic.
Set `UFLINUX_PILA_RENDERER=gles` in the login environment to skip the probe.
Explicit Mesa driver choices take priority. RDP and Moonlight keep their
headless and nested renderer selection.

## Upgrade and configuration

The compositor reads these files in order. Later entries win.

1. `/etc/xdg/pila/uflinux.toml` contains the distribution defaults.
2. `~/.config/pila/uflinux-migrated.toml` contains the one-time import.
3. `uflinux-theme.toml` and `uflinux-preferences.toml` in the same directory
   follow the GTK theme and Settings.
4. `uflinux-tiling.toml` stores the layouts, flyout preferences and window gaps.
5. `~/.config/pila/config.toml` holds personal settings and normal Pila includes.

The paths follow XDG configuration and state directories. The first login
reads `~/.config/labwc/rc.xml` and `environment` without executing either or
changing the originals. The package upgrade saves system XKB assignments in
`/etc/uflinux-keyboard` before retiring the old environment. The importer
quotes arguments to Execute individually. It supports single actions including
launch, close, minimize, maximize, snap, workspace changes and supported output
moves. It translates app ID and title rules for decorations, placement, size,
workspace, output and initial window state. Existing personal bindings win.
Pila replaces a rule array as a whole, so a personal rule list takes precedence.

Check `~/.local/state/uflinux/pila-migration.txt` for imported and skipped
entries, including ambiguous matches and unsupported actions. The desktop
notifies you of skipped entries. To retry, back up and move the generated
migration file out of the directory, then log in again. If validation fails
the session starts with distribution defaults and leaves personal files intact.

## Window tiling

Pila handles the [tiling flyout](settings.md#window-tiling) inside its move
grab and opens the same chooser for the `show-snap-layouts` action. It uses
the current output's usable area and the native snap preview and restore
paths. The compositor caches the layout graphics while the chooser is open.
Settings only writes configuration. No drag events cross the session bus.

The editor and compositor share layout validation and split calculations.
When changing `settings/core/src/tiling.rs`, copy it to the distribution
and private apps build-tools Pila recipes and refresh both SHA-512 entries.
`scripts/check.py` checks the distribution copy against Settings. Custom
placements expose `custom_tile` in the window IPC data as left, top, right
and bottom coordinates in units of 1/12000 of the work area.

The x86_64 desktop smoke test exercises keyboard and pointer placement,
live configuration reload, cancellation and restore. Set
`UFLINUX_TEST_TILING_MEMORY=1` for 100 extra open and close cycles with
memory and file descriptor checks. `UFLINUX_TEST_TILING_HOTPLUG=1` adds
a portrait display, removes it during selection, then checks that restoring
the tiled window keeps it on the remaining display.

## Packaging and patch scope

The recipe pins the upstream commit and vendored Cargo archive by SHA-512.
The native x86_64 and aarch64 builds use optimization level 3, fat LTO, one
codegen unit, LLVM instrumentation PGO and BOLT. The build replays the
two-output workload on the final executable and retains both profiles in
`clang-aport-profiles.tar.gz`. The emulated ppc64le and riscv64 builds
use level 3 and ThinLTO. Settings and apps can build a private Pila package
before the signed index exists. Keep the Pila patches, helper and source
pins in the apps build-tools recipe synchronized with the distribution.

Pila already supplies decorations, window switching, Xwayland, capture,
workspace management and output configuration. The distribution patches add
release-triggered actions, directional output moves, the preview switch,
case-insensitive matching, layered preferences, renderer reporting, headless
virtual pointer support, focus on remapped layer surfaces and bounded remote
display resizing. Settings owns
confirmed layouts and rollback. The RDS session excludes Pila's test socket.

## Measuring frame delivery

Install `build-base`, `wayland-dev`, `wayland-protocols`, `pkgconf` and
`python3`. Use the same computer, driver, scale, fixed refresh, power profile
and background workload for all runs. Disable VRR during this test. Keep the
probe window fully visible. Run in each of the previous labwc session, the
ordinary release Pila build and the optimized build, choosing the matching
variant. Use `--pid` for sessions without `UFLINUX_COMPOSITOR_PID`.

```sh
variant=optimized  # labwc, pila or optimized
for run in 1 2 3; do
    python3 scripts/compositor-performance.py record "$variant" \
        --hz 60 --setup "GPU and driver, DP-1 1920x1080 1x" > "$variant-$run.json"
done
python3 scripts/compositor-performance.py compare {labwc,pila,optimized}-[123].json
```

The client schedules draws on frame callbacks and measures actual Wayland
presentation feedback after warm-up. The comparison rejects missing sync or
refresh information and mismatched setups. It reports discarded frames,
missed refresh intervals, p99 interval in refresh periods, compositor PSS
and idle CPU as a percentage of one core. The median optimized run should
stay within 1.25 periods at p99, below 0.5% missed intervals, within 5 MiB
of baseline PSS and within 0.2 percentage points of baseline idle CPU with
a 1% ceiling. Run separate physical tests for VRR, mixed refresh, fullscreen
scanout and input latency. Headless results only exercise the software path.

To isolate the scheduling change, compare otherwise identical Pila builds
with and without `uflinux-adaptive-vblank.patch`, keeping `render-late` on
in both. Start each session with `RUST_LOG=pila::frames=debug`. Check
`held`, `margin_avg_ms`, `spare_min_ms`, `late`, `missed` and
`latency_avg_ms` per output. The latency statistic measures redraw request
to presentation. For a composited workload confirm `gpu_frames` is nonzero.
For fullscreen scanout confirm `direct` is nonzero. A run with zero held
frames cannot establish a benefit from adaptive timing.

## Local validation

### Adaptive scheduling on virtual KMS

Three alternating runs per debug build on x86_64 Alpine 3.25 used a
fullscreen DMA-BUF client on a 1024×768 virtual KMS display at 60.004 Hz.
Each run measured 600 presentations after 60 warm-up frames. Both builds
used direct scanout, missed no measured refreshes and discarded no frames.
The table gives medians. Pila's timing columns use the second five-second
report of each run.

| Scheduling | p99 in periods | Mean wake lead | Mean redraw to presentation | Mean frame CPU time |
| --- | ---: | ---: | ---: | ---: |
| Pila 0.15.0-r3 | 1.000 | 8.33 ms | 23.93 ms | 0.41 ms |
| Adaptive 0.15.0-r4 | 1.000 | 2.17 ms | 17.74 ms | 0.44 ms |

The later wake reduced redraw latency in this workload and left less time
to absorb unexpected work. The test does not measure input-to-photon latency
or establish an improvement on a composited desktop. The VM's software GPU
lacked native fences. In a separate release APK test, Pila drew immediately
when opening a software-rendered client and changing modes. Two frames were
late during these transitions. Rendering resumed after a display power cycle.

### Headless builds

On x86_64 Alpine, three headless runs of 600 measured frames each at
1920×1080 and 60 Hz with software rendering, Xwayland disabled, no desktop
shell and two llvmpipe workers gave the following medians. Idle CPU was
below the resolution of the four-second sampling window.

| Compositor | p99 in periods | Missed intervals | Idle PSS | Settled PSS |
| --- | ---: | ---: | ---: | ---: |
| labwc 0.20.3, Pixman | unavailable | unavailable | 50.1 MiB | 50.1 MiB |
| Pila release | 1.030 | 0% | 165.2 MiB | 166.7 MiB |
| Pila PGO and BOLT | 1.027 | 0% | 165.7 MiB | 168.2 MiB |

Neither Pila build discarded any frames. Headless labwc returned no refresh
period or synchronization flags, so only its memory and CPU samples are usable.
The software path exceeds the memory budget. The small timing difference
between Pila builds does not establish a speedup. The hardware comparison
remains open.

Publish the updated Files, Software and RDS packages together with the desktop.
The desktop metapackage requires the Pila-compatible revisions so that an old
RDS package cannot bring labwc back into an image.
