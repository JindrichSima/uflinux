"""Run in an isolated 1600x1000 software test session with no desktop portals.

Requires the installed capture tool, gtk4-demo-application, PipeWire with
WirePlumber, py3-gobject3, gst-launch-1.0 and ffprobe. Use a disposable HOME.
"""
import json
from pathlib import Path
import subprocess
import time

from gi.repository import GLib
import compositor_control as control

NAME = 'org.uflinux.ScreenCapture.Recording'
PATH = '/org/uflinux/ScreenCapture/Recording'


def actions(method, signature='', args=()):
    return control._call(NAME, PATH, 'org.gtk.Actions', method, signature, args)


def wait(check, timeout=9):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            if result := check():
                return result
        except GLib.Error:
            pass
        time.sleep(.075)
    raise AssertionError('Timed out waiting for ' + str(check))


def drag(x, y, x2, y2):
    control._request(dict(cmd='move', x=x, y=y))
    control._request(dict(cmd='button', button='left', state='press'))
    control._request(dict(cmd='move', x=x2, y=y2))
    time.sleep(.15)
    control._request(dict(cmd='button', button='left', state='release'))


def capture(mode, target):
    folder = Path.home() / 'Pictures' / 'Screenshots'
    pattern = '*.mp4' if mode == 'record' else '*.webp'
    before = set(folder.glob(pattern))
    proc = subprocess.Popen(['uflinux-screencapture', '--' + mode, '--target', target])
    try:
        if target != 'screen':
            time.sleep(1.2)
            if target == 'area':
                drag(240, 190, 1030, 660)
            control.headless_key('Return')
        if mode == 'record':
            wait(lambda: actions('DescribeAll')[0]['started'][2][0])
            time.sleep(.8)
            if target == 'window':
                control.window('maximize', title='Application Class')
                time.sleep(.8)
                control.window('close', title='Application Class')
            else:
                for paused in (True, False):
                    actions('SetState', '(sva{sv})', ('pause', GLib.Variant('b', paused), {}))
                    wait(lambda: actions('DescribeAll')[0]['pause'][2] == [paused])
                    time.sleep(.45)
                subprocess.run(['uflinux-screencapture', '--stop'], check=True, timeout=5)
        assert proc.wait(timeout=12) == 0
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=8)
    path, = set(folder.glob(pattern)) - before
    info = json.loads(subprocess.check_output([
        'ffprobe', '-v', 'error', '-select_streams', 'v:0', '-show_entries',
        'stream=width,height,duration,codec_name', '-of', 'json', str(path)]))['streams'][0]
    print(mode, target, info, flush=True)
    if mode == 'record':
        assert float(info['duration']) > .25
    size = info['width'], info['height']
    if target == 'window':
        assert 0 < size[0] < 1600 and 0 < size[1] < 1000
    else:
        assert size == ((790, 470) if target == 'area' else (1600, 1000))


if __name__ == '__main__':
    assert control.primary_size() == (1600, 1000)
    control.headless_key('Shift_L')
    control._request(dict(cmd='move', x=500, y=400))
    time.sleep(.5)
    assert [w['title'] for w in control.windows()] == ['Application Class']
    for mode in ('screenshot', 'record'):
        for target in ('screen', 'area', 'window'):
            capture(mode, target)
