# Memory checks for release candidates

Use the same image, machine, display mode, fixtures and allocator for each pair. Alternate build order at least three times. Report medians and the slowest interaction. Record the revision, architecture, RAM, swap configuration, kernel and renderer. Separate a cold process from a cold filesystem cache.

## Sampling

Run `scripts/memory-workload.py` from the OS repository. It creates a new JSON Lines file and leaves the workload's stdout and stderr alone. A command runs to completion and returns its exit status. Use a fixed duration to sample existing processes or the whole guest. Multiple process roots are allowed.

```sh
python3 -B scripts/memory-workload.py --label desktop --duration 300 \
  --pid "$desktop_pid" --pid "$pila_pid" --output desktop.jsonl
python3 -B scripts/memory-workload.py --label refresh --interval-ms 25 \
  --output refresh.jsonl -- /usr/libexec/uflinux-software-refresh refresh --login
python3 -B scripts/memory-workload.py --label installer --duration 120 \
  --upper "$overlay_mount" --output install.jsonl
python3 -B scripts/memory-workload.py --label link --cgroup "$build_group" \
  --output link.jsonl -- cargo build --release --locked
```

Use `--settle` for additional samples 5, 30 and 120 seconds after the measured command or interval. Supply `--pid` for resident processes that outlive a triggering command. Record anonymous, file and shared-memory PSS separately and keep `LazyFree` separate from actual reclamation. `Used` estimates total minus available memory. `BuffCache` adds buffers, cached pages and reclaimable slab. These estimates overlap and can differ from a distribution's display. Include dirty pages, writeback and shmem when interpreting changes.

Use a dedicated cgroup for each phase. The `cgroup_bytes` fields include file and anonymous memory plus selected `memory.stat` breakdowns. Subcategories such as mapped files and shmem overlap the file total. The sampler observes the specified group and never moves tasks or resets counters. A shared group's peak can predate the run. The upper-layer figures cover the entire filesystem containing the supplied directory. Pick a dedicated mount. GPU counters are device-wide where exported. Reading PSS can be expensive. Repeat timing tests with the sampler disabled.

Sum PSS for distinct processes **within a sample**. Track each process's VmHWM separately. Sampled peaks can miss short-lived processes, detached children or restricted procfs entries. Missing values are unknown. Compare the minimum MemAvailable, peak Shmem and slab, and deltas of swap, major faults, direct reclaim, PSI totals and OOM counters. Compare zram physical bytes and failed writes with the guest's swap policy. Container meminfo and device counters can reflect the host.

## Workloads and acceptance checks

| Run | Checks |
| --- | --- |
| Installed | Boot 512 MiB and 2 GiB x86_64 BIOS and UEFI guests. Capture first paint, idle at five minutes, failed login, successful login and logout. Attribute both greetd processes separately. Use `tests/session-idle-baseline.py` and `scripts/session-idle-summary.py` for service groups. Repeat the Files reference case without swap in a separate guest. |
| Store and Files | Compare first, fresh, expired and simultaneous work, then five rescans. Compare returned paths and order, update notifications, manual refresh, disabled sources, locale changes, missing search data and interrupted publication. Repeat with actual APK installations and populated system and user Flatpak remotes. Keep cold search interactive and verify a warm result after an idle exit. |
| Desktop | Repeatedly show and hide Start and quick controls. Verify reopen latency, accessibility, active notifications, device changes, and authentication. Browse photos and revisit folders across panes. Test malformed images, preview fallback, fractional scaling and all transforms, including rotated outputs. Compare PNG and WebP captures. |
| Graphics | Compare normal launch and `UFLINUX_WALLPAPER_RENDERER=gtk` on software rendering and physical GPUs at 1080p and 4K. Verify the selected backend with `uflinux-desktop --status`. Include duplicate and mixed-size outputs, hotplug, rapid wallpaper changes and failed uploads. Retain the renderer default until PSS, GPU memory and frame times agree. |
| Live and boards | Run `python3 scripts/live-memory.py IMAGE.iso` in a disposable builder. Include the signed fallback, welcome, Try, installation and first boot. Verify the compositor handoff and trace cleanup. On fixed hardware test Wi-Fi hotplug, suspend, Bluetooth and audio before changing service activation. Repeat for each supported architecture. |
| Compression and allocator | In disposable guests compare LZ4 and Zstandard with the same zram caps, then compare zswap on eligible disk-swap guests. Keep global VM policy and allocator fixed while testing application changes. Require no OOM or failed writes and no increase in stalls or input latency before changing defaults. |
| Optional applications | Sample browser and child processes over the same tab, video, unload and restore sequence. Preserve isolation. Keep HardInfo's 16 MiB run separate from standard scores. Include launch, use and close for media, monitoring and games. |
| Remote sessions | Throttle a bitmap client, then H.264 separately. Verify a correct complete image after drops and resizes, bounded queue memory and teardown. Include the broker, remote session, encoder surfaces and streaming or recording clients. |
| Websites and builds | Compare browser heap and response time for initial display, successive queries, architecture filters and pagination. Sample compile, link, PGO, archive and image assembly separately. Lower concurrent links only if the cgroup measurements warrant it. |

Apply the [frame-time criteria](desktop-smoothness-plan.md) and the Files repository's `docs/memory-budget.md`. Track each patch independently. Revert regressions in the affected component before changing shared policy.


## Cache checks

- Compare total PSS for the search daemon and every worker at the same instant. Kill a worker during a fresh scan. Check that the daemon reaps it, avoids marking the index fresh and can retry. An unchanged warm check must preserve the file commit.
- Run the Store worker test `measure_catalog_backing` with `UFLINUX_CATALOG_PROBE` set to an existing catalog.bin. Repeat with `UFLINUX_BUFFERED_PROBE=1`. Require identical generations and test both reflink-capable and conventional filesystems.
- Compare bundled wallpapers with `UFLINUX_WALLPAPER_CACHE=0` and the default. Check a cold write, a warm hit, a damaged frame and a changed size. The private wallpaper directory is limited to eight frames and 64 MiB combined. Personal images, live sessions and RAM-backed cache directories bypass persistent frames. Retain the runtime handoff and GTK fallback.
- The experimental Start metadata cache requires `UFLINUX_START_CATALOG_CACHE=1`. Compare with fresh GIO enumeration across launcher changes, visibility, default handlers and locales. Keep the disk cache opt-in until it improves startup on target hardware.
- Check normal and constrained sessions, including active authentication and notifications. Use `UFLINUX_PREVIEW_LOW_MEMORY=1` to exercise the desktop's small-machine branch. Verify pressure separately in a guest. Revisit hidden thumbnail views and ensure that recycled rows cannot paint a previous request.
