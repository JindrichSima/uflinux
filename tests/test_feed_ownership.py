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

    def test_nvdriver_stack_belongs_to_the_kernel_feed(self):
        stack = [{"name": name, "arch": "x86_64", "version": "0.4.0-r7"}
                 for name in sorted(feed.NVDRIVER_STACK | feed.NVDRIVER_KERNEL)]
        for item in stack:
            self.assertEqual(feed.owner(item), "kernel")
        self.assertEqual(feed.nvdriver_packages("x86_64", stack), feed.NVDRIVER_STACK | feed.NVDRIVER_KERNEL)
        with self.assertRaisesRegex(ValueError, "incomplete NVDRIVER"):
            feed.nvdriver_packages("x86_64", stack[:-1])
        with self.assertRaisesRegex(ValueError, "wrong NVDRIVER architecture"):
            feed.nvdriver_packages("aarch64", stack)
