"""Exercise release manifest generation with an ephemeral P-384 key."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import bootstrap_assets as assets


class BootstrapAssetsTests(unittest.TestCase):
    def test_signed_manifest_covers_every_client_and_public_key(self):
        with tempfile.TemporaryDirectory() as tmp:
            repository = Path(tmp)
            output = repository / "bootstrap"
            private = subprocess.check_output(["openssl", "genpkey", "-algorithm", "EC",
                                               "-pkeyopt", "ec_paramgen_curve:secp384r1"])
            public = repository / assets.apk3.KEY
            subprocess.run(["openssl", "pkey", "-pubout", "-out", public], input=private, check=True)

            def client(repo, arch, path):
                self.assertEqual(repo, repository)
                path.write_text(arch)

            with patch.dict(os.environ, APK_SIGNING_PRIVATE_KEY=private.decode()), \
                    patch.object(assets, "extract_client", client), \
                    patch.object(assets.apk3, "FINGERPRINT", assets.sha(public)):
                assets.export(repository, output)
            manifest = output / "apk-tools.SHA256SUMS"
            names = [line.split()[1] for line in manifest.read_text().splitlines()]
            self.assertCountEqual(names, [public.name] + [f"apk.static-{a}" for a in assets.ARCHES])
            subprocess.run(["sha256sum", "-c", manifest], cwd=output, check=True)
            self.assertEqual(set(names) | {manifest.name, manifest.name + ".sig"},
                             {path.name for path in output.iterdir()})
