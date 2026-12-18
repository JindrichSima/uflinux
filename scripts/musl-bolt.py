#!/usr/bin/env python3
"""Train and replay a BOLT profile for the musl ELF built by abuild."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

from builder import PROFILE_ARCHES


def run(*args, **kwargs):
    return subprocess.run(args, check=True, timeout=300, **kwargs)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def abi(path):
    output = run("readelf", "--wide", "--dyn-syms", "--dynamic", "--program-headers",
                 path, capture_output=True, text=True).stdout
    symbols = set()
    for line in output.splitlines():
        fields = line.split()
        if len(fields) >= 8 and re.fullmatch(r"\d+:", fields[0]):
            _, _, size, kind, binding, visibility, index, name, *_ = fields
            # AArch64 has a local .text section symbol in .dynsym. BOLT
            # renames the original section to .bolt.org.text.
            if binding == "LOCAL":
                continue
            symbols.add((name, kind, binding, visibility, index == "UND", size if kind in {"OBJECT", "TLS"} else ""))
    tags = re.findall(r"\((?:NEEDED|SONAME)\).*?\[(.*?)\]", output)
    headers = []
    for line in output.splitlines():
        fields = line.split()
        if fields and fields[0] in {"TLS", "GNU_STACK", "GNU_RELRO"}:
            headers.append((fields[0], *fields[4:]))
    return symbols, tags, headers


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=sorted(PROFILE_ARCHES))
    parser.add_argument("build", type=Path)
    parser.add_argument("profile", type=Path)
    parser.add_argument("--replay", action="store_true")
    args = parser.parse_args()

    loader = args.build / "lib/libc.so"
    trainer = args.build / "allocator-test"
    optimized = args.build / "lib/libc.bolt.so"
    tool = "llvm-bolt-22"
    version = run(tool, "--version", capture_output=True, text=True).stdout.strip()
    identity = {"arch": args.arch, "input_sha256": digest(loader), "bolt_version": version}
    fdata = args.profile / "libc.fdata"
    manifest = args.profile / "profile.json"
    if not args.replay:
        args.profile.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="musl-perf-") as directory:
            perf_data = Path(directory) / "perf.data"
            perf_tools = sorted(Path("/usr/lib/linux-tools").glob("*/perf"))
            perf_env = os.environ.copy()
            if perf_tools:
                perf_env["PATH"] = str(perf_tools[-1].parent) + ":" + perf_env["PATH"]
            run("perf", "record", "-e", "cpu-clock:u", "-F", "999", "-o", perf_data,
                "--", loader, trainer, "train", env=perf_env)
            run("perf2bolt-22", "--basic-events", "-p", perf_data, "-o", fdata, loader, env=perf_env)
        manifest.write_text(json.dumps(dict(identity, profile_sha256=digest(fdata)), indent=2) + "\n")
    if json.loads(manifest.read_text()) != dict(identity, profile_sha256=digest(fdata)):
        raise RuntimeError("musl BOLT profile does not match the linked ELF or tool")
    records = [line for line in fdata.read_text().splitlines() if re.search(r" [1-9][0-9]*$", line)]
    if not records or not any(re.search(r"\b(?:mi_|_mi_|__libc_malloc_impl)", line) for line in records):
        raise RuntimeError("musl BOLT profile has no usable allocator samples")
    # BOLT embeds its command line in an ELF note. Keep paths relative so
    # builds in different chroots produce identical unsigned APK payloads.
    shutil.copyfile(fdata, args.build / "libc.fdata")
    run(tool, "lib/libc.so", "-o", "lib/libc.bolt.so", "-data=libc.fdata",
        "--reorder-functions=exec-count", "--update-debug-sections", cwd=args.build)
    sections = run("readelf", "-SW", optimized, capture_output=True, text=True).stdout
    if ".bolt" not in sections:
        raise RuntimeError("musl BOLT output is missing its rewrite")
    before = abi(loader)
    after = abi(optimized)
    for name, original, rewritten in zip(("dynamic symbols", "dynamic tags", "program headers"), before, after):
        if original != rewritten:
            raise RuntimeError(f"musl BOLT output changes ELF ABI {name}")


if __name__ == "__main__":
    main()
