"""Input and monitor fixtures for disposable Pila sessions."""
import json
import os
from pathlib import Path
import socket
import subprocess


def headless_key(name):
    _request({"cmd": "key", "key": name, "state": "tap"})


def primary_size():
    info = subprocess.check_output(['pila', 'msg', '--json', 'outputs'], timeout=5)
    primary = next(o for o in json.loads(info)['outputs'] if o['name'] == 'HEADLESS-1')
    return primary['width'], primary['height']


def pointer_click(x, y):
    width, height = primary_size()
    subprocess.run(['/tmp/uflinux-ui-driver/pointer-driver', str(x), str(y), str(x), str(y),
                    str(width), str(height)], check=True, timeout=20)


def output(connected):
    _request({"cmd": "output_add", "spec": "UF-TEST:1280x720@60"} if connected
             else {"cmd": "output_remove", "name": "UF-TEST"})


def _request(request):
    path = Path(os.environ["XDG_RUNTIME_DIR"]) / (os.environ["WAYLAND_DISPLAY"] + ".control")
    with socket.socket(socket.AF_UNIX) as stream:
        stream.settimeout(15)
        stream.connect(str(path))
        stream.sendall(json.dumps(request).encode() + b"\n")
        with stream.makefile('rb') as reply:
            result = json.loads(reply.readline())
            if not result["ok"]:
                raise RuntimeError(result)
            return result


def window(action, *, app_id=None, title=None):
    info = subprocess.check_output(['pila', 'msg', '--json', 'windows'], timeout=5)
    matches = [w for w in json.loads(info)['windows']
               if (title is None or w['title'] == title) and (app_id is None or w['app_id'] == app_id)]
    if not matches:
        raise AssertionError(f'No window matches {app_id=} {title=}')
    target = matches[-1]
    if action == 'maximize':
        if not target['maximized']:
            subprocess.run(['pila', 'msg', 'focus', target['id']], check=True, timeout=5)
            subprocess.run(['pila', 'msg', 'action', 'maximize'], check=True, timeout=5)
    else:
        subprocess.run(['pila', 'msg', action, target['id']], check=True, timeout=5)


if __name__ == '__main__':
    import sys
    window(sys.argv[1], app_id=sys.argv[2])
