"""Publish whole, verified release images and retire backed-up downloads."""
import fcntl
import json
import os
from pathlib import Path
import re
import shutil
import tempfile
import time
import traceback
import urllib.request

from activate import BASE, RESERVE, copy_regular
from feed import require, sha

INBOX = BASE / 'incoming/uflinux'
STATUS = BASE / 'status'
PUBLIC = BASE / 'downloads'
RETIRED = BASE / 'retired'
STATE = BASE / 'image-state'
API = 'https://api.github.com/repos/UFlinux-project/uflinux/releases/'
TAG = re.compile(r'v([0-9]+\.[0-9]+\.[0-9]+(?:_(?:alpha|beta|rc)[0-9]+)?)')
ARCH = r'(?:x86_64|aarch64|ppc64le|riscv64)'


def validate(record):
    tag, name = record['tag'], record['name']
    match = TAG.fullmatch(tag)
    require(match and re.fullmatch('uflinux-' + re.escape(match[1]) +
            r'-(?:' + ARCH + r'\.iso|[a-z0-9-]+-' + ARCH + r'\.img\.zst)', name), 'bad image path')
    require(re.fullmatch('[a-f0-9]{64}', record['sha256']) and
            type(record['size']) is int and record['size'] > 0, 'bad image metadata')
    return PUBLIC / tag / name


def atomic(path, content):
    path.parent.mkdir(exist_ok=True)
    temp = path.with_name('.' + path.name + '.tmp')
    temp.write_text(content)
    temp.replace(path)


def process(request):
    job = request.stem
    if not re.fullmatch('[0-9a-f]{32}', job):
        return
    blob = INBOX / (job + '.blob')
    result = 'rejected'
    try:
        with tempfile.TemporaryDirectory(dir=STATE) as folder:
            meta = Path(folder) / 'request'
            copy_regular(request, meta, 2048)
            data = json.loads(meta.read_bytes())
            dest = validate(data)
            size = data['size']
            require(not (RETIRED / data['tag'] / data['name']).exists(), 'already retired')
            if dest.exists():
                require(dest.stat().st_size == size and sha(dest) == data['sha256'], 'immutable image conflict')
            elif data['operation'] == 'check':
                require(shutil.disk_usage(BASE).free >= RESERVE + 2 * size, 'insufficient free space')
                result = 'upload'
                return
            else:
                require(data['operation'] == 'publish', 'bad request')
                staged = Path(folder) / 'image'
                copy_regular(blob, staged, size)
                require(staged.stat().st_size == size and sha(staged) == data['sha256'], 'wrong image')
                staged.chmod(0o644)
                dest.parent.mkdir(exist_ok=True)
                os.link(staged, dest)
            atomic(STATE / (dest.name + '.json'), json.dumps(data))
            result = 'published'
    except Exception:
        traceback.print_exc()
    finally:
        request.unlink(missing_ok=True)
        blob.unlink(missing_ok=True)
        free = shutil.disk_usage(BASE).free
        atomic(STATUS / ('image-' + job), json.dumps(dict(result=result, free=free)))
        print(job, result, free, flush=True)


def fetch(url):
    with urllib.request.urlopen(url, timeout=30) as response:
        return json.loads(response.read(4 << 20))


def backed_up(record, release):
    if release['tag_name'] != record['tag'] or release['draft']:
        return False
    assets = {x['name']: x for x in release['assets'] if x['state'] == 'uploaded'}
    name = record['name']
    checksum = 'SHA256SUMS' if name.endswith('.iso') else name + '.sha256'
    if checksum not in assets:
        return False
    body = release['body'] or ''
    block = re.search(r'<!-- uflinux-images-v1 (.+?) -->', body)
    if not block:
        return False
    for image in json.loads(block[1]):
        if any(image[k] != record[k] for k in ('name', 'sha256', 'size')):
            continue
        parts = image.get('parts', [])
        total = 0
        for i, digest in enumerate(parts):
            key = f'{name}.part{i:02d}'
            asset = assets.get(key)
            if (not asset or not re.fullmatch('[0-9a-f]{64}', digest)
                    or asset.get('digest') != 'sha256:' + digest
                    or asset['browser_download_url'] not in body):
                return False
            total += asset['size']
        return len(parts) >= 2 and total == record['size']
    return False


def retire():
    pending = list(STATE.glob('*.json'))
    if not pending:
        return
    latest = fetch(API + 'latest')
    tag = latest['tag_name']
    if not TAG.fullmatch(tag) or latest['draft'] or latest['prerelease']:
        return
    site = fetch('https://uflinux.org/releases.json')
    if site['tag'] != tag or not site['assets']:
        return
    releases = {}
    for path in pending:
        item = json.loads(path.read_bytes())
        dest = validate(item)
        old = item['tag']
        if tag == old or any(a['url'].startswith('https://download.uflinux.org/' + old + '/') for a in site['assets']):
            continue
        if old not in releases:
            releases[old] = fetch(API + 'tags/' + old)
        release = releases[old]
        if (not release['published_at'] or release['published_at'] >= latest['published_at']
                or not backed_up(item, release)):
            print('Retained', dest.name, 'without verified newer release and backup', flush=True)
            continue
        atomic(RETIRED / old / dest.name, 'archived')
        dest.unlink(missing_ok=True)
        if dest.parent.exists() and not any(dest.parent.iterdir()):
            atomic(RETIRED / old / 'complete', 'archived')
            dest.parent.rmdir()
        path.unlink()
        print('Retired', dest.name, flush=True)


def main():
    with (STATE / 'lock').open('w') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        last = 0
        while True:
            try:
                for request in sorted(INBOX.glob('*.image')):
                    process(request)
                if time.time() - last > 3600:
                    last = time.time()
                    retire()
            except Exception:
                traceback.print_exc()
            time.sleep(3)


if __name__ == '__main__':
    main()
