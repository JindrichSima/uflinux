"""Bluetooth activation tests with isolated sysfs, runlevels and mocked services."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / "aports/uflinux"


class BluetoothPolicy(unittest.TestCase):
    def setUp(self):
        tree = tempfile.TemporaryDirectory()
        self.addCleanup(tree.cleanup)
        self.root = Path(tree.name)
        for directory in ("run", "etc/uflinux", "sys/class/bluetooth", "sbin"):
            (self.root / directory).mkdir(parents=True)
        for command in ["rc-service", "rfkill", "apk"]:
            path = self.root / "sbin" / command
            path.write_text('#!/bin/sh\necho "$@" >> "$LOG"\n[ "$1" != version ] || echo "$COMPARE"\n')
            path.chmod(0o755)
        self.adapter = self.root / "sys/class/bluetooth/hci0"
        self.flag = self.root / "etc/uflinux/bluetooth-enabled"
        self.log = self.root / "log"
        self.log.touch()

    def invoke(self, script, *args, compare="<"):
        text = (PACKAGE / script).read_text()
        for path in ("/sys/", "/etc/", "/sbin/rc-service", "/var/", "/run/"):
            text = text.replace(path, str(self.root) + path)
        self.log.write_text("")
        subprocess.run(["sh", "-c", text, script, *args], check=True,
                       env=dict(PATH=str(self.root / "sbin") + ":" + os.defpath,
                                LOG=str(self.log), COMPARE=compare))
        return self.log.read_text().splitlines()

    def test_hotplug(self):
        script = "uflinux-bluetooth-hotplug"
        self.adapter.mkdir()
        self.assertEqual(self.invoke(script, "sync"), [])
        self.assertIn("--ifnotstarted bluetooth start", self.invoke(script, "enable"))
        self.assertTrue(self.flag.exists())
        self.adapter.rmdir()
        self.assertEqual(self.invoke(script, "sync"), ["--ifstarted bluetooth stop"])
        self.assertTrue(self.flag.exists())
        self.adapter.mkdir()
        self.assertEqual(self.invoke(script, "sync"), ["--ifnotstarted bluetooth start"])
        self.assertIn("--ifstarted bluetooth stop", self.invoke(script, "disable"))
        self.assertFalse(self.flag.exists())
        self.assertEqual(self.invoke(script, "sync"), [])
        self.adapter.rmdir()
        with self.assertRaises(subprocess.CalledProcessError):
            self.invoke(script, "enable")

    def test_upgrade_requires_a_bond_and_never_undoes_opt_out(self):
        hook = self.root / "etc/runlevels/default/uflinux-bluetooth"
        hook.parent.mkdir(parents=True)
        hook.touch()
        device = self.root / "var/lib/bluetooth/AB:CD/EF:01/info"
        device.parent.mkdir(parents=True)
        upgrade = "uflinux-defaults.post-upgrade"
        device.write_text("[General]\nName=Headphones\n")
        self.invoke(upgrade, "new", "old")
        self.assertFalse(self.flag.exists())
        device.write_text("[LongTermKey]\n")
        self.invoke(upgrade, "new", "old")
        self.assertTrue(self.flag.exists())
        self.flag.unlink()
        self.invoke(upgrade, "new", "old", compare="=")
        self.assertFalse(self.flag.exists())

    def test_packaging(self):
        recipe = (PACKAGE / "APKBUILD").read_text()
        for item in ("uflinux-lock", "uflinux-bluetooth-hotplug"):
            self.assertIn(f'"$pkgdir/usr/libexec/{item}"', recipe)
        profiles = json.loads((ROOT / "settings/data/bluetooth/devices.json").read_text())
        self.assertEqual(len(profiles), len({p["profile"] for p in profiles}))
        for profile in profiles:
            self.assertEqual(profile["version"], 1)
            self.assertTrue(all(profile["names"]))
            self.assertEqual(profile["helper"], "devices")
        self.assertIn('data/bluetooth/devices.json', (ROOT / 'aports/uflinux-settings/APKBUILD').read_text())
