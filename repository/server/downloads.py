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
            if data['operation'] == 'inventory':
                result = [json.loads(p.read_bytes()) for p in sorted(STATE.glob('*.json'))]
                return
            dest = validate(data)
            if data['operation'] == 'retire':
                result = retire(data, dest)
                return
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
        print(job, 'inventory' if isinstance(result, list) else result, free, flush=True)


def fetch(url):
    request = urllib.request.Request(url, headers={
        'User-Agent': 'UFlinux-Downloads/1.0 (+https://download.uflinux.org/)'})
    with urllib.request.urlopen(request, timeout=30) as response:
        return json.loads(response.read(4 << 20))


def retire(item, dest):
    old = item['tag']
    current = item['current']
    require(TAG.fullmatch(current) and old != current, 'invalid release transition')
    record = STATE / (dest.name + '.json')
    saved = json.loads(record.read_bytes())
    require(all(item[k] == saved[k] for k in ('tag', 'name', 'size', 'sha256')), 'wrong backup')
    site = fetch('https://uflinux.org/releases.json')
    if (site['tag'] != current or not site['assets']
            or any(a['url'].startswith('https://download.uflinux.org/' + old + '/') for a in site['assets'])):
        return 'retained'
    atomic(RETIRED / old / dest.name, 'archived')
    dest.unlink(missing_ok=True)
    if dest.parent.exists() and not any(dest.parent.iterdir()):
        atomic(RETIRED / old / 'complete', 'archived')
        dest.parent.rmdir()
    record.unlink()
    return 'retired'


def main():
    with (STATE / 'lock').open('w') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        while True:
            try:
                for request in sorted(INBOX.glob('*.image')):
                    process(request)
            except Exception:
                traceback.print_exc()
            time.sleep(3)


if __name__ == '__main__':
    main()
