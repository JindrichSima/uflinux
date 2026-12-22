"""Check the release package conversion without fetching external assets."""
from pathlib import Path
import json
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest
import unittest.mock
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import kernel_packages
from kernel_packages import CONFIG, describe


DRIVER_DIGEST = "sha256:" + "2" * 64
DRIVER_VERSION = "580.105.08-r1"


def release_document(tag="kernels-fixture", digest="sha256:" + "0" * 64, skip=(), blind=(),
                     no_modules=(), no_driver=()):
    """A release document shaped like the GitHub API answer for our targets."""
    assets = []
    for targets in CONFIG["targets"].values():
        for target in targets:
            if target in skip:
                continue
            for name in (f"linux-uflinux-{target}-1.0-r1.apk",
                         f"linux-uflinux-{target}-modules-1.0-r1.apk"):
                if target in no_modules and name.endswith("-modules-1.0-r1.apk"):
                    continue
                assets.append({"name": name, "digest": "" if target in blind else digest})
            driver = CONFIG.get("driver", {}).get(target)
            # A driver is versioned by the driver, not by the kernel, and it is
            # the part of a flavour that can fail on its own.
            if driver and target not in no_driver:
                assets.append({"name": driver + DRIVER_VERSION + ".apk",
                               "digest": "" if target in blind else DRIVER_DIGEST})
    # GitHub serves the assets sorted by name, but a release that did not would
    # still have to resolve to the same packages.
    return {"tag_name": tag, "assets": list(reversed(assets))}


class KernelResolutionTests(unittest.TestCase):
    def test_every_required_target_comes_from_the_release(self):
        index = describe(release_document())
        self.assertEqual(index["tag"], "kernels-fixture")
        self.assertEqual(index["base"],
                         "https://github.com/UFlinux-project/kernel/releases/download/kernels-fixture")
        self.assertEqual(index["key"], CONFIG["key"])
        self.assertEqual({arch: sorted(targets) for arch, targets in index["packages"].items()},
                         {arch: sorted(targets) for arch, targets in CONFIG["targets"].items()})
        for targets in index["packages"].values():
            for target, item in targets.items():
                self.assertEqual(item["name"], f"linux-uflinux-{target}-1.0-r1.apk")
                self.assertEqual(item["sha256"], "0" * 64)
                self.assertEqual(item["modules"]["name"],
                                 f"linux-uflinux-{target}-modules-1.0-r1.apk")
                self.assertEqual(item["modules"]["sha256"], "0" * 64)
                driver = CONFIG.get("driver", {}).get(target)
                self.assertEqual(sorted(item), sorted(["name", "sha256", "modules"]
                                                      + (["nvidia"] if driver else [])))
                if driver:
                    self.assertEqual(item["nvidia"]["name"], driver + DRIVER_VERSION + ".apk")
                    self.assertEqual(item["nvidia"]["sha256"], "2" * 64)

    def test_a_driver_package_is_not_mistaken_for_its_own_kernel(self):
        # The driver of a flavour is named after that flavour, so its asset also
        # starts with the kernel's prefix and is only told apart by the version.
        index = describe(release_document())
        item = index["packages"]["x86_64"]["nvidia"]
        self.assertEqual(item["name"], "linux-uflinux-nvidia-1.0-r1.apk")
        self.assertEqual(item["modules"]["name"], "linux-uflinux-nvidia-modules-1.0-r1.apk")
        self.assertEqual(item["nvidia"]["name"],
                         "linux-uflinux-nvidia-nvidia-open-" + DRIVER_VERSION + ".apk")

    def test_a_release_whose_driver_build_failed_still_resolves(self):
        index = describe(release_document(no_driver=("nvidia",)))
        item = index["packages"]["x86_64"]["nvidia"]
        self.assertEqual(sorted(item), ["modules", "name", "sha256"])
        self.assertEqual({arch: sorted(targets) for arch, targets in index["packages"].items()},
                         {arch: sorted(targets) for arch, targets in CONFIG["targets"].items()})

    def test_a_release_without_a_required_target_is_refused(self):
        with self.assertRaisesRegex(RuntimeError, "no aarch64/rpi package"):
            describe(release_document(skip=("rpi",)))

    def test_a_release_without_the_modules_package_is_refused(self):
        with self.assertRaisesRegex(RuntimeError, "no aarch64/rpi modules package"):
            describe(release_document(no_modules=("rpi",)))

    def test_live_kernel_is_a_configured_target_on_every_architecture(self):
        for arch, targets in CONFIG["targets"].items():
            self.assertIn(arch, targets)
            self.assertEqual(kernel_packages.live_flavor(arch), "uflinux-" + arch)

    def test_old_releases_can_omit_ppc64le_but_new_packages_need_both_halves(self):
        self.assertNotIn("ppc64le", describe(release_document(skip=("ppc64le",)))["packages"])
        with self.assertRaisesRegex(RuntimeError, "no ppc64le/ppc64le modules package"):
            describe(release_document(no_modules=("ppc64le",)))

    def test_nvdriver_can_be_absent_and_a_published_stack_must_be_complete(self):
        old = describe(release_document(skip=("nvdriver",)))
        self.assertNotIn("nvdriver", old["packages"]["x86_64"])
        release = release_document()
        names = CONFIG["optional"]["nvdriver"]
        bundle = [{"name": f"{package}-0.4.0-r7.apk", "digest": DRIVER_DIGEST}
                  for package in names]
        self.assertNotIn("driver_assets", describe(release)["packages"]["x86_64"]["nvdriver"])
        release["assets"].extend(bundle)
        index = describe(release)["packages"]["x86_64"]["nvdriver"]
        self.assertEqual(list(index["driver_assets"]), names)
        self.assertEqual(dict(kernel_packages.kernel_assets("nvdriver", index))["uflinux-nvdriver"]["name"],
                         "uflinux-nvdriver-0.4.0-r7.apk")
        release["assets"].pop()
        with self.assertRaisesRegex(RuntimeError, "incomplete nvdriver driver stack"):
            describe(release)

    def test_a_release_without_a_digest_is_refused(self):
        with self.assertRaisesRegex(RuntimeError, "no checksum for linux-uflinux-rpi"):
            describe(release_document(blind=("rpi",)))


