"""Integrity of what a release publishes: the manifest's signature chain, the payload
digest recorded next to it, and what a damaged manifest does to the publisher.

There is no OCI image or ISO view in this checkout, so the digest round trip and the
truncated-JSON error path run against the publisher's own code: the signed manifest
every feed is published with, and the unsigned package digest the reproducibility
record compares a rebuilt package against.
"""
import gzip
import hashlib
import io
import json
from pathlib import Path
import subprocess as sp
import sys
import tarfile
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / d) for d in ('scripts', 'repository')]
import builder
import feed


def archive(files):
    """One APK member: a tar of {name: bytes}, gzipped the way apk writes it."""
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode='w') as stream:
        for name, contents in sorted(files.items()):
            info = tarfile.TarInfo(name)
            info.size = len(contents)
            stream.addfile(info, io.BytesIO(contents))
    return gzip.compress(raw.getvalue())


class ManifestChain(unittest.TestCase):
    """The published manifest is only trusted through the key it was signed with."""

    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.key = self.root / 'signing.pem'
        self.openssl('genpkey', '-algorithm', 'RSA', '-pkeyopt', 'rsa_keygen_bits:2048',
                     '-out', self.key)
        self.openssl('rsa', '-in', self.key, '-pubout', '-out', self.root / feed.KEY)
        self.manifest = {'packages': {'uflinux-1.0.0.apk': feed.sha(self.record())}}
        self.sign(json.dumps(self.manifest))

    def openssl(self, *command):
        sp.run(['openssl', *command], check=True, stdout=sp.DEVNULL, stderr=sp.DEVNULL)

    def sign(self, contents):
        (self.root / 'manifest.json').write_text(contents)
        self.openssl('dgst', '-sha256', '-sign', self.key, '-out',
                     self.root / 'manifest.sig', self.root / 'manifest.json')

    def record(self):
        path = self.root / 'uflinux-1.0.0.apk'
        path.write_bytes(b'shipped media')
        return path

    def test_a_signed_manifest_carries_what_was_signed(self):
        self.assertEqual(feed.verify_manifest(self.root, self.root), self.manifest)

    def test_a_manifest_edited_after_signing_is_rejected(self):
        # The signature covers the bytes, so a package added after signing cannot be
        # delivered as part of this manifest: the chain breaks at the verification.
        (self.root / 'manifest.json').write_text(json.dumps(
            {**self.manifest,
             'packages': {**self.manifest['packages'],
                          'uflinux-1.0.1.apk': '0' * 64}}))
        with self.assertRaises(sp.CalledProcessError):
            feed.verify_manifest(self.root, self.root)

    def test_a_truncated_manifest_fails_after_a_valid_signature(self):
        # Cut in half and re-signed, so the signature passes and only the JSON is left
        # to fail; a publisher that read it anyway would publish an empty repository.
        signed = json.dumps(self.manifest)
        self.sign(signed[:len(signed) // 2])
        with self.assertRaises(json.JSONDecodeError):
            feed.verify_manifest(self.root, self.root)


class PayloadDigest(unittest.TestCase):
    """The reproducibility record compares packages by their unsigned payload digest."""

    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.path = self.root / 'uflinux-1.0.0.apk'
        self.write(b'/usr/bin/uflinux')

    def write(self, payload):
        self.control = archive({'.PKGINFO': b'pkgname = uflinux\n'})
        self.data = archive({'usr/bin/uflinux': payload})
        self.path.write_bytes(self.control + self.data)
        # What the digest has to equal: the two streams' contents, signature aside.
        self.expected = hashlib.sha256(gzip.decompress(self.control)
                                       + gzip.decompress(self.data)).hexdigest()

    def test_the_digest_survives_the_record_it_is_published_in(self):
        recorded = builder.unsigned_digest(self.path)
        self.assertEqual(recorded, self.expected)
        record = json.loads(json.dumps({'uflinux': recorded}))
        self.assertRegex(record['uflinux'], r'^[0-9a-f]{64}$')
        self.write(b'/usr/bin/uflinux')
        self.assertEqual(record['uflinux'], builder.unsigned_digest(self.path))

    def test_a_changed_payload_moves_the_digest(self):
        recorded = builder.unsigned_digest(self.path)
        self.write(b'shipped media')
        self.assertNotEqual(recorded, builder.unsigned_digest(self.path))

    def test_a_signature_alone_does_not_move_the_digest(self):
        # Two builds of one payload differ only in the signature stream, and the record
        # has to call them the same package; that is what makes it a reproducibility gate.
        recorded = builder.unsigned_digest(self.path)
        signature = archive({'.SIGN.RSA256.uflinux-2026.ec384': b'ECDSA signature bytes'})
        self.path.write_bytes(signature + self.control + self.data)
        self.assertEqual(builder.unsigned_digest(self.path), recorded)


if __name__ == '__main__':
    unittest.main()
