#!/usr/bin/env python3
"""Single writer. Work only on private copies of untrusted incoming files."""
import fcntl
import json
import os
import re
import shutil
import stat
import tempfile
import time
import traceback
from pathlib import Path

from feed import (APPS_EXTRA, ARCHES, EXTRA_APP_ORIGINS, LEGACY_PROJECTS, PROJECTS,
                  EXTRA, NAME, DIGEST, catalog, horizon_paths, metadata, require, sha,
                  validate_extra_apps, validate_horizon_upgrade, verify_manifest)

BASE = Path('/srv/uflinux')
LIVE = BASE / 'live'
KEYS = Path('/etc/uflinux-repo/keys')
RESERVE = 5 * 1024**3


def copy_regular(source, dest, limit):
    fd = os.open(source, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, 'rb') as stream:
        info = os.fstat(fd)
        require(stat.S_ISREG(info.st_mode) and info.st_size <= limit, 'invalid upload')
        require(shutil.disk_usage(BASE).free > RESERVE + info.st_size, 'space reserve')
        with dest.open('xb') as out:
            remaining = info.st_size
            while remaining:
                data = stream.read(min(remaining, 1024**2))
                require(data, 'short upload')
                out.write(data)
                remaining -= len(data)


def allowed(path):
    if path in {n for files in EXTRA.values() for n in files}:
        return True
    arch, _, name = path.partition('/')
    return arch in ARCHES and (name == 'Packages.adb' or NAME.fullmatch(name))


def unchanged(files, project, omit=()):
    return {path: value for path, value in files.items()
            if value[0] not in (project, 'index') and path not in omit}


def verify_transition(old, manifest, project):
    before, after = old['versions'], manifest['versions']
    first_extra_release = project == APPS_EXTRA and APPS_EXTRA not in before
    expected_projects = set(before) | {project}
    require(set(before) in (set(LEGACY_PROJECTS), set(PROJECTS)) and set(after) == expected_projects,
            'invalid projects')
    for other in before:
        if other != project:
            require(before[other] == after[other], 'changed other revision')
    require(after[project]['epoch'] >= before.get(project, {'epoch': 0})['epoch'], 'older revision')
    transferring = horizon_paths(old) if first_extra_release else ()
    require(unchanged(manifest['files'], project) == unchanged(old['files'], project, transferring),
            'foreign changes')
    return first_extra_release


def verify_extras(old, records, files, first_extra_release):
    packages = {arch: [item for item in entries.values() if item['project'] == APPS_EXTRA]
                for arch, entries in records.items()}
    if first_extra_release:
        validate_extra_apps(packages, EXTRA_APP_ORIGINS)
        validate_horizon_upgrade(old, packages)
        return
    changed = set()
    for snapshot in (old['catalog'], records):
        for arch, entries in snapshot.items():
            for name, item in entries.items():
                path = f'{arch}/{name}'
                if item['project'] == APPS_EXTRA and files.get(path) != old['files'].get(path):
                    changed.add(item.get('origin', item['name']))
    validate_extra_apps(packages, changed)


