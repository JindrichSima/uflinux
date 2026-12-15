"""First-login defaults, without running a user session or opening a player."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile
import unittest
from xml.etree import ElementTree
from zipfile import ZipFile

PKG = Path(__file__).resolve().parents[1] / "aports/uflinux"


class DesktopDefaults(unittest.TestCase):
    def test_templates_are_portable_documents(self):
        with tempfile.TemporaryDirectory() as tmp:
            subprocess.run([sys.executable, PKG / "uflinux-templates.py", tmp], check=True)
            files = list(Path(tmp).glob("blank.*"))
            self.assertEqual({f.suffix for f in files},
                             {".md", ".txt", ".csv", ".html", ".json", ".sh", ".odt", ".ods", ".odp"})
            for file in files:
                self.assertFalse(os.access(file, os.X_OK))
                if file.suffix.startswith(".od"):
                    with ZipFile(file) as package:
                        self.assertEqual(package.namelist()[0], "mimetype")
                        ElementTree.fromstring(package.read("content.xml"))
                        ElementTree.fromstring(package.read("META-INF/manifest.xml"))

    def test_amberol_only_seeds_a_new_queue_once(self):
        script = (PKG / "uflinux-amberol").read_text().replace(
            'exec /usr/bin/amberol "$@"', 'printf "%s" "$*"')
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp)
            marker = home / ".uflinux-amberol-first"
            music = home / "My Music"
            music.mkdir()
            # dash rejects hyphens in function names. Put the mock on PATH
            # so the launcher resolves the same executable name on every shell.
            lookup = home / "xdg-user-dir"
            lookup.write_text('#!/bin/sh\necho "$HOME/My Music"\n')
            lookup.chmod(0o755)
            env = dict(os.environ, HOME=tmp, XDG_CACHE_HOME=str(home / "cache"),
                       PATH=tmp + os.pathsep + os.environ["PATH"])

            def launch(*args):
                return subprocess.check_output(
                    ["sh", "-c", script, "test", *args], text=True, env=env)

            self.assertEqual(launch(), "")
            marker.touch()
            self.assertEqual(launch(), str(music))
            self.assertEqual(launch(), "")
            marker.touch()
            self.assertEqual(launch("song.opus"), "song.opus")
            self.assertEqual(launch(), "")
            marker.touch()
            queue = home / "cache/amberol/playlists/current.pls"
            queue.parent.mkdir(parents=True)
            queue.touch()
            self.assertEqual(launch(), "")

    def test_media_and_credits(self):
        notice = (PKG / "samples-NOTICE").read_text()
        for name, signature in [("ColdWarm.webp", b"WEBP"), ("Road.webp", b"WEBP"),
                                ("Carefree.opus", b"OpusHead"), ("DreamCulture.opus", b"OpusHead"),
                                ("BellevueCanyon.mp4", b"avc1")]:
            with (PKG / name).open("rb") as stream:
                self.assertIn(signature, stream.read(65536))
            self.assertIn(Path(name).stem, notice.replace(" ", ""))
        for license in ("CC0-1.0", "CC-BY-4.0"):
            self.assertTrue((PKG / (license + ".txt")).is_file())
