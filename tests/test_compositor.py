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
            ({}, ['gles'], 0),
            ({'NATIVE_FAIL': '75'}, ['gles', 'probe', 'zink'], 0),
            ({'NATIVE_FAIL': '75', 'PROBE_FAIL': '1'}, ['gles', 'probe', 'software'], 0),
            ({'NATIVE_FAIL': '75', 'ZINK_FAIL': '75'}, ['gles', 'probe', 'zink', 'software'], 0),
            ({'NATIVE_FAIL': '75', 'ZINK_FAIL': '1'}, ['gles', 'probe', 'zink'], 1),
            ({'NATIVE_FAIL': '1'}, ['gles'], 1),
            ({'NATIVE_FAIL': '75', 'PROBE_FAIL': '1', 'SOFTWARE_FAIL': '75'},
             ['gles', 'probe', 'software'], 75),
            ({'NATIVE_FAIL': '75', 'UFLINUX_PILA_RENDERER': 'gles', 'GSK_RENDERER': 'gl',
              'EXPECTED_GSK': 'gl'}, ['gles', 'software'], 0),
            ({'SESSION_FAIL': '75'}, ['gles'], 75),
            ({'SESSION_FAIL': '7'}, ['gles'], 7),
            ({'UFLINUX_PILA_RENDERER': 'gles', 'NATIVE_FAIL': '75'}, ['gles', 'software'], 0),
            ({'UFLINUX_PILA_RENDERER': 'zink'}, ['probe', 'zink'], 0),
            ({'UFLINUX_PILA_RENDERER': 'zink', 'ZINK_FAIL': '75'}, ['probe', 'zink', 'gles'], 0),
            ({'UFLINUX_PILA_RENDERER': 'zink', 'PROBE_FAIL': '1'}, ['probe', 'gles'], 0),
            ({'LIBGL_ALWAYS_SOFTWARE': '1'}, ['override'], 0),
            ({'GALLIUM_DRIVER': 'iris'}, ['override'], 0),
            ({'MESA_LOADER_DRIVER_OVERRIDE': 'iris'}, ['override'], 0),
            ({'SIMPLE_DRM': '1'}, ['software'], 0),
            ({'SIMPLE_DRM': '1', 'MIXED_DRM': '1'}, ['gles'], 0),
            ({'SIMPLE_DRM': '1', 'GALLIUM_DRIVER': 'softpipe'}, ['override'], 0),
            ({'POWERVR': '1'}, ['powervr'], 0),
            ({'RV2_FRAMEBUFFER': '1'}, ['software'], 0),
            ({'POWERVR': '1', 'POWERVR_FAIL': '75'}, ['powervr', 'software'], 0),
            ({'POWERVR': '1', 'SESSION_FAIL': '75'}, ['powervr'], 75),
            ({'POWERVR': '1', 'UFLINUX_PILA_RENDERER': 'gles'}, ['software'], 0),
            ({'UFLINUX_RDS_SESSION': '1'}, ['override'], 0),
            ({'UFLINUX_RDS_SESSION': '1', 'WAYLAND_SOCKET': '3'}, ['override'], 0),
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
if [ -n "$PVR_I_WANT_A_BROKEN_VULKAN_DRIVER" ]; then
    echo powervr
else
    echo "${UFLINUX_PILA_ATTEMPT:-override}"
fi
if [ -n "$SESSION_FAIL" ]; then
    touch "$XDG_RUNTIME_DIR/uflinux-compositor-ready"
    exit "$SESSION_FAIL"
