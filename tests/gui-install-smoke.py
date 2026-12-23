#!/usr/bin/env python3
"""Run the shared installer backend inside its disposable QEMU guest."""
import json
from pathlib import Path
import subprocess
import sys
import time

BACKEND = "/usr/libexec/uflinux-installer-backend"
DISK = "/dev/vda"
FALLBACK = Path("/mnt/EFI/BOOT/BOOTX64.EFI")
MARKER = b"UFLinux shared ESP preservation test"


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def discover_disk():
    discovery = json.loads(subprocess.check_output(
        ["su", "-s", "/bin/sh", "live", "-c", BACKEND + " --discover"]))
    return next(item for item in discovery["disks"] if item["device"]["path"] == DISK)


def main(mode):
    # Reinstall over the same active LVM thin layout left by a previous install.
    run("sfdisk", DISK, input="label: gpt\nsize=256M,type=L\ntype=L\n", text=True)
    run("udevadm", "settle")
    run("mkfs.ext4", "-F", DISK + "1")
    vg = subprocess.check_output(
        ["/usr/libexec/uflinux-storage", "create", DISK + "2"], text=True).strip()
    run("mount", f"/dev/{vg}/root", "/mnt")
    try:
        assert discover_disk()["unavailable"] == "Drive contains mounted filesystems or live media"
    finally:
        run("umount", "/mnt")
    run("udevadm", "settle")
    entry = discover_disk()
    assert entry["unavailable"] is None, entry["unavailable"]
    request = {
        "version": 5,
        "storage": {"mode": "erase", "disk": DISK,
                    "fingerprint": entry["fingerprint"]},
        "account": {"name": "Alice", "user": "alice", "hostname": "uflinux-gui",
                    "password": "uflinux-test-password"},
        "locale": "en_US.UTF-8", "region": "cs_CZ.UTF-8", "keyboard_variant": "intl", "keyboard": "us", "timezone": "Etc/UTC", "suites": [], "nvidia": False,
    }
    started = time.monotonic()
    phases = {}
    events = []
    with subprocess.Popen([BACKEND, "--install"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True) as backend:
        with backend.stdin as request_stream:
            request_stream.write(json.dumps(request))
        for line in backend.stdout:
            assert request["account"]["password"] not in line
            event = json.loads(line)
            events.append(event)
            if event["event"] == "phase":
                phases[event["message"]] = time.monotonic() - started
        assert backend.wait() == 0, events[-25:]
    assert events[-1]["event"] == "complete", events[-25:]
    progress = [event["progress"] for event in events if event["event"] == "progress"]
    assert {p["stage"] for p in progress} >= {1, 4, 5}, progress
    percentages = [p["percent"] for p in progress]
    assert percentages == sorted(percentages) and percentages[-1] < 100, percentages
    print("UFLINUX_INSTALL_TIMING:" + json.dumps({
        "method": "erase",
        "filesystem": "xfs",
        "firmware": mode,
        "storage_seconds": phases["Installing system packages and bootloader"] - phases["Preparing storage"],
        "total_seconds": time.monotonic() - started,
    }))
    run("mount", DISK + ("1" if mode == "uefi" else "2"), "/mnt")
    try:
        assert (Path("/mnt/grub/grub.cfg")).is_file()
    finally:
        run("umount", "/mnt")


if __name__ == "__main__":
    main(sys.argv[1])
