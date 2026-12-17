#!/usr/bin/env python3
"""Prepare a draft before APK deployment, then publish it after deployment succeeds."""
import argparse
import json
import os
from pathlib import Path
import subprocess

from builder import ARCHES, DEVICES, LOCK, device_image_name

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("operation", choices=["create", "prepare", "publish"])
parser.add_argument("--version", required=True)
args = parser.parse_args()
tag = "v" + args.version
repository = os.environ["GITHUB_REPOSITORY"]
if args.operation == "publish":
    subprocess.run(["gh", "release", "edit", tag, "--repo", repository, "--draft=false"], check=True)
else:
    Path("out").mkdir(exist_ok=True)
    notes = Path("out/release-notes.md")
    notes.write_text(
        f"UFLinux {args.version}, based on Alpine {LOCK['alpine']['version']}, with Pila and UFLinux Desktop.\n\n"
        "**Package upgrade required for existing installations.** UFLinux packages and indexes "
        "use APKv3 with Zstandard level 9 and a new shared P-384 key. Follow the "
        f"[verified bootstrap guide](https://github.com/{repository}/blob/{tag}/docs/apkv3.md) "
        "before updating an older system, or install a fresh image.\n\n"
        "The SHA-256 digest of `uflinux-2026.ec384.pub` is "
        "`c0889f8c7cf1fcc23effb93bf58eba4673334ffa8bf238fb42f8f647d42718c5`.\n\n"
        "The graphical and text installers can erase a disk or use prepared partitions. "
        "The mounted-target installer uses prepared partitions. Select XFS or F2FS where "
        "supported and use F2FS on the generic riscv64 ISO. The base system installs from "
        "signed media. Optional software and automatic NVIDIA driver installation on "
        "compatible x86_64 hardware require internet access. See the "
        f"[installation guide](https://github.com/{repository}/blob/{tag}/docs/installing.md).\n\n"
        "Sign in on a live console as `live` with password `live`. The live account has "
        "local administrative access. Choose OEM installation to defer setup to the owner.\n\n"
        "Device images are Zstandard-compressed raw GPT disks. Decompress and write the "
        "image to the whole target drive. The root partition grows on first boot. "
        "Create your own account in UFlinux Setup on the display or serial console. The root "
        "account is locked. See the "
        f"[device image guide](https://github.com/{repository}/blob/{tag}/docs/device-images.md).\n\n"
        "Release checks cover x86_64 BIOS and UEFI, aarch64 UEFI, PowerPC firmware, "
        "and riscv64 UEFI with installation and reboot. The riscv64 check uses F2FS. "
        "Device images have separate checks, and experimental boards require hardware "
        "validation. See the release workflow's logs and artifacts for results.\n\n"
        "For split images, download every numbered part and the matching checksum. "
        "Set `image` to the filename ending in `.img.zst`, then run "
        "`cat \"$image\".part?? > \"$image\" && sha256sum -c \"$image.sha256\"` "
        "before decompressing.\n\n"
        "Verify the image with the matching checksum and GitHub artifact attestation.\n"
    )
    result = subprocess.run(["gh", "release", "view", tag, "--repo", repository, "--json", "isDraft"], capture_output=True, text=True)
    if result.returncode:
        if "release not found" not in result.stderr.lower() and "HTTP 404" not in result.stderr:
            raise RuntimeError(result.stderr)
        subprocess.run(["gh", "release", "create", tag, "--repo", repository, "--verify-tag", "--draft",
                        "--title", "UFLinux " + args.version, "--notes-file", str(notes)], check=True)
    elif not json.loads(result.stdout)["isDraft"]:
        raise RuntimeError("Refusing to modify an already published release")
    if args.operation == "prepare":
        subprocess.run(["gh", "release", "edit", tag, "--repo", repository, "--notes-file", str(notes)], check=True)
        assets = [Path("out/images") / arch / f"uflinux-{args.version}-{arch}.iso"
                  for arch in sorted(ARCHES)]
        assets.append(Path("out/SHA256SUMS"))
        allowed = {asset.name for asset in assets}
        for device, config in DEVICES.items():
            for arch in config["arches"]:
                name = device_image_name(args.version, device, arch)
                allowed.update((name, name + ".sha256"))
        existing = subprocess.run(["gh", "release", "view", tag, "--repo", repository, "--json", "assets"],
                                  capture_output=True, text=True, check=True)
        for asset in json.loads(existing.stdout)["assets"]:
            name = asset["name"]
            if name not in allowed:
                subprocess.run(["gh", "release", "delete-asset", tag, name, "--repo", repository, "--yes"], check=True)
        subprocess.run(["gh", "release", "upload", tag, "--repo", repository, "--clobber", *map(str, assets)], check=True)