def activate(project, job, staging):
    prefix = BASE / 'incoming' / project / job
    copy_regular(prefix.with_suffix('.ready'), staging / 'manifest.json', 8 << 20)
    copy_regular(prefix.with_suffix('.sig'), staging / 'manifest.sig', 4096)
    manifest = verify_manifest(staging, KEYS)
    require(manifest['id'] == job and manifest['project'] == project, 'wrong uploader')
    current = LIVE / 'current'
    # A root-owned, one-shot pin authorizes replacing exactly one old snapshot.
    pin = KEYS.parent / 'migration-base'
    migrating = (pin.is_file() and current.is_symlink() and
                 pin.read_text().strip() == current.resolve().name)
    old = verify_manifest(current, KEYS) if current.exists() and not migrating else None
    if manifest['base'] != (old['id'] if old else None):
        return 'conflict'
    files = manifest['files']
    first_extra_release = False
    if old:
        first_extra_release = verify_transition(old, manifest, project)
    else:
        require(project == 'uflinux', 'only uflinux can initialize')
        require(set(manifest['versions']) == set(LEGACY_PROJECTS), 'invalid seed projects')
        seed = json.loads((BASE / 'seed-v3/seed.json').read_text())
        expected = {p.split('/', 1)[1]: [p.split('/')[0], h] for p, h in seed.items() if not p.startswith('uflinux/')}
        require({p: v for p, v in files.items() if v[0] in ('apps', 'kernel')} == expected, 'seed mismatch')
    for arch in ARCHES:
        (staging / arch).mkdir()
    for path, (owner, digest) in files.items():
        require(allowed(path) and DIGEST.fullmatch(digest), 'invalid path or hash')
        obj = BASE / 'objects' / digest
        if not obj.exists():
            source = (BASE / 'seed-v3' / owner / path if not old and owner in ('apps', 'kernel')
                      else prefix.with_suffix('.' + digest))
            tmp = staging / 'blob'
            copy_regular(source, tmp, 2 << 30)
            require(sha(tmp) == digest, 'checksum mismatch')
            tmp.chmod(0o644)
            tmp.rename(obj)
        os.link(obj, staging / path)
    records = catalog(staging, KEYS, extras_active=APPS_EXTRA in manifest['versions'])
    require(records == manifest['catalog'] and metadata(staging, records) == files,
            'catalog, ownership or content mismatch')
    if project == APPS_EXTRA:
        verify_extras(old, records, files, first_extra_release)
    history = json.loads((staging / 'releases.json').read_bytes())
    if not old:
        require(len(history) == 1, 'migration must start a fresh history')
    for arch, entries in records.items():
        require({name for row in history for name in row['packages'][arch]} ==
                {n for n, p in entries.items() if p['project'] == 'uflinux'}, 'OS history mismatch')
        for name, item in entries.items():
            # apk fix reconstructs URLs from the installed database, which
            # retains only the first 20 bytes of an APKv3 identity.
            digest = item['hashes']
            for identity in {digest, digest[:40]}:
                dest = staging / arch / identity
                dest.mkdir(exist_ok=True)
                os.link(staging / arch / name, dest / name)
    for key in KEYS.glob('*.pub'):
        shutil.copyfile(key, staging / key.name)
    shutil.copyfile(Path(__file__).with_name('index.html'), staging / 'index.html')
    staging.chmod(0o755)
    target = LIVE / job
    require(not target.exists(), 'duplicate publication')
    staging.rename(target)
    link = LIVE / '.next'
    link.unlink(missing_ok=True)
    link.symlink_to(job)
    link.replace(current)
    return 'active'


def cleanup():
    now = time.time()
    snapshots = sorted((p for p in LIVE.iterdir() if re.fullmatch('[a-f0-9]{32}', p.name)
                        and p != (LIVE / 'current').resolve()), key=lambda p: p.stat().st_mtime)
    for path in snapshots[:-2]:
        shutil.rmtree(path)
    for obj in (BASE / 'objects').iterdir():
        if obj.stat().st_nlink == 1:
            obj.unlink()
    for pattern in ('incoming/*/*', 'status/*'):
        for path in BASE.glob(pattern):
            if now - path.lstat().st_mtime > 86400:
                if path.is_dir() and not path.is_symlink():
                    shutil.rmtree(path)
                else:
                    path.unlink(missing_ok=True)


def process():
    for project in PROJECTS:
        for ready in (BASE / 'incoming' / project).glob('*.ready'):
            job = ready.stem
            if not re.fullmatch('[a-f0-9]{32}', job) or not ready.is_file():
                continue
            status = BASE / 'status' / (project + '-' + job)
            try:
                with tempfile.TemporaryDirectory(dir=LIVE) as tmp:
                    state = activate(project, job, Path(tmp))
            except Exception:
                traceback.print_exc()
                state = 'rejected'
            print(project, job, state, flush=True)
            status.with_suffix('.tmp').write_text(state + '\n')
            status.with_suffix('.tmp').replace(status)
            for path in ready.parent.glob(job + '.*'):
                if not path.is_dir():
                    path.unlink(missing_ok=True)
            cleanup()


if __name__ == '__main__':
    with (LIVE / 'lock').open('w') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        last = 0
        while True:
            try:
                process()
                if time.time() - last > 3600:
                    cleanup()
                    last = time.time()
            except Exception:
                traceback.print_exc()
            time.sleep(3)