fi
case "$UFLINUX_PILA_ATTEMPT" in
    gles) test -z "$MESA_LOADER_DRIVER_OVERRIDE$LIBGL_ALWAYS_SOFTWARE" || exit 98
          exit "${NATIVE_FAIL:-0}" ;;
    zink) if [ -n "$PVR_I_WANT_A_BROKEN_VULKAN_DRIVER" ]; then
              test "$VK_DRIVER_FILES" = "$HOME/powervr.json" && test "$GSK_RENDERER" = gl || exit 98
              test -z "$MESA_LOADER_DRIVER_OVERRIDE$GALLIUM_DRIVER" || exit 98
              exit "${POWERVR_FAIL:-0}"
          fi
          test "$MESA_LOADER_DRIVER_OVERRIDE" = zink && test "$UFLINUX_PILA_ZINK" = 1 || exit 98
          exit "${ZINK_FAIL:-0}" ;;
    software) if [ -n "$SIMPLE_DRM$POWERVR$RV2_FRAMEBUFFER" ]; then
                  test "$GALLIUM_DRIVER" = llvmpipe && test -z "$MESA_LOADER_DRIVER_OVERRIDE" || exit 98
              else
                  test "$MESA_LOADER_DRIVER_OVERRIDE" = kms_swrast || exit 98
              fi
              test -z "$UFLINUX_PILA_ZINK" || exit 98
              test "$GSK_RENDERER" = "${EXPECTED_GSK:-cairo}" || exit 98
              exit "${SOFTWARE_FAIL:-0}" ;;
esac
""",
                }.items():
                    script = root / name
                    script.write_text('#!/bin/sh\n' + body + '\n')
                    script.chmod(0o755)
                (root / 'uflinux-compositor-ready').touch()
                drm = root / 'drm'
                if 'POWERVR' in extra:
                    (root / 'powervr-render').touch()
                    (root / 'powervr.json').touch()
                if 'SIMPLE_DRM' in extra:
                    drivers = ['simple-framebuffer']
                    if 'MIXED_DRM' in extra:
                        drivers.append('amdgpu')
                    for index, driver in enumerate(drivers):
                        card = drm / f'card{index}'
                        (card / 'device').mkdir(parents=True)
                        (card / 'dev').touch()
                        (card / 'device/driver').symlink_to(f'../../../drivers/{driver}')
                graphics = (WRAPPER.parent / "uflinux-rv2-graphics").read_text()
                graphics = graphics.replace('/dev/dri/by-path/platform-7f700000.framebuffer-card',
                                            str(root / "framebuffer-card"))
                graphics = graphics.replace('/dev/dri/by-path/platform-cac00000.gpu-render',
                                            str(root / "powervr-render"))
                graphics = graphics.replace('/usr/share/uflinux/powervr/icd.json',
                                            str(root / "powervr.json"))
                graphics = graphics.replace('[ -c', '[ -f')
                helper = root / "uflinux-rv2-graphics"
                helper.write_text(graphics)
                if "POWERVR" in extra or "RV2_FRAMEBUFFER" in extra:
                    (root / "framebuffer-card").touch()
                launcher = WRAPPER.read_text().replace('/usr/lib/dri/zink_dri.so', '/dev/null')
                launcher = launcher.replace('/usr/libexec/pila-vulkan-probe', str(root / 'probe'))
                launcher = launcher.replace('/sys/class/drm', str(drm))
                launcher = launcher.replace('/usr/libexec/uflinux-rv2-graphics', str(helper))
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
                script = WRAPPER.read_text().replace('/usr/libexec/uflinux-rv2-graphics',
                                                     shlex.quote(str(WRAPPER.with_name('uflinux-rv2-graphics'))))
                args = subprocess.check_output(['sh', '-ec', script], env=env, text=True)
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
                command = shlex.split(config['default_session']['command'].replace(
                    '/usr/libexec/uflinux-rv2-graphics', shlex.quote(str(WRAPPER.parent / 'uflinux-rv2-graphics'))))
                result = subprocess.check_output(command, text=True,
                    env=dict(os.environ, PATH=str(root) + os.pathsep + os.environ['PATH']))
                policy, args = json.loads(result)
                self.assertEqual(policy, '1')
                self.assertEqual(args[0], 'cage')
                self.assertEqual(args[-2:], ['/usr/bin/uflinux-lockscreen', '--greeter'])
