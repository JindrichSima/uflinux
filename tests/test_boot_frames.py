import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from boot_frames import describe


class BootFrames(unittest.TestCase):
    def test_black_and_coloured_frames(self):
        header = b'P6\n98 1\n255\n'
        black = bytes(98 * 3)
        self.assertTrue(describe(header + black)['black'])
        sample = describe(header + b'\x00\x80\xff' + black[3:-3] + b'\xff\xff\xff')
        self.assertEqual((sample['blue'], sample['white'], sample['black']), (1, 1, False))

    def test_short_scanout_rejected(self):
        with self.assertRaises(ValueError):
            describe(b'P6\n10 10\n255\nshort')
