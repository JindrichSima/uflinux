#!/usr/bin/env python3
"""Foreground load for compositor-performance.py --workload. Stop with SIGTERM."""
import argparse
import hashlib
import itertools
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time

from pila_control import _request


def stop(*_):
    raise SystemExit(0)


def load(kind):
    block = bytes(1024 * 1024)
    if kind == 'cpu':
        while True:
            hashlib.sha256(block).digest()
    # Anonymous scratch file, bounded to 16 MiB. Limit writes to 16 MiB/s.
    with tempfile.TemporaryFile() as f:
        for index in itertools.cycle(range(16)):
            f.seek(index * len(block))
            f.write(block)
            f.flush()
            os.fdatasync(f.fileno())
            time.sleep(1 / 16)


def request(cmd, **kwargs):
    return _request(dict(cmd=cmd, **kwargs))


def drag(kind):
    # Resize a separate client so the pacing probe remains a fixed-size surface.
    button = 'left' if kind == 'drag' else 'right'
    child = subprocess.Popen(['foot', '--app-id=uflinux-motion', '--title=Motion fixture',
                              '--window-size-pixels=360x240', 'sleep', 'infinity'])
    try:
        for _ in range(100):
            state = request('state')
            win = next((w for w in state['windows'] if w['title'] == 'Motion fixture'), None)
            if win:
                break
            time.sleep(.025)
        else:
            raise RuntimeError('Motion fixture did not open')
        g = win['geometry']
        x, y = g['x'] + g['w'] * 3 // 4, g['y'] + g['h'] * 3 // 4
        request('move', x=x, y=y)
        request('key', key='Super_L', state='press')
        request('button', button=button, state='press')
        try:
            if request('state')['pointer']['grab'] != ('move' if kind == 'drag' else 'resize'):
                raise RuntimeError('Expected a Super+button grab in the disposable session')
            for offset in itertools.cycle((*range(100), *range(100, 0, -1))):
                request('move', x=x + offset, y=y + offset // 2)
                time.sleep(.005)
        finally:
            request('button', button=button, state='release')
            request('key', key='Super_L', state='release')
    finally:
        child.terminate()
        child.wait(timeout=2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('kind', choices=('cpu', 'io', 'drag', 'resize', 'menus', 'pointer'))
    kind = parser.parse_args().kind
    signal.signal(signal.SIGTERM, stop)
    if kind in ('cpu', 'io'):
        load(kind)
    # Pila exposes this socket only in private headless test sessions.
    control = Path(os.environ['XDG_RUNTIME_DIR']) / (os.environ['WAYLAND_DISPLAY'] + '.control')
    if not control.is_socket():
        parser.error('Interactive loads require a disposable Pila test session')
    if kind == 'pointer':
        size = request('state')['outputs'][0]['usable']
        center = size['x'] + size['w'] // 2, size['y'] + size['h'] // 2
        span = max(1, min(200, size['w'] // 3))
        for x in itertools.cycle((*range(-span, span), *range(span, -span, -1))):
            request('move', x=center[0] + x, y=center[1])
            time.sleep(.005)
    elif kind in ('drag', 'resize'):
        drag(kind)
    else:
        desktop = os.environ.get('UFLINUX_DESKTOP_BIN', 'uflinux-desktop')
        try:
            for menu in itertools.cycle(('start', 'network', 'sound', 'power')):
                action = ['--start-menu'] if menu == 'start' else ['--panel', menu]
                subprocess.run([desktop, *action], check=True, timeout=3)
                time.sleep(.3)
                subprocess.run([desktop, '--hide'], check=True, timeout=3)
                time.sleep(.3)
        finally:
            subprocess.run([desktop, '--hide'], timeout=3)


if __name__ == '__main__':
    main()
