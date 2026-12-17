import json
from pathlib import Path
import runpy
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'aports/uflinux'))
worker = runpy.run_path(str(ROOT / 'settings/oobe/data/uflinux-oobe-apply'))


class Driver(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))

    def test_require_compatible_display_controller_and_pc(self):
        devices = self.root / 'pci'
        gpu = devices / 'gpu'
        gpu.mkdir(parents=True)
        for field, value in dict(device='0x2204', vendor='0x10de', **{'class':'0x030000'}).items():
            (gpu / field).write_text(value)
        deny = self.root / 'deny'
        deny.write_text('1e01')
        supported = worker['supported_nvidia']
        self.assertTrue(supported('x86_64', devices, deny))
        self.assertFalse(supported('aarch64', devices, deny))
        deny.write_text('2204')
        self.assertFalse(supported('x86_64', devices, deny))
        marker = self.root / 'device'
        check = worker['pc_driver']
        with patch.dict(check.__globals__, supported_nvidia=lambda arch: True):
            self.assertFalse(check('x86_64', marker))
            for device in ('vm', 'rpi', 'pc-xfs', 'pc-f2fs'):
                marker.write_text(device + '\n')
                self.assertEqual(check('x86_64', marker), device.startswith('pc-'))

    def test_failed_install_can_be_skipped_or_retried(self):
        journal = self.root / 'journal'
        progress = Mock()
        progress.retry.side_effect = [False, True]
        with patch('subprocess.run', side_effect=[OSError(), OSError(), None]):
            worker['setup_driver']({}, journal, progress)
            progress.send.assert_called_once_with('skipped', 'NVIDIA')
            self.assertFalse(journal.exists())
            worker['setup_driver']({}, journal, progress)
            self.assertTrue(json.loads(journal.read_text())['nvidia'])
