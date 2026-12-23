"""Regression tests for the one-time transfer from the legacy signed feed."""
from copy import deepcopy
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

REPOSITORY = Path(__file__).resolve().parents[1] / "repository"
sys.path.insert(0, str(REPOSITORY))

import feed
import publish
from server import activate


def package(name, version, arch, project, origin=None):
    return {"name": name, "version": version, "arch": arch,
            "project": project, "origin": origin or name}


def snapshot(records, *, extra=False):
    versions = {project: {"epoch": 5, "revision": "previous"} for project in feed.LEGACY_PROJECTS}
    if extra:
        versions[feed.APPS_EXTRA] = {"epoch": 6, "revision": "first"}
    return {
        "versions": versions,
        "catalog": {arch: {feed.filename(item): item for item in rows} for arch, rows in records.items()},
        "files": {f"{arch}/{feed.filename(item)}": [item["project"], item["version"]]
                  for arch, rows in records.items() for item in rows},
    }


class AppsExtraPublicationTests(unittest.TestCase):
    def setUp(self):
        old = {}
        new = {}
        for arch in feed.ARCHES:
            existing = [package("uflinux-files", "1.0-r0", arch, "apps"),
                        package("uflinux-release", "0.3.4-r0", arch, "uflinux")]
            old[arch] = existing + [package(name, "0.2.41-r0", arch, "apps", "horizonmc")
                                    for name in sorted(feed.HORIZON_PACKAGES)]
            new[arch] = existing + [package(origin, "1.0-r0" if origin != "horizonmc" else "0.2.41-r1",
                                           arch, feed.APPS_EXTRA)
                                    for origin in sorted(feed.EXTRA_APP_ORIGINS)]
            new[arch].append(package("horizonmc-client", "0.2.41-r1", arch, feed.APPS_EXTRA, "horizonmc"))
        self.old = snapshot(old)
        self.new = snapshot(new, extra=True)

    def test_https_retries_a_signed_manifest_before_first_extra_release(self):
        expected = dict(self.new, project=feed.APPS_EXTRA, id="first")
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(publish.urllib.request, "urlopen") as fetch, \
                patch.object(publish, "verify_manifest", side_effect=[self.old, self.new]), \
                patch.object(publish.time, "sleep") as sleep:
            root = Path(tmp)
            fetch.return_value.__enter__.return_value.read.return_value = b"index"
            for arch in feed.ARCHES:
                (root / arch).mkdir()
                path = root / arch / "Packages.adb"
                path.write_bytes(b"index")
                self.new["files"][f"{arch}/Packages.adb"] = ["index", feed.sha(path)]
            publish.check_https(root, root, expected)
            sleep.assert_called_once()
            self.assertIn("?snapshot=first&attempt=1", fetch.call_args_list[2].args[0])

    def test_only_apps_extra_can_transfer_horizon_and_start_its_revision(self):
        horizon = self.old["catalog"]["x86_64"]["horizonmc-client-0.2.41-r0.apk"]
        self.assertEqual(feed.owner(horizon), "apps")
        self.assertEqual(feed.owner(horizon, extras_active=True), feed.APPS_EXTRA)
        self.assertFalse(activate.verify_transition(self.old, deepcopy(self.old), "kernel"))
        self.assertTrue(activate.verify_transition(self.old, self.new, feed.APPS_EXTRA))
        with self.assertRaisesRegex(ValueError, "invalid projects"):
            activate.verify_transition(self.old, self.new, "kernel")
        with self.assertRaisesRegex(ValueError, "invalid projects"):
            activate.verify_transition(self.new, self.old, "apps")

    def test_foreign_change_is_rejected_even_during_migration(self):
        self.new["files"].pop("x86_64/uflinux-files-1.0-r0.apk")
        with self.assertRaisesRegex(ValueError, "foreign changes"):
            activate.verify_transition(self.old, self.new, feed.APPS_EXTRA)

    def test_first_publication_requires_all_apps_and_a_horizon_upgrade(self):
        with patch.object(feed.sp, "check_output", return_value=">\n"):
            activate.verify_extras(self.old, self.new["catalog"], self.new["files"], True)
        with patch.object(feed.sp, "check_output", return_value="=\n"):
            with self.assertRaisesRegex(ValueError, "Horizon handoff must be an upgrade"):
                activate.verify_extras(self.old, self.new["catalog"], self.new["files"], True)
        self.new["catalog"]["ppc64le"].pop("horizonmc-client-0.2.41-r1.apk")
        with self.assertRaisesRegex(ValueError, "horizonmc components differ"):
            activate.verify_extras(self.old, self.new["catalog"], self.new["files"], True)

    def test_later_release_cannot_remove_an_architecture_of_an_extra(self):
        update = deepcopy(self.new)
        path = "riscv64/photocraft-1.0-r0.apk"
        update["files"].pop(path)
        update["catalog"]["riscv64"].pop(path.split("/", 1)[1])
        self.assertFalse(activate.verify_transition(self.new, update, feed.APPS_EXTRA))
        with self.assertRaisesRegex(ValueError, "riscv64 missing native photocraft"):
            activate.verify_extras(self.new, update["catalog"], update["files"], False)

    def test_existing_apps_job_can_finish_after_the_handoff(self):
        arch = "x86_64"
        new_files = package("uflinux-files", "1.1-r0", arch, "apps")
        stale_horizon = package("horizonmc", "0.2.41-r0", arch, "apps")
        with tempfile.TemporaryDirectory() as work:
            root = Path(work) / "merge"
            fresh = Path(work) / "fresh"
            for base in (root, fresh):
                (base / arch).mkdir(parents=True)
            for name in self.new["catalog"][arch]:
                (root / arch / name).write_text("live")
            for item in (new_files, stale_horizon):
                (fresh / arch / feed.filename(item)).write_text("incoming")
            with patch.object(publish, "index", return_value={"packages": [new_files, stale_horizon]}):
                publish.merge(root, None, "apps", fresh, self.new)
            self.assertEqual((root / arch / "horizonmc-0.2.41-r1.apk").read_text(), "live")
            self.assertFalse((root / arch / feed.filename(stale_horizon)).exists())
            self.assertEqual((root / arch / feed.filename(new_files)).read_text(), "incoming")

    def test_stale_base_reports_conflict_without_activating(self):
        with tempfile.TemporaryDirectory() as work:
            live = Path(work) / "live"
            (live / "current").mkdir(parents=True)
            manifest = {"id": "job", "project": "apps-extra", "base": "stale"}
            with (patch.object(activate, "LIVE", live),
                  patch.object(activate, "copy_regular"),
                  patch.object(activate, "verify_manifest", side_effect=[manifest, {"id": "newer"}])):
                self.assertEqual(activate.activate("apps-extra", "job", Path(work)), "conflict")
