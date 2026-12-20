"""Ownership rules must work while the live feed still predates new apps."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "repository"))
import feed


class FirmwareOwnershipTests(unittest.TestCase):
    def test_nouveau_is_an_optional_app_origin(self):
        name = "linux-firmware-nouveau"
        self.assertNotIn(name, feed.APPS)
        self.assertEqual(feed.owner({"name": name}), "apps")
        self.assertEqual(feed.owner({"name": name, "origin": name}), "apps")
        self.assertEqual(feed.owner({"name": "linux-firmware-other"}), "uflinux")
        self.assertEqual(feed.owner({"name": "linux-uflinux-x86_64"}), "kernel")
