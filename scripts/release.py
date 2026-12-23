#!/usr/bin/env python3
"""Prepare a draft before APK deployment, then publish it after deployment succeeds."""
import argparse
import json
import os
from pathlib import Path
import subprocess

from release_images import Release, checksum
from builder import ARCHES, DEVICES, LOCK, device_image_name

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("operation", choices=["create", "prepare", "publish", "devices"])
parser.add_argument("--version", required=True)
args = parser.parse_args()
tag = "v" + args.version
repository = os.environ["GITHUB_REPOSITORY"]
if args.operation in ("prepare", "devices"):
    ids = subprocess.check_output([
        "gh", "api", "--paginate", f"repos/{repository}/releases?per_page=100",
        "--jq", '.[] | select(.tag_name == ' + json.dumps(tag) + ') | .id'
    ], text=True).split()
    if len(ids) != 1 or not ids[0].isdigit():
        raise ValueError("Expected exactly one matching release")
    release = Release(tag, ids[0], args.operation == "prepare")
if args.operation == "devices":
    allowed = {device_image_name(args.version, device, arch) for device, config in DEVICES.items()
               for arch in config["arches"]}
    paths = sorted(Path("out/devices").glob("*/*.img.zst"))
    if not paths:
        raise ValueError("No device images")
    failures = []
    for path in paths:
        if path.name not in allowed:
            raise ValueError("Unexpected device image")
        try:
            sidecar = Path(str(path) + ".sha256")
            digest, name = sidecar.read_text().split()
            if name != path.name or digest != checksum(path):
                raise ValueError("Invalid checksum")
            release.send(sidecar, checksum(sidecar))
            release.image(path, digest)
        except Exception as error:
            print(f"::error::{path.name}: {error}")
            failures.append(path.name)
    if failures:
        raise RuntimeError("Device delivery failed for " + ", ".join(failures))
elif args.operation == "prepare":
    sums = Path("out/SHA256SUMS")
    expected = {name: digest for digest, name in (line.split() for line in sums.read_text().splitlines())}
    release.send(sums, checksum(sums))
    from apk3 import KEY
    for name in [KEY, *(f"apk.static-{arch}" for arch in sorted(ARCHES)),
                 "apk-tools.SHA256SUMS", "apk-tools.SHA256SUMS.sig"]:
        asset = Path("out/bootstrap") / name
        release.send(asset, checksum(asset))
    for arch in sorted(ARCHES):
        image = Path("out/images") / arch / f"uflinux-{args.version}-{arch}.iso"
        release.image(image, expected[image.name])
elif args.operation == "publish":
    subprocess.run(["gh", "release", "edit", tag, "--repo", repository, "--draft=false"], check=True)
else:
    Path("out").mkdir(exist_ok=True)
    try:
        fingerprint = LOCK["apps"]["repository_key_sha256"]
    except KeyError as error:
        raise SystemExit("config/sources.lock.json does not pin apps.repository_key_sha256") from error
    notes = Path("out/release-notes.md")
    notes.write_text(
        f"UFLinux {args.version}, based on Alpine {LOCK['alpine']['version']}, with UFlinux Compositor and UFLinux Desktop.\n\n"
        "**Package upgrade required for existing installations.** UFLinux packages and indexes "
        "use APKv3 with Zstandard level 9 and a new shared P-384 key. Follow the "
        f"[verified bootstrap guide](https://github.com/{repository}/blob/{tag}/docs/apkv3.md) "
        "before updating an older system, or install a fresh image.\n\n"
        "The SHA-256 digest of `uflinux-2026.ec384.pub` is "
        f"`{fingerprint}`.\n\n"
        "Guided installation erases the drive. The CLI accepts prepared thin volumes. "
        "System and home share one LVM thin pool using XFS. The base system installs from "
        "signed media. Online setup installs the NVIDIA driver automatically on compatible "
        "x86_64 PCs, including on first boot from a PC disk image. Offline users can install "
        "the driver later in Settings. Optional software requires internet access. See the "
        f"[installation guide](https://github.com/{repository}/blob/{tag}/docs/installing.md).\n\n"
        "Sign in on a live console as `live` with password `live`. The live account has "
        "local administrative access. Choose OEM installation to defer setup to the owner.\n\n"
        "Device images are Zstandard-compressed raw GPT disks. Decompress and write the "
        "image to the whole target drive. The root partition grows on first boot. "
        "Create your own account in UFlinux Setup on the display or serial console. The root "
        "account is locked. See the "
        f"[device image guide](https://github.com/{repository}/blob/{tag}/docs/device-images.md).\n\n"
        "Release checks cover x86_64 BIOS and UEFI, aarch64 UEFI, PowerPC firmware, "
        "and riscv64 UEFI with installation and reboot. "
        "Device images have separate checks, and experimental boards require hardware "
        "validation. See the release workflow's logs and artifacts for results.\n\n"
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
