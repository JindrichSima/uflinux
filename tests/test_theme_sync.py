"""Decoration updates run only when the managed output changes."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / 'aports/uflinux/uflinux-theme-sync'


class ThemeSync(unittest.TestCase):
    def test_scheme_change_and_personal_overrides(self):
        with tempfile.TemporaryDirectory() as home:
            root = Path(home)
            env = dict(os.environ, HOME=home, XDG_CONFIG_HOME=home, XDG_DATA_HOME=home,
                       XDG_DATA_DIRS=home, GTK_THEME='adw-gtk3-dark')
            for theme in ('adw-gtk3', 'adw-gtk3-dark'):
                css = root / 'themes' / theme / 'gtk-3.0/gtk.css'
                css.parent.mkdir(parents=True)
                css.touch()

            def run(scheme, expected):
                result = subprocess.run(['sh', SCRIPT, scheme], env=env, timeout=5)
                self.assertEqual(result.returncode, expected)

            override = root / 'labwc/themerc-override'
            run('prefer-dark', 10)
            self.assertIn('#303030', override.read_text())
            run('prefer-dark', 0)
            run('prefer-light', 10)
            self.assertIn('#ffffff', override.read_text())
            rc = root / 'labwc/rc.xml'
            rc.write_text('<labwc_config><theme><name>Custom</name></theme></labwc_config>')
            run('prefer-dark', 10)
            self.assertFalse(override.exists())
            rc.unlink()
            override.write_text('personal configuration')
            run('prefer-dark', 0)
            self.assertEqual(override.read_text(), 'personal configuration')
