#!/usr/bin/env python3
"""Publish from a trusted Actions job. The only remote protocol used for writes is SFTP."""
import json
import os
import re
import shutil
import subprocess as sp
import tempfile
import time
import urllib.request
import uuid
from pathlib import Path

from feed import (ARCHES, PROJECTS, EXTRA, NAME, KEY, URL, DIGEST, catalog, filename,
                  index, metadata, owner, require, sha, validate_horizon, verify_manifest)


def sftp(commands, optional=False):
    user, host, port = (os.environ['REPO_SFTP_' + n] for n in ('USER', 'HOST', 'PORT'))
    require(user == 'repo-' + os.environ['PROJECT'], 'unexpected SFTP account')
    args = ['sftp', '-q', '-6', '-b', '-', '-P', port, '-i', '/tmp/deploy',
            '-oUserKnownHostsFile=/tmp/known_hosts', '-oStrictHostKeyChecking=yes',
            '-oIdentitiesOnly=yes', '-oConnectTimeout=20', '-oServerAliveInterval=20',
            f'{user}@[{host}]']
    return sp.run(args, input='\n'.join(commands) + '\n', text=True, check=not optional,
                  stdout=sp.DEVNULL, stderr=sp.DEVNULL if optional else None).returncode == 0


def read_base(root, keys, bootstrap, cache):
    if bootstrap:
        sftp([f'get /seed-v3/seed.json {root}/seed.json'])
        files = json.loads((root / 'seed.json').read_bytes())
        sources = [(p.split('/', 1)[1], h, '/seed-v3/' + p) for p, h in files.items()]
        old = None
    else:
        sftp([f'get /live/current/manifest.{ext} {root}/manifest.{ext}' for ext in ('json', 'sig')])
        old = verify_manifest(root, keys)
        sources = [(p, h, '/objects/' + h) for p, (project, h) in old['files'].items()
                   if project != 'index']
    pending = {}
    for path, digest, remote in sources:
        require(DIGEST.fullmatch(digest) and re.fullmatch('[a-zA-Z0-9_+.~/-]+', remote)
                and '..' not in remote.split('/'), 'bad source')
        require(path in sum(EXTRA.values(), ()) or
                (path.partition('/')[0] in ARCHES and NAME.fullmatch(path.partition('/')[2])),
                'bad filename')
        if not (cache / digest).exists():
            pending[digest] = f'get {remote} {cache / digest}'
    if pending:
        sftp(pending.values())
    for path, digest, _ in sources:
        source = cache / digest
        require(sha(source) == digest, 'damaged ' + path)
        os.link(source, root / path)
    return old


def merge(root, keys, project, fresh, old):
    for name in EXTRA[project]:
        # Base files are hard links into the cache shared across retries.
        (root / name).unlink()
        shutil.copyfile(fresh / name, root / name)
    incoming = {}
    for arch in ARCHES:
        folder = fresh / arch
        new = list(folder.glob('*.apk'))
        previous = old['catalog'][arch]
        if not new:
            require(project == 'apps' or (arch == 'ppc64le' and project == 'kernel'),
                    'missing architecture ' + arch)
            continue
        records = index(folder, keys, root / 'incoming.adb')['packages']
        incoming[arch] = records
        origins = set()
        for item in records:
            require(owner(item) == project, 'unexpected owner for ' + filename(item))
            origins.add(item.get('origin', item['name']))
        for name, item in previous.items():
            if item['project'] != project:
                continue
            if project != 'apps' or item.get('origin', item['name']) in origins:
                (root / arch / name).unlink()
        for package in new:
            dest = root / arch / package.name
            require(not dest.exists(), 'package collision')
            shutil.copyfile(package, dest)
    if project == 'apps':
        validate_horizon(incoming)


def sign(root, keys, private, project, old, revision, epoch):
    records = catalog(root, keys, private)
    versions = old['versions'].copy() if old else {
        p: {'epoch': 0, 'revision': 'seed'} for p in PROJECTS}
    require(epoch >= versions[project]['epoch'], 'older project revision')
    versions[project] = {'epoch': epoch, 'revision': revision}
    manifest = {'id': uuid.uuid4().hex, 'project': project, 'base': old['id'] if old else None,
                'versions': versions, 'files': metadata(root, records), 'catalog': records}
    (root / 'manifest.json').write_text(json.dumps(manifest, sort_keys=True) + '\n')
    sp.run(['openssl', 'dgst', '-sha256', '-sign', private, '-out', root / 'manifest.sig',
            root / 'manifest.json'], check=True)
    require(verify_manifest(root, keys) == manifest, 'manifest verification failed')
    return manifest


