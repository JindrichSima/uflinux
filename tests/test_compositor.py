"""Exercise renderer startup and logout behavior without touching graphics hardware."""
import json
import os
import shlex
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import tomllib

WRAPPER=Path(__file__).resolve().parents[1]/'aports/uflinux/uflinux-compositor'
class SessionTests(unittest.TestCase):
    def test_upgrade_preserves_keyboard_without_executing_environment(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            old = root / 'xdg/labwc/environment'
            old.parent.mkdir(parents=True)
            marker = root / 'executed'
            old.write_text(f'XKB_DEFAULT_LAYOUT=cz,us\nXKB_DEFAULT_OPTIONS=grp:alt_shift_toggle\n'
                           f'XKB_DEFAULT_MODEL=$(touch {marker})\nOTHER=1\n')
            script = (WRAPPER.parent / 'uflinux-defaults.pre-upgrade').read_text()
            script = script.replace('/etc/', directory + '/')
            subprocess.run(['sh', '-ec', script], check=True)
            target = root / 'uflinux-keyboard'
            self.assertEqual(target.read_text(), 'XKB_DEFAULT_LAYOUT=cz,us\nXKB_DEFAULT_OPTIONS=grp:alt_shift_toggle\n')
            old.write_text('XKB_DEFAULT_LAYOUT=de\n')
            subprocess.run(['sh', '-ec', script], check=True)
            self.assertIn('cz,us', target.read_text())
            self.assertFalse(marker.exists())

    def test_vulkan_selection_and_fallback(self):
        cases = [
            ({}, ['probe', 'zink'], 0),
            ({'PROBE_FAIL': '1'}, ['probe', 'gles'], 0),
            ({'INIT_FAIL': '1'}, ['probe', 'zink', 'gles'], 0),
            ({'SESSION_FAIL': '1'}, ['probe', 'zink'], 7),
            ({'UFLINUX_PILA_RENDERER': 'gles'}, ['gles'], 0),
            ({'LIBGL_ALWAYS_SOFTWARE': '1'}, ['gles'], 0),
            ({'MESA_LOADER_DRIVER_OVERRIDE': 'iris'}, ['iris'], 0),
            ({'UFLINUX_RDS_SESSION': '1'}, ['gles'], 0),
            ({'UFLINUX_RDS_SESSION': '1', 'WAYLAND_SOCKET': '3'}, ['gles'], 0),
        ]
        for extra, calls, status in cases:
            with self.subTest(extra=extra), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                for name, body in {
                    'uflinux-settingsctl': 'exit 0',
                    'probe': 'echo probe; test -z "$PROBE_FAIL"',
                    'pila': """
if [ "$1" = --check-config ]; then exit 0; fi
test "$$" = "$UFLINUX_COMPOSITOR_PID" || exit 99
echo "${MESA_LOADER_DRIVER_OVERRIDE:-gles}"
if [ -n "$UFLINUX_PILA_ZINK" ]; then
    if [ -n "$INIT_FAIL" ]; then exit 2; fi
    touch "$XDG_RUNTIME_DIR/uflinux-compositor-ready"
    if [ -n "$SESSION_FAIL" ]; then exit 7; fi
fi
""",
                }.items():
                    script = root / name
                    script.write_text('#!/bin/sh\n' + body + '\n')
                    script.chmod(0o755)
                (root / 'uflinux-compositor-ready').touch()
                launcher = WRAPPER.read_text().replace('/usr/lib/dri/zink_dri.so', '/dev/null')
                launcher = launcher.replace('/usr/libexec/pila-vulkan-probe', str(root / 'probe'))
                env = dict(PATH=directory + ':/usr/bin:/bin', HOME=directory, XDG_RUNTIME_DIR=directory, **extra)
                result = subprocess.run(['sh', '-c', launcher], env=env, text=True, capture_output=True)
                self.assertEqual(result.returncode, status, result.stderr)
                self.assertEqual(result.stdout.splitlines(), calls)

    def test_backend_and_supervisor(self):
        for extra, backend in [({}, 'udev'), ({'UFLINUX_RDS_SESSION':'1'}, 'headless'),
                               ({'UFLINUX_RDS_SESSION':'1', 'WAYLAND_SOCKET':'3'}, 'winit')]:
            with tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                for name, body in [('uflinux-settingsctl','exit 0'),('pila',
                        'test "$1" = --check-config && exit 0\ntest "$$" = "$UFLINUX_COMPOSITOR_PID" || exit 1\necho "$@"')]:
                    script = root / name
                    script.write_text('#!/bin/sh\n' + body + '\n')
                    script.chmod(0o755)
                env = dict(PATH=directory + ':/usr/bin:/bin', HOME=directory, XDG_RUNTIME_DIR=directory, **extra)
                args = subprocess.check_output(['sh', WRAPPER], env=env, text=True)
                self.assertIn('--backend ' + backend, args)
                self.assertIn('--command /usr/libexec/uflinux-autostart', args)

class GreeterInputTests(unittest.TestCase):
    def test_live_and_installed_greeters_allow_late_input_devices(self):
        for name in ('greetd-installed.toml', 'greetd-live.toml'):
            with self.subTest(config=name), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                launcher = root / 'dbus-run-session'
                launcher.write_text('#!' + sys.executable + '\n' + '''import json, os, sys
print(json.dumps([os.environ.get('WLR_LIBINPUT_NO_DEVICES'), sys.argv[1:]]))
''')
                launcher.chmod(0o755)
                config = tomllib.loads((WRAPPER.parent / name).read_text())
                command = shlex.split(config['default_session']['command'])
                result = subprocess.check_output(command, text=True,
                    env=dict(os.environ, PATH=str(root) + os.pathsep + os.environ['PATH']))
                policy, args = json.loads(result)
                self.assertEqual(policy, '1')
                self.assertEqual(args[0], 'cage')
                self.assertEqual(args[-1], 'regreet')
