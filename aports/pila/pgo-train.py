"""Exercise the actual instrumented compositor on two software-rendered outputs."""
import json
import os
from pathlib import Path
import socket
import subprocess as sp
import sys
import tempfile
import time


def train(root):
    os.environ.update(HOME=str(root), XDG_RUNTIME_DIR=str(root), XDG_CONFIG_HOME=str(root),
                      PILA_HEADLESS_DEVICE='software', LP_NUM_THREADS='2', TERM='xterm')
    config = root / 'train.toml'
    config.write_text('mod="super"\nautostart=[]\ntool-configs=false\ntearing=false\n'
                      '[animations]\nenabled=false\n[shadow]\nenabled=false\n'
                      '[xwayland]\nenabled=false\n')
    clients = []
    with sp.Popen([sys.argv[1], '--backend', 'headless', '--config', config,
                   '--headless-outputs', 'HEADLESS-1:1280x720@60,HEADLESS-2:800x600@75']) as pila:
        try:
            for _ in range(500):
                control = next(root.glob('wayland-*.control'), None)
                if control or pila.poll() is not None:
                    break
                time.sleep(.02)
            if not control:
                raise RuntimeError('Pila did not publish its headless socket')
            os.environ['WAYLAND_DISPLAY'] = control.stem
            with socket.socket(socket.AF_UNIX) as channel:
                channel.settimeout(10)
                channel.connect(str(control))
                reader = channel.makefile('rb')

                def request(cmd, **kwargs):
                    channel.sendall(json.dumps(dict(cmd=cmd, **kwargs)).encode() + b'\n')
                    reply = json.loads(reader.readline())
                    if not reply['ok']:
                        raise RuntimeError(reply)
                    return reply

                for name in ('one', 'two', 'three'):
                    clients.append(sp.Popen(['foot', '-a', name, 'sh', '-c',
                                             'seq 500; exec sleep 120']))
                    for _ in range(200):
                        if name in json.dumps(request('state').get('windows', [])):
                            break
                        time.sleep(.025)
                    else:
                        raise RuntimeError('terminal did not map')
                for i in range(5):
                    for key in ('Super+Left', 'Alt+Tab', 'Super+Right', 'Super+Up',
                                'Super+Down', 'Super+Shift+o', 'Super+h', 'Super+h'):
                        request('combo', keys=key)
                        time.sleep(.03)
                    request('move', x=400, y=250)
                    request('axis', v=20, h=0)
                    for button in ('left', 'right'):
                        request('key', key='Super_L', state='press')
                        request('button', button=button, state='press')
                        for n in range(12):
                            request('rel', dx=3, dy=2)
                            time.sleep(.018)
                        request('button', button=button, state='release')
                        request('key', key='Super_L', state='release')
                    sp.run(['grim', '-o', 'HEADLESS-1', str(root / 'frame.png')], check=True)
                time.sleep(.3)
                request('quit')
                if pila.wait(timeout=10):
                    raise RuntimeError('compositor failed to exit cleanly')
        finally:
            for client in clients:
                client.terminate()
                client.wait(timeout=5)
            if pila.poll() is None:
                pila.terminate()


with tempfile.TemporaryDirectory() as temporary:
    train(Path(temporary))
