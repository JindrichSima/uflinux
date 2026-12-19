"""Check autostart, the lightweight Rust supervisor and the desktop fallback."""
import tomllib
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]
AUTOSTART = ROOT / 'aports/uflinux/uflinux-autostart'
RECIPE = ROOT / 'aports/uflinux-settings/APKBUILD'
MAIN = ROOT / 'settings/desktop/src/main.rs'
SUPERVISOR = ROOT / 'settings/desktop/src/supervisor.rs'
LEGACY = ROOT / 'settings/desktop/data/uflinux-desktop-supervisor'


class DesktopSupervisorTests(unittest.TestCase):
    def test_the_script_is_not_brought_back(self):
        self.assertFalse(LEGACY.exists(), 'the shell supervisor was replaced by --supervise')
        self.assertNotIn('uflinux-desktop-supervisor', RECIPE.read_text(),
                         'the recipe packages a supervisor that no longer exists')

    def test_the_session_uses_the_supervisor(self):
        autostart = AUTOSTART.read_text()
        lines = [line for line in autostart.splitlines() if line.startswith('uflinux-desktop --supervise')]
        self.assertEqual(len(lines), 1, 'the session starts the desktop exactly once')
        self.assertTrue(lines[0].endswith('&'), 'the supervised desktop must not block the session')
        # A crash loop is invisible unless the supervisor reports it somewhere.
        self.assertIn('2>>"$XDG_RUNTIME_DIR/uflinux-desktop.log"', lines[0],
                      'the supervisor reports restarts into the session log')
        # Supervision must not hold the session open past logout.
        self.assertIn('wait', autostart)

    def test_helper_has_no_gui_dependencies(self):
        manifest = ROOT / 'settings/supervisor/Cargo.toml'
        dependencies = tomllib.loads(manifest.read_text())['dependencies']
        self.assertEqual(set(dependencies), {'libc'})
        self.assertIn('program.with_file_name("uflinux-supervisor")', SUPERVISOR.read_text())
        self.assertIn('uflinux_supervisor::run(', SUPERVISOR.read_text())
        recipe = RECIPE.read_text()
        self.assertIn('install -Dm755 "$target/uflinux-supervisor" "$pkgdir/usr/bin/uflinux-supervisor"', recipe)
        self.assertRegex(recipe, r'amove .*usr/bin/uflinux-supervisor')
        self.assertIn('--bin uflinux-supervisor', (ROOT / 'settings/scripts/pgo-build.sh').read_text())

    def test_supervision_runs_before_any_display_connection(self):
        main = MAIN.read_text()
        self.assertIn('mod supervisor;', main)
        body = main.split('fn main() {', 1)[1]
        self.assertLess(body.index('--supervise'), body.index('Taskbar::default()'),
                        'supervision initializes GTK or the taskbar first')
        self.assertIn('supervisor::run(None)', body)

    def test_supervision_is_reachable_from_the_packaged_binary(self):
        recipe = RECIPE.read_text()
        self.assertIn('install -Dm755 "$target/uflinux-desktop" "$pkgdir/usr/bin/uflinux-desktop"',
                      recipe)
        self.assertIn('amove usr/bin/uflinux-desktop', recipe,
                      'the desktop binary is not in the package the session runs')
        self.assertTrue(SUPERVISOR.is_file())


if __name__ == '__main__':
    unittest.main()