def upload(root, manifest, old):
    job = manifest['id']
    known = {h for _, h in old['files'].values()} if old else set()
    commands = []
    for path, (project, digest) in manifest['files'].items():
        if digest in known or (not old and project in ('apps', 'kernel')):
            continue
        commands.append(f'put {root / path} {job}.{digest}')
        known.add(digest)
    sftp(commands + [f'put {root}/manifest.sig {job}.sig', f'put {root}/manifest.json {job}.tmp',
                     f'rename {job}.tmp {job}.ready'])
    receipt = root / 'receipt'
    for _ in range(120):
        time.sleep(5)
        if sftp([f"get /status/{manifest['project']}-{job} {receipt}"], optional=True):
            state = receipt.read_text().strip()
            if state == 'conflict':
                return False
            require(state == 'active', 'origin rejected ' + job)
            return True
    raise TimeoutError('no origin receipt for ' + job)


def check_https(root, keys, expected):
    for attempt in range(4):
        try:
            # A CDN can still hold the previous manifest, signature or index.
            # Retry a stale read with a distinct cache key for this publication.
            query = f"?snapshot={expected['id']}&attempt={attempt}" if attempt else ""
            for n in ('manifest.json', 'manifest.sig'):
                with urllib.request.urlopen(URL + '/' + n + query, timeout=30) as r:
                    (root / n).write_bytes(r.read(8 << 20))
            actual = verify_manifest(root, keys)
            project = expected['project']
            require(actual['versions'][project] == expected['versions'][project], 'wrong revision')
            for arch in ARCHES:
                path = arch + '/Packages.adb'
                with urllib.request.urlopen(URL + '/' + path + query, timeout=30) as r:
                    (root / path).write_bytes(r.read(8 << 20))
                require(sha(root / path) == actual['files'][path][1], 'index mismatch')
            return
        except (ValueError, OSError, sp.CalledProcessError):
            if attempt == 3:
                raise
            time.sleep(10)


def main():
    project = os.environ['PROJECT']
    bootstrap = os.environ['BOOTSTRAP'] == 'true'
    require(project in PROJECTS and (not bootstrap or project == 'uflinux'), 'invalid project')
    private = Path('/tmp/signing')
    for env, path in [('SIGNING_KEY', private), ('DEPLOY_KEY', Path('/tmp/deploy')),
                      ('REPO_SFTP_KNOWN_HOSTS', Path('/tmp/known_hosts'))]:
        path.touch(mode=0o600, exist_ok=False)
        path.write_text(os.environ.pop(env).strip() + '\n')
    keys = Path('/tmp/trusted')
    keys.mkdir()
    shutil.copyfile(Path('/src/aports/uflinux') / KEY, keys / KEY)
    derived = sp.check_output(['openssl', 'pkey', '-in', private, '-pubout'])
    require(derived == (keys / KEY).read_bytes(), 'wrong signing key')
    cache = Path('/work/cache')
    cache.mkdir(parents=True)
    for attempt in range(4):
        with tempfile.TemporaryDirectory(dir='/work') as tmp:
            root = Path(tmp)
            for arch in ARCHES:
                (root / arch).mkdir()
            old = read_base(root, keys, bootstrap, cache)
            if old:
                merge(root, keys, project, Path('/input'), old)
            else:
                fresh = Path('/input')
                for name in EXTRA['uflinux']:
                    shutil.copyfile(fresh / name, root / name)
                for arch in ARCHES:
                    for package in (fresh / arch).glob('*.apk'):
                        target = root / arch / package.name
                        require(not target.exists(), 'seed collision')
                        shutil.copyfile(package, target)
            manifest = sign(root, keys, private, project, old, os.environ['REVISION'],
                            int(os.environ['EPOCH']))
            if upload(root, manifest, old):
                print('Activated', manifest['id'], flush=True)
                check_https(root, keys, manifest)
                return
            require(not bootstrap, 'origin already initialized')
            print('Concurrent deployment, refreshing base', flush=True)
    raise RuntimeError('concurrent publication retry limit exceeded')


if __name__ == '__main__':
    main()
