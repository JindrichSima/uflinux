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
    def test_default_and_pipewire_launch(self):
        with tempfile.TemporaryDirectory() as directory:
            script = WRAPPER.read_text().replace('/usr/libexec/uflinux-rv2-graphics',
                shlex.quote(str(WRAPPER.with_name('uflinux-rv2-graphics'))))
            script = script.replace('/usr/bin/uflinux-compositor', '/bin/echo')
            for extra, args in [
                    ({}, '--wayland --role=desktop'),
                    (dict(UFLINUX_RDS_SESSION='1', UFLINUX_RDS_TRANSPORT='pipewire',
                          UFLINUX_RDS_MODE='1280x720@60'), '--headless --virtual-monitor 1280x720@60 --role=rds')]:
                env = dict(PATH='/usr/bin:/bin', HOME=directory, XDG_RUNTIME_DIR=directory, **extra)
                actual = subprocess.check_output(['sh', '-ec', script], env=env, text=True)
                self.assertEqual(actual.strip(), args + ' -- /usr/libexec/uflinux-autostart')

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
            ({}, ['native'], 0),
            ({'NATIVE_FAIL': '75'}, ['native', 'zink'], 0),
            ({'NATIVE_FAIL': '75', 'NO_VULKAN': '1'}, ['native', 'software'], 0),
            ({'NATIVE_FAIL': '75', 'ZINK_FAIL': '75'}, ['native', 'zink', 'software'], 0),
            ({'NATIVE_FAIL': '75', 'ZINK_FAIL': '1'}, ['native', 'zink'], 1),
            ({'NATIVE_FAIL': '7'}, ['native'], 7),
            ({'NATIVE_FAIL': '75', 'NO_VULKAN': '1', 'SOFTWARE_FAIL': '75'},
             ['native', 'software'], 75),
            ({'LIBGL_ALWAYS_SOFTWARE': '1'}, ['software'], 0),
            ({'GALLIUM_DRIVER': 'iris'}, ['override'], 0),
            ({'MESA_LOADER_DRIVER_OVERRIDE': 'iris'}, ['override'], 0),
            ({'SIMPLE_DRM': '1'}, ['software'], 0),
            ({'SIMPLE_DRM': '1', 'MIXED_DRM': '1'}, ['native'], 0),
            ({'SIMPLE_DRM': '1', 'GALLIUM_DRIVER': 'softpipe'}, ['override'], 0),
            ({'POWERVR': '1'}, ['powervr'], 0),
            ({'RV2_FRAMEBUFFER': '1'}, ['software'], 0),
            ({'POWERVR': '1', 'POWERVR_FAIL': '75'}, ['powervr', 'software'], 0),
        ]
        for extra, calls, status in cases:
            with self.subTest(extra=extra), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                script = root / 'compositor'
                script.write_text("""#!/bin/sh
test "$1" = --wayland && test "$2" = --role=desktop || exit 99
if [ "$LIBGL_ALWAYS_SOFTWARE" = 1 ]; then
    echo software
    exit "${SOFTWARE_FAIL:-0}"
elif [ "$PVR_I_WANT_A_BROKEN_VULKAN_DRIVER" = 1 ]; then
    test "$VK_DRIVER_FILES" = "$HOME/powervr.json" && test "$GSK_RENDERER" = gl || exit 98
    echo powervr
    exit "${POWERVR_FAIL:-0}"
elif [ "$MESA_LOADER_DRIVER_OVERRIDE" = zink ]; then
    echo zink
    exit "${ZINK_FAIL:-0}"
elif [ -n "$GALLIUM_DRIVER$MESA_LOADER_DRIVER_OVERRIDE" ]; then
    echo override
else
    echo native
    exit "${NATIVE_FAIL:-0}"
fi
""")
                script.chmod(0o755)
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
                launcher = launcher.replace('/usr/bin/uflinux-compositor', str(script))
                launcher = launcher.replace('/usr/share/vulkan/icd.d', directory + ('/missing' if 'NO_VULKAN' in extra else ''))
                launcher = launcher.replace('/sys/class/drm', str(drm))
                launcher = launcher.replace('/usr/libexec/uflinux-rv2-graphics', str(helper))
                env = dict(PATH=directory + ':/usr/bin:/bin', HOME=directory, XDG_RUNTIME_DIR=directory, **extra)
                result = subprocess.run(['sh', '-c', launcher], env=env, text=True, capture_output=True)
                self.assertEqual(result.returncode, status, result.stderr)
                self.assertEqual(result.stdout.splitlines(), calls)

    def test_live_and_installed_greeters_use_wayland_only(self):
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
                self.assertIsNone(policy)
                self.assertEqual(args[:-2], ['/usr/bin/uflinux-compositor', '--wayland', '--no-x11', '--role=greeter', '--'])
                self.assertEqual(args[-2:], ['/usr/bin/uflinux-lockscreen', '--greeter'])
