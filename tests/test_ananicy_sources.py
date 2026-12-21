"""Keep release selection fresh and replay inputs immutable within a build."""
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import ananicy_sources as sources


class AnanicySourcesTests(unittest.TestCase):
    def test_package_version_changes_with_either_upstream_release(self):
        manifest = {
            sources.DAEMON: {"version": "1.2.0", "tag": "v1.2.0", "commit": "a" * 40, "sha512": "a" * 128},
            sources.RULES: {"version": "1.1.50", "tag": "1.1.50", "commit": "b" * 40, "sha512": "b" * 128},
        }
        self.assertEqual(sources.package_version(manifest), "1.2.0.1.1.50")
        manifest[sources.RULES].update(version="1.1.51", tag="1.1.51")
        self.assertEqual(sources.package_version(manifest), "1.2.0.1.1.51")
        manifest[sources.DAEMON].update(version="1.3.0", tag="v1.3.0")
        self.assertEqual(sources.package_version(manifest), "1.3.0.1.1.51")

    @patch.object(sources, "release_response")
    def test_selects_first_published_stable_release(self, response):
        commit = "b" * 40
        response.return_value = [
            {"tag_name": "v3.0.0", "upcoming_release": True},
            {"tag_name": "v2.1.0-rc1"},
            {"tag_name": "v2.0.1", "commit": {"id": commit}},
            {"tag_name": "v2.0.0"},
        ]
        self.assertEqual(sources.latest_release("ananicy-cpp"), ("v2.0.1", commit))
        response.return_value = {"tag_name": "4.0.0", "prerelease": False}
        self.assertEqual(sources.latest_release("cachyos-ananicy-rules"), ("4.0.0", None))
        response.return_value = {"tag_name": "4.0.0", "prerelease": True}
        with self.assertRaisesRegex(ValueError, "No stable release"):
            sources.latest_release("cachyos-ananicy-rules")

    def test_fresh_resolution_picks_up_new_release_but_old_bundle_can_be_replayed(self):
        def archive(origin, tag, _commit, directory):
            path = directory / "source.tar.gz"
            path.write_bytes((origin + tag).encode())
            return path, {"tag": tag, "version": tag.removeprefix("v"), "commit": "a" * 40,
                          "sha512": sources.checksum(path)}

        with (tempfile.TemporaryDirectory() as work,
              patch.object(sources, "latest_release", side_effect=[("v1.1.0", None), ("2.5.0", None),
                                                                 ("v1.2.0", None), ("2.6.0", None)]),
              patch.object(sources, "fetch_archive", side_effect=archive)):
            root = Path(work)
            before = sources.resolve(root / "first")
            after = sources.resolve(root / "second")
            self.assertEqual(after["ananicy-cpp"]["version"], "1.2.0")
            self.assertEqual(after["cachyos-ananicy-rules"]["version"], "2.6.0")
            self.assertEqual(sources.read_bundle(root / "first"), before)
            (root / "second" / (after["ananicy-cpp"]["sha512"] + ".tar.gz")).write_bytes(b"corrupt")
            with self.assertRaisesRegex(ValueError, "checksum mismatch"):
                sources.read_bundle(root / "second")

    @patch.object(sources, "latest_release", side_effect=OSError("upstream unreachable"))
    def test_resolution_reports_upstream_failure_without_reusing_an_old_manifest(self, _latest):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            (root / sources.MANIFEST).write_text(json.dumps({"previous": True}))
            with self.assertRaisesRegex(RuntimeError, "ananicy-cpp.*upstream unreachable"):
                sources.resolve(root)
