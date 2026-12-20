"""Exercise the actual swayidle wrapper with controlled Wayland client stand-ins."""
import os
from pathlib import Path
import subprocess
import tempfile
import time
import unittest


WRAPPER = Path(__file__).resolve().parents[1] / "aports/uflinux/uflinux-lock"


class LockScreenTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.marker = self.root / "uflinux-locked"
        self.env = dict(os.environ, XDG_RUNTIME_DIR=directory.name, UFLINUX_RDS_MODE="",
                        PATH=directory.name + os.pathsep + os.environ["PATH"])
        # Keep the production absolute path independent of the test host.
        source = WRAPPER.read_text().replace("/usr/bin/uflinux-lockscreen", "./client")
        (self.root / "wrapper").write_text(source)
        self.command("notify-send", "touch notified")
        self.command("client", "exit 1")
        self.command("swaylock", "exit 1")

    def command(self, name, script):
        path = self.root / name
        path.write_text("#!/bin/sh\nset -eu\n" + script + "\n")
        path.chmod(0o700)

    def start(self):
        child = subprocess.Popen(["sh", "wrapper"], cwd=self.root, env=self.env,
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.addCleanup(child.wait, timeout=3)
        self.addCleanup((self.root / "release").touch)
        return child

    def wait_for(self, path, present=True):
        end = time.monotonic() + 3
        while path.exists() != present and time.monotonic() < end:
            time.sleep(.01)
        self.assertEqual(path.exists(), present, path)

    def test_waits_for_compositor_and_keeps_marker_until_unlock(self):
        self.command("client", """
test "$1" = --lock
touch started
while ! test -f release; do sleep .01; done
echo locked
while ! test -f unlock; do sleep .01; done
""")
        child = self.start()
        self.addCleanup((self.root / "unlock").touch)
        self.wait_for(self.root / "started")
        self.assertIsNone(child.poll())
        (self.root / "release").touch()
        self.assertEqual(child.wait(timeout=3), 0)
        self.assertTrue(self.marker.is_dir())
        (self.root / "unlock").touch()
        self.wait_for(self.marker, False)

    def test_replacement_before_and_after_readiness(self):
        self.command("swaylock", """
test "$1 $2" = "--ready-fd 3"
test -d uflinux-locked
echo >&3
touch fallback
while ! test -f release; do sleep .01; done
""")
        for ready in (False, True):
            with self.subTest(already_locked=ready):
                self.command("client", ("echo locked\n" if ready else "") + "exit 1")
                self.assertEqual(self.start().wait(timeout=3), 0)
                self.wait_for(self.root / "fallback")
                self.assertTrue(self.marker.is_dir())
                (self.root / "release").touch()
                self.wait_for(self.marker, False)
                for flag in ("release", "fallback"):
                    (self.root / flag).unlink()

    def test_both_fail_before_ready(self):
        self.assertNotEqual(self.start().wait(timeout=3), 0)
        self.assertFalse(self.marker.exists())
        self.assertTrue((self.root / "notified").exists())

    def test_remote_desktop_never_starts_a_locker(self):
        self.env["UFLINUX_RDS_MODE"] = "1280x720"
        self.command("client", "touch invoked")
        self.command("swaylock", "touch invoked")
        self.assertNotEqual(self.start().wait(timeout=3), 0)
        self.assertFalse((self.root / "invoked").exists())
        self.assertFalse(self.marker.exists())
