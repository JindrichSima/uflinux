"""Publish original images, keeping checksum and recovery parts on GitHub."""
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import tempfile
import time
import urllib.error
import urllib.request

import r2_iso
from image_delivery import HOST, deliver

LIMIT = 2 ** 31
CHUNK = 1900 * 1024**2
BEGIN = '<!-- uflinux-downloads -->'
END = '<!-- /uflinux-downloads -->'
REPO = 'UFlinux-project/uflinux'


def checksum(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def rejected(code, error):
    # A duplicate filename, invalid release ID or permission error must never
    # redirect a release to a different host.
    return code == 413 or (code == 422 and
        bool(re.search(r'size must be less than|file too large|file type is not supported|file type is not allowed',
                       error, re.I)))


def notes(body, tag, records):
    if not records:
        if body.count(BEGIN) == body.count(END) == 1 and body.index(BEGIN) < body.index(END):
            return body.split(BEGIN)[0] + body.split(END)[1]
        return body
    entries = sorted(records.values(), key=lambda x: x['name'])
    lines = [BEGIN, '## Image downloads', '']
    for rec in entries:
        name = rec['name']
        host = {'nginx': HOST, 'r2': r2_iso.HOST,
                'github': f'https://github.com/{REPO}/releases/download'}.get(rec.get('provider', 'nginx'))
        if host and (rec.get('provider') != 'github' or rec.get('whole')):
            lines.append(f'- [{name}]({host}/{tag}/{name}) ({rec["size"] / 2**30:.2f} GiB)')
        if rec.get('provider') == 'r2' and rec.get('whole'):
            lines.append(f'  - [GitHub backup](https://github.com/{REPO}/releases/download/{tag}/{name})')
    if any(x.get('provider', 'nginx') == 'nginx' for x in entries):
        lines.extend(['', f'[Browse this release]({HOST}/{tag}/)'])
    lines.extend(['', 'Verify the complete image against the matching checksum on this GitHub release.'])
    if any(x['parts'] for x in entries):
        lines.extend(['', '### GitHub backup parts', '',
                      'Download every numbered part for your image into an empty directory. '
                      'Set `image` to its full filename without the part suffix, then run '
                      '`cat "$image".part?? > "$image"`. Verify the SHA-256 checksum before use.', ''])
        for rec in entries:
            name = rec['name']
            if rec['parts']:
                links = [f'[part{i:02d}](https://github.com/{REPO}/releases/download/{tag}/{name}.part{i:02d})'
                         for i in range(len(rec['parts']))]
                lines.append(f'- `{name}` — ' + ' · '.join(links))
    lines.extend(['', '<!-- uflinux-images-v1 ' + json.dumps(entries, separators=(',', ':')) + ' -->', END])
    block = '\n'.join(lines)
    if BEGIN in body:
        if body.count(BEGIN) != 1 or body.count(END) != 1 or body.index(END) < body.index(BEGIN):
            raise ValueError('Malformed release download section')
        return body.split(BEGIN)[0] + block + body.split(END)[1]
    return body.rstrip() + '\n\n' + block + '\n'


def github(url, method='GET', data=None):
    req = urllib.request.Request(url, method=method)
    req.add_unredirected_header('Authorization', 'Bearer ' + os.environ['GH_TOKEN'])
    if isinstance(data, Path):
        req.add_header('Content-Type', 'application/octet-stream')
        with data.open('rb') as stream:
            # Request.data clears Content-Length. Set it last to avoid chunked uploads.
            req.data = stream
            req.add_header('Content-Length', str(data.stat().st_size))
            with urllib.request.urlopen(req, timeout=600) as response:
                return json.load(response)
    if data is not None:
        req.add_header('Content-Type', 'application/json')
        req.data = json.dumps(data).encode()
    with urllib.request.urlopen(req, timeout=60) as response:
        return json.loads(response.read() or 'null')


class Release:
    def __init__(self, tag, rid, draft):
        self.tag = tag
        self.rid = rid
        self.draft = draft
        self.url = f'https://api.github.com/repos/{REPO}/releases/{rid}'
        self.upload = f'https://uploads.github.com/repos/{REPO}/releases/{rid}/assets?name='
        release = self.refresh()
        block = re.search(r'<!-- uflinux-images-v1 (.+?) -->', release['body'] or '')
        self.records = {x['name']: x for x in json.loads(block[1])} if block else {}

    def refresh(self):
        release = github(self.url)
        if release['tag_name'] != self.tag or release['draft'] != self.draft:
            raise RuntimeError('Release changed during publication')
        self.assets = {x['name']: x for x in release['assets']}
        return release

    def update_notes(self, body):
        # A body-only edit can detach a draft from its existing release tag.
        data = {'body': body}
        if self.draft:
            data.update(tag_name=self.tag, draft=True)
        result = github(self.url, 'PATCH', data)
        if result['tag_name'] != self.tag or result['draft'] != self.draft:
            raise RuntimeError('Release changed during note update')

    def send(self, path, digest, fallback=False):
        name = path.name
        if not re.fullmatch('[a-zA-Z0-9._-]+', name):
            raise ValueError('Invalid asset filename')
        for delay in (5, 15, 45, None):
            try:
                self.refresh()
                asset = self.assets.get(name)
                if asset and asset['state'] == 'starter' and asset['size'] == 0:
                    github(f'https://api.github.com/repos/{REPO}/releases/assets/{asset["id"]}', 'DELETE')
                    asset = None
                if not asset:
                    if fallback and path.stat().st_size >= LIMIT:
                        return False
                    try:
                        asset = github(self.upload + name, 'POST', path)
                    except urllib.error.HTTPError as error:
                        message = error.read(8192).decode(errors='replace')
                        if fallback and rejected(error.code, message):
                            return False
                        if error.code == 422 and 'already_exists' in message and delay:
                            time.sleep(delay)
                            continue
                        raise
                if (asset['state'] != 'uploaded' or asset['size'] != path.stat().st_size
                        or asset.get('digest') != 'sha256:' + digest):
                    raise ValueError('Conflicting or incomplete GitHub asset ' + name)
                return True
            except urllib.error.HTTPError as error:
                if error.code not in (408, 429, 500, 502, 503, 504) or not delay:
                    raise
            except (OSError, http.client.HTTPException):
                if not delay:
                    raise
            time.sleep(delay)

    def backup(self, image, digest):
        # Split even a small rejected file into at least two pieces.
        size = min(CHUNK, (image.stat().st_size + 1) // 2)
        hashes = []
        combined = hashlib.sha256()
        with tempfile.TemporaryDirectory() as work, image.open('rb') as stream:
            while stream.tell() < image.stat().st_size:
                part = Path(work) / f'{image.name}.part{len(hashes):02d}'
                remaining = size
                with part.open('wb') as out:
                    while remaining and (block := stream.read(min(remaining, 1024**2))):
                        out.write(block)
                        combined.update(block)
                        remaining -= len(block)
                hashes.append(checksum(part))
                self.send(part, hashes[-1])
                part.unlink()
        if combined.hexdigest() != digest or len(hashes) < 2:
            raise ValueError('Backup integrity check failed')
        return hashes

    def image(self, path, expected):
        digest = checksum(path)
        if not path.stat().st_size or expected != digest:
            raise ValueError('Bad image checksum ' + path.name)
        primary = path.name == r2_iso.key(self.tag).split('/')[1]
        url = r2_iso.deliver(self.tag, path, digest) if primary else None
        provider = 'r2' if url else 'nginx'
        whole = False
        parts = []
        if not url:
            if self.send(path, digest, fallback=True):
                if path.name in self.records:
                    del self.records[path.name]
                    body = self.refresh()['body'] or ''
                    self.update_notes(notes(body, self.tag, self.records))
                return
            url = deliver(self.tag, path, digest)
        try:
            if provider == 'r2' and path.stat().st_size < LIMIT:
                whole = self.send(path, digest, fallback=True)
            if not whole:
                parts = self.backup(path, digest)
        except (OSError, ValueError, http.client.HTTPException) as error:
            print(f'::warning::Incomplete backup for {path.name} ({type(error).__name__}). Keeping the original.')
        self.records[path.name] = dict(name=path.name, size=path.stat().st_size, sha256=digest,
                                      parts=parts, provider=provider, whole=whole)
        body = self.refresh()['body'] or ''
        updated = notes(body, self.tag, self.records)
        if updated != body:
            self.update_notes(updated)
        print('Published', url)
        if summary := os.environ.get('GITHUB_STEP_SUMMARY'):
            with open(summary, 'a') as out:
                print(f'- [{path.name}]({url}) · {len(parts)} verified GitHub parts', file=out)