@unittest.skipUnless(shutil.which("zstd"), "zstd is required")
class KernelStagingTests(unittest.TestCase):
    """Every package a flavour publishes lands in the same repository index."""

    class Fake:
        def __init__(self, root):
            self.root = root
            self.cache = root / "cache"
            self.commands = []
            (self.root / "repo").mkdir(parents=True)

        def put_apps_keys(self):
            self.put("etc/apk/keys/" + kernel_packages.KEY, kernel_packages.KEY_FILE.read_text())

        def put(self, name, content, mode=0o644):
            path = self.root / name.lstrip("/")
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content)

        def chroot(self, *command, **kwargs):
            self.commands.append(command)

    def setUp(self):
        index = json.loads((Path(__file__).resolve().parent / "fixtures" /
                            "kernel-index.json").read_text())
        patcher = unittest.mock.patch.object(kernel_packages, "kernels", return_value=index)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.downloaded = []

        def download(url, expected, algorithm, path):
            self.downloaded.append(Path(path).name)
            payload = b"\x00" * 32 + b"\x06nobody\x00" + b"\x00" * 32
            contents = b"ADB.pckg" + struct.pack("<II", len(payload) + 8, 0) + payload
            Path(path).parent.mkdir(parents=True, exist_ok=True)
            Path(path).write_bytes(b"ADBc\x02\x09" + subprocess.run(
                ["zstd", "-q", "-c"], input=contents, capture_output=True, check=True).stdout)

        fetcher = unittest.mock.patch("builder.download_pinned", side_effect=download)
        fetcher.start()
        self.addCleanup(fetcher.stop)
        self.builder = self.Fake(Path(self.enterContext(tempfile.TemporaryDirectory())))

    def stage(self, targets=None):
        kernel_packages.stage_kernels(self.builder, "x86_64", self.builder.root / "repo", targets)
        return sorted(path.name for path in (self.builder.root / "repo").iterdir())

    def test_a_flavour_with_a_driver_stages_three_packages(self):
        self.assertEqual(self.stage(targets={"nvidia"}), [
            "linux-uflinux-nvidia-7.3.6-r14.apk",
            "linux-uflinux-nvidia-modules-7.3.6-r14.apk",
            "linux-uflinux-nvidia-nvidia-open-580.105.08-r14.apk"])

    def test_a_flavour_without_a_driver_stages_two_packages(self):
        self.assertEqual(self.stage(targets={"x86_64"}), [
            "linux-uflinux-x86_64-7.3.6-r14.apk",
            "linux-uflinux-x86_64-modules-7.3.6-r14.apk"])

    def test_the_whole_architecture_is_staged_into_one_index(self):
        staged = self.stage()
        self.assertEqual(len(staged), 7)
        self.assertEqual(sorted(self.downloaded), staged)
        index = ["/repo/" + name for name in self.downloaded]
        self.assertIn(("apk", "mkndx", "--compression", "zstd:9", "--sign-key", "/var/lib/uflinux/keys/uflinux-2026.ec384",
                       "--output", "/repo/Packages.adb", *index), self.builder.commands)
        self.assertIn(("apk", "verify", *index), self.builder.commands)


    def test_release_bytes_are_not_rewritten(self):
        for name in self.stage():
            cached, = self.builder.cache.rglob(name)
            self.assertEqual((self.builder.root / "repo" / name).read_bytes(), cached.read_bytes())

    def test_deflate_and_wrong_level_are_refused(self):
        import apk3
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "kernel.apk"
            for prefix in (b"ADBd", b"ADBc\\x02\\x06", b"\\x1f\\x8b"):
                path.write_bytes(prefix + apk3.MAGIC[6:])
                with self.assertRaises(ValueError):
                    apk3.require(path)
