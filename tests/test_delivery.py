"""Exercise release routing and retention without publishing a real release."""
import hashlib
import io
import json
from pathlib import Path
import runpy
import sys
import tempfile
import unittest
from unittest.mock import patch
from urllib.error import HTTPError

ROOT = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(ROOT / d) for d in ('scripts', 'repository', 'repository/server')]
import release_images as images
import downloads
import activate

backed_up = runpy.run_path(str(ROOT / 'scripts/archive-images.py'))['backed_up']


class UploadTransport(unittest.TestCase):
    def test_stream_keeps_content_length(self):
        def receive(request, data=None, **options):
            # urlopen sets req.data when given a separate body argument.
            if data is not None:
                request.data = data
            self.assertEqual(request.get_header("Content-length"), "9")
            self.assertEqual(request.data.read(), b"old media")
            return io.BytesIO(b'{"state":"uploaded"}')

        with tempfile.TemporaryDirectory() as work, patch.dict(images.os.environ, GH_TOKEN="test"):
            path = Path(work) / "image.iso"
            path.write_bytes(b"old media")
            with patch.object(images.urllib.request, "urlopen", side_effect=receive):
                self.assertEqual(images.github("https://example.org/", "POST", path)["state"], "uploaded")


class Delivery(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.tag = 'v1.0.0'
        self.path = self.root / 'uflinux-1.0.0-x86_64.iso'
        self.path.write_bytes(b'old media')
        self.record = dict(name=self.path.name, size=9, sha256=images.checksum(self.path),
                           parts=[hashlib.sha256(data).hexdigest() for data in (b'old ', b'media')])
        self.info = dict(tag_name=self.tag, assets=[], draft=False, body='Notes')
        self.api = self.enterContext(patch.object(images, 'github', return_value=self.info))
        self.release = images.Release(self.tag, 1, False)

    def test_draft_notes_preserve_tag_and_publication_state(self):
        self.info['draft'] = True
        draft = images.Release(self.tag, 1, True)
        draft.update_notes('New notes')
        self.api.assert_called_with(draft.url, 'PATCH',
                                    {'tag_name': self.tag, 'draft': True, 'body': 'New notes'})
        self.info['tag_name'] = 'untagged'
        with self.assertRaises(RuntimeError):
            draft.update_notes('Other notes')

    def test_only_permanent_file_rejections_fall_back(self):
        def error(code, body=b''):
            return self.enterContext(HTTPError('https://uploads.github.com/', code, '', {}, io.BytesIO(body)))
        self.api.side_effect = [self.info, error(503), self.info, error(422, b'file too large')]
        with patch.object(images.time, 'sleep') as sleep:
            self.assertFalse(self.release.send(self.path, self.record['sha256'], fallback=True))
            sleep.assert_called_once_with(5)
        for code in (401, 403, 404, 422):
            self.api.side_effect = [self.info, error(code)]
            with self.assertRaises(HTTPError):
                self.release.send(self.path, self.record['sha256'], fallback=True)

    def test_r2_retries_then_uses_accepted_github_asset(self):
        with patch.object(images.r2_iso, 'client', side_effect=OSError) as client, \
             patch.object(images.r2_iso.time, 'sleep'), patch.object(images, 'deliver') as origin, \
             patch.object(self.release, 'send', return_value=True) as send:
            self.release.image(self.path, self.record['sha256'])
            self.assertEqual(client.call_count, 3)
            send.assert_called_once_with(self.path, self.record['sha256'], fallback=True)
            origin.assert_not_called()
            self.assertFalse(self.release.records)

    def test_r2_whole_and_split_backups(self):
        for limit in (8, 100):
            with patch.object(images, 'LIMIT', limit), patch.object(images.r2_iso, 'deliver', return_value='r2'), \
                 patch.object(self.release, 'send', return_value=True), patch.object(images, 'deliver') as origin:
                self.release.image(self.path, self.record['sha256'])
                origin.assert_not_called()
                item = self.release.records[self.path.name]
                self.assertEqual(item['provider'], 'r2')
                self.assertEqual(item['whole'], limit == 100)
                self.assertEqual(len(item['parts']), 0 if limit == 100 else 2)
                body = self.api.call_args.args[2]['body']
                self.assertIn('https://download2.uflinux.org/v1.0.0/', body)
                self.assertNotIn('Browse this release', body)

    def test_retirement_requires_confirmed_backup_links(self):
        retire = runpy.run_path(str(ROOT / 'scripts/retire-r2.py'))['retire']
        key = images.r2_iso.key(self.tag)
        item = dict(self.record, provider='r2', whole=True, parts=[])
        url = f'https://github.com/{images.REPO}/releases/download/{key}'
        self.info.update(published_at='2026-01-01', url='api',
                         body=images.notes('Notes', self.tag, {self.path.name:item}),
                         assets=[dict(name='SHA256SUMS', browser_download_url='sums', state='uploaded'),
                                 dict(name=self.path.name, state='uploaded', size=9,
                                      browser_download_url=url, digest='sha256:'+item['sha256'])])
        s3 = unittest.mock.Mock()
        s3.head_object.return_value = dict(ContentLength=9, Metadata=dict(sha256=item['sha256']))
        latest = dict(tag_name='v2.0.0', published_at='2026-02-01')
        def api(url, method='GET', data=None):
            if method == 'PATCH':
                self.info.update(data)
            return self.info
        with patch.dict(retire.__globals__, github=api, fetch=lambda url: b'bad checksum'):
            retire(s3, latest, key)
            s3.delete_object.assert_not_called()
        sums = (item['sha256']+'  '+self.path.name).encode()
        with patch.dict(retire.__globals__, github=api, fetch=lambda url: sums):
            retire(s3, latest, key)
            s3.delete_object.assert_called_once_with(Bucket='uflinux-iso', Key=key)
            self.assertNotIn(images.r2_iso.HOST, self.info['body'])
            self.assertIn(url, self.info['body'])

    @patch.object(images.r2_iso, 'deliver', return_value=None)
    def test_split_failure_keeps_link_and_original(self, r2):
        with patch.object(images, 'LIMIT', 8), patch.object(images, 'deliver') as deliver, \
             patch.object(self.release, 'backup', side_effect=OSError):
            self.release.image(self.path, self.record['sha256'])
            deliver.assert_called_once()
            self.assertEqual(self.release.records[self.path.name]['parts'], [])
            self.assertIn('https://download.uflinux.org/v1.0.0/', self.api.call_args.args[2]['body'])

    def test_backup_must_be_complete_and_linked(self):
        name = self.path.name
        item = dict(self.record, tag=self.tag)
        assets = [dict(name='SHA256SUMS', state='uploaded')]
        body = images.notes('Notes', self.tag, {name:self.record})
        self.assertEqual(images.notes(body, self.tag, {name:self.record}), body)
        self.info.update(body=body, assets=assets)
        for i, digest in enumerate(item['parts']):
            self.assertFalse(backed_up(item, self.info))
            key = name + f'.part{i:02d}'
            url = f'https://github.com/{images.REPO}/releases/download/{self.tag}/{key}'
            assets.append(dict(name=key, state='uploaded', size=4+i, browser_download_url=url,
                               digest='sha256:' + digest))
        self.assertTrue(backed_up(item, self.info))
        assets[-1]['digest'] = 'sha256:' + '0'*64
        self.assertFalse(backed_up(item, self.info))

    def test_worker_verifies_bytes_and_waits_for_site(self):
        for key in ('STATE','INBOX','PUBLIC','STATUS','RETIRED'):
            directory = self.root / key
            directory.mkdir()
            self.enterContext(patch.object(downloads, key, directory))
        self.enterContext(patch.object(activate, 'BASE', self.root))
        self.enterContext(patch.object(activate, 'RESERVE', 0))
        self.enterContext(patch.object(downloads, 'BASE', self.root))
        item = dict(self.record, tag=self.tag, operation='publish')
        with self.assertRaises((ValueError, RuntimeError, AssertionError)):
            downloads.validate(dict(item, name='../bad.iso'))
        target = downloads.validate(item)
        job = '1' * 32
        request = downloads.INBOX / (job + '.image')
        for data in (b'bad media', self.path.read_bytes()):
            request.write_text(json.dumps(item))
            request.with_suffix('.blob').write_bytes(data)
            with patch.object(downloads.traceback, 'print_exc'):
                downloads.process(request)
            self.assertEqual(target.exists(), data == self.path.read_bytes())
        item.update(current='v2.0.0')
        site = dict(tag=self.tag, assets=[dict(url='new.iso')])
        with patch.object(downloads, 'fetch', return_value=site):
            self.assertEqual(downloads.retire(item, target), 'retained')
            self.assertTrue(target.exists())
            site['tag'] = item['current']
            self.assertEqual(downloads.retire(item, target), 'retired')
        self.assertFalse(target.exists())
        self.assertTrue((downloads.RETIRED / self.tag / target.name).exists())
