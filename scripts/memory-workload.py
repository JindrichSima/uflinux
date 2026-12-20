"""Sample a Linux workload and its descendants to JSON Lines without a resident service."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import time

PROC = Path("/proc")
SYS = Path("/sys")


def read(path):
    try:
        return path.read_text(errors="replace").strip()
    except OSError:
        return ""


def counters(path, names=None):
    result = {}
    for line in read(path).splitlines():
        fields = line.split()
        if len(fields) < 2 or not fields[1].isdigit():
            continue
        key = fields[0].rstrip(":")
        if names is None or key in names:
            result[key] = int(fields[1])
    return result


def processes(roots):
    # A worker thread can fork children of its own. Visit all threads,
    # counting each process only once even with overlapping roots.
    pending = list(roots)
    seen = set()
    while pending:
        pid = pending.pop()
        if pid in seen:
            continue
        seen.add(pid)
        base = PROC / str(pid)
        try:
            for task in (base / "task").iterdir():
                pending.extend(int(child) for child in read(task / "children").split()
                               if child.isdigit())
        except OSError:
            pass
        status = counters(base / "status", {"VmRSS", "VmHWM", "VmSwap"})
        if status:
            status.update(counters(base / "smaps_rollup", {"Pss", "Pss_Anon", "Pss_File", "Pss_Shmem", "LazyFree"}))
            yield str(pid), status


def sample(roots, group=None, upper=None):
    record = {
        "mem_kib": counters(PROC / "meminfo", {
            "MemTotal", "MemAvailable", "Shmem", "Slab", "SReclaimable", "SwapFree",
            "Buffers", "Cached", "Dirty", "Writeback", "SwapTotal"}),
        "vmstat": counters(PROC / "vmstat", {
            "pswpin", "pswpout", "pgmajfault", "pgscan_direct", "pgsteal_direct", "oom_kill"}),
        "process_kib": dict(processes(roots)),
    }
    mem = record["mem_kib"]
    if "MemTotal" in mem and "MemAvailable" in mem:
        mem["Used"] = mem["MemTotal"] - mem["MemAvailable"]
    if all(key in mem for key in ("Buffers", "Cached", "SReclaimable")):
        mem["BuffCache"] = mem["Buffers"] + mem["Cached"] + mem["SReclaimable"]
    psi = read(PROC / "pressure/memory")
    if psi:
        record["memory_psi"] = psi.splitlines()
    for device in (SYS / "block").glob("zram*"):
        record[device.name] = {key: read(device / key) for key in
                               ("mm_stat", "io_stat", "comp_algorithm")}
    for path in (SYS / "class/drm").glob("card*/device/mem_info_*_used"):
        value = read(path)
        if value.isdigit():
            record.setdefault("gpu_bytes", {})[path.parent.parent.name + "/" + path.name] = int(value)
    if group:
        record["cgroup_bytes"] = {key: int(value) for key in ("memory.current", "memory.peak")
                                  if (value := read(group / key)).isdigit()}
        record["cgroup_bytes"].update(counters(group / "memory.stat", {
            "anon", "file", "shmem", "file_mapped", "file_dirty", "file_writeback",
            "slab_reclaimable", "slab_unreclaimable"}))
        record["cgroup_events"] = counters(group / "memory.events")
    if upper:
        fs = os.statvfs(upper)
        record["filesystem"] = {"bytes": (fs.f_blocks - fs.f_bfree) * fs.f_frsize,
                                "inodes": fs.f_files - fs.f_ffree}
    return record


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--label", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--interval-ms", type=int, default=100)
    parser.add_argument("--settle", action="store_true",
                        help="also sample 5, 30 and 120 seconds after workload completion")
    parser.add_argument("--pid", action="append", type=int, default=[])
    parser.add_argument("--duration", type=float, help="sample existing processes for this many seconds")
    parser.add_argument("--cgroup", type=Path)
    parser.add_argument("--upper", type=Path, help="mount containing the live writable layer")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    command = args.command[1:] if args.command[:1] == ["--"] else args.command
    if args.interval_ms < 1 or any(pid <= 0 for pid in args.pid):
        parser.error("interval and PIDs must be positive")
    if bool(command) == (args.duration is not None) or (args.duration is not None and args.duration <= 0):
        parser.error("specify either a positive --duration or a command after --")
    if args.cgroup and not (args.cgroup / "memory.events").is_file():
        parser.error("expected a cgroup v2 directory with memory accounting")
    if args.upper and not args.upper.is_dir():
        parser.error("upper layer directory is missing")
    with args.output.open("x") as output:
        start = time.monotonic()

        def emit(**fields):
            print(json.dumps(dict(label=args.label, ms=round((time.monotonic() - start) * 1000),
                                  **fields)), file=output, flush=True)

        def capture():
            emit(**sample(args.pid, args.cgroup, args.upper))

        capture()
        child = subprocess.Popen(command) if command else None
        if child:
            args.pid.append(child.pid)
        while child.poll() is None if child else time.monotonic() - start < args.duration:
            before = time.monotonic()
            capture()
            delay = args.interval_ms / 1000 - (time.monotonic() - before)
            if child:
                try:
                    child.wait(timeout=max(0, delay))
                except subprocess.TimeoutExpired:
                    pass
            else:
                time.sleep(max(0, min(delay, start + args.duration - time.monotonic())))
        end = time.monotonic()
        capture()
        if args.settle:
            for seconds in (5, 30, 120):
                time.sleep(max(0, end + seconds - time.monotonic()))
                emit(after_seconds=seconds, **sample(args.pid, args.cgroup, args.upper))
        code = child.returncode if child else 0
        emit(exit_code=code)
        return code if code >= 0 else 128 - code


if __name__ == "__main__":
    sys.exit(main())
