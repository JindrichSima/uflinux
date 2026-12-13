#!/usr/bin/env python3
"""Measure a fixed-refresh desktop or compare three matched recordings."""
import argparse
import json
import math
import os
from pathlib import Path
import platform
import statistics
import subprocess
import tempfile
import time


def build(path):
    protocols = Path(subprocess.check_output(
        ['pkg-config', '--variable=pkgdatadir', 'wayland-protocols'], text=True).strip())
    sources = [Path(__file__).resolve().parents[1] / 'tests/presentation-probe.c']
    for name in ('xdg-shell', 'presentation-time'):
        xml = protocols / 'stable' / name / (name + '.xml')
        for mode, suffix in [('client-header', '.h'), ('private-code', '.c')]:
            subprocess.run(['wayland-scanner', mode, xml, path / (name + suffix)], check=True)
        sources.append(path / (name + '.c'))
    exe = path / 'probe'
    subprocess.run(['cc', '-std=c11', '-O2', '-I', path, *sources, '-lwayland-client', '-o', exe], check=True)
    return exe


def summarize(lines, hz):
    frames = [tuple(map(int, line.split())) for line in lines if line != 'discarded']
    period = 1e9 / hz
    if len(frames) < 2 or any(not flags & 1 or abs(refresh - period) > period * .01
                              for _, refresh, flags in frames):
        raise ValueError('Requires synchronized fixed-rate feedback at the specified refresh')
    intervals = sorted((b[0] - a[0]) / period for a, b in zip(frames, frames[1:]))
    if intervals[0] <= 0:
        raise ValueError('Non-monotonic presentation timestamps')
    misses = sum(max(0, round(delta) - 1) for delta in intervals)
    return dict(p99_periods=intervals[math.ceil(.99 * len(intervals)) - 1],
                missed_percent=100 * misses / (len(intervals) + misses),
                discarded=len(lines) - len(frames), presented=len(frames))


def record(args):
    proc = Path('/proc') / str(args.pid)
    name = (proc / 'comm').read_text().strip()
    if name != ('labwc' if args.variant == 'labwc' else 'pila'):
        raise ValueError(f'Unexpected compositor process {name}')
    def sample():
        fields = (proc / 'stat').read_text().rsplit(')', 1)[1].split()
        pss = next(int(line.split()[1]) for line in (proc / 'smaps_rollup').read_text().splitlines()
                   if line.startswith('Pss:'))
        return time.monotonic(), int(fields[11]) + int(fields[12]), pss

    with tempfile.TemporaryDirectory() as tmp:
        probe = build(Path(tmp))
        time.sleep(2)
        start = sample()
        time.sleep(args.idle)
        end = sample()
        cpu = 100 * (end[1] - start[1]) / (end[0] - start[0]) / os.sysconf('SC_CLK_TCK')
        rows = subprocess.check_output([probe, str(args.frames + 60)], text=True,
                                       timeout=20 + 3 * (args.frames + 60) / args.hz).splitlines()
        metric = summarize(rows[60:], args.hz)
        time.sleep(2)
        return dict(variant=args.variant, setup=[platform.node(), platform.machine(), platform.release(),
                   args.setup, args.hz, args.frames, args.idle], idle_cpu=cpu, idle_pss_kib=end[2],
                    settled_pss_kib=sample()[2], **metric)


def compare(reports):
    if len({tuple(row['setup']) for row in reports}) != 1:
        raise ValueError('Record the same system, monitor, refresh and workload')
    groups = {name: [r for r in reports if r['variant'] == name]
              for name in ('labwc', 'pila', 'optimized')}
    if any(len(group) < 3 for group in groups.values()):
        raise ValueError('Need at least three runs per variant')
    metrics = {name: {key: statistics.median(r[key] for r in rows) for key in
               ('idle_cpu', 'idle_pss_kib', 'settled_pss_kib', 'p99_periods', 'missed_percent')}
               for name, rows in groups.items()}
    new, old = metrics['optimized'], metrics['labwc']
    failures = []
    for key in ('idle_pss_kib', 'settled_pss_kib'):
        if new[key] > old[key] + 5 * 1024:
            failures.append(key)
    if new['idle_cpu'] > min(1, old['idle_cpu'] + .2):
        failures.append('idle_cpu')
    if new['p99_periods'] > 1.25:
        failures.append('p99_periods')
    if new['missed_percent'] >= .5:
        failures.append('missed_percent')
    return dict(medians=metrics, failures=failures)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='command', required=True)
    run = commands.add_parser('record')
    run.add_argument('variant', choices=['labwc', 'pila', 'optimized'])
    run.add_argument('--pid', type=int, default=os.environ.get('UFLINUX_COMPOSITOR_PID'))
    run.add_argument('--hz', type=float, required=True)
    run.add_argument('--setup', required=True, help='GPU, driver, output, mode and scale')
    run.add_argument('--frames', type=int, default=3600)
    run.add_argument('--idle', type=int, default=30)
    gate = commands.add_parser('compare')
    gate.add_argument('reports', type=Path, nargs='+')
    args = parser.parse_args()
    if args.command == 'record':
        if not args.pid or not 1 <= args.hz <= 1000 or args.frames < 100 or args.idle < 1:
            parser.error('Specify --pid, valid Hz, at least 100 frames and one idle second')
        print(json.dumps(record(args), indent=2))
    else:
        result = compare([json.loads(f.read_text()) for f in args.reports])
        print(json.dumps(result, indent=2))
        return int(bool(result['failures']))


if __name__ == '__main__':
    raise SystemExit(main())
