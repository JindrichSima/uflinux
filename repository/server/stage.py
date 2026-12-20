#!/usr/bin/env python3
"""Check signed release inputs before arming a one-time migration."""
import json
import os
from pathlib import Path
import shutil
import tempfile
from feed import (APPS, ARCHES, KEY, EXTRA, filename, index, owner, require, sha,
                  validate_horizon, verify, verify_manifest, dump)

base = Path('/srv/uflinux')
keys = Path(__file__).resolve().parent / 'keys'
seed = base / 'seed-v3'
apps = seed / 'apps'
catalog = verify_manifest(apps, keys)['catalog']
inventory = {}
with tempfile.TemporaryDirectory() as work:
    for arch in ARCHES:
        folder = apps / arch
        original = folder / 'Packages.adb'
        verify(keys, original)
        rebuilt = index(folder, keys, Path(work) / (arch + '.adb'))
        require(dump(original) == rebuilt, 'apps index mismatch')
        items = rebuilt['packages']
        expected = {filename(p): dict(p, project='apps') for p in items}
        require(expected == catalog[arch], 'wrong staging inventory')
        require(APPS <= {p.get('origin', p['name']) for p in items}, 'missing application')
        require(all(owner(p) == 'apps' for p in items), 'unexpected application origin')
        for name, item in expected.items():
            dest = folder / item['hashes']
            require(len(dest.name) in (40, 64) and all(c in '0123456789abcdef' for c in dest.name),
                    'invalid package identity')
            dest.mkdir(exist_ok=True)
            link = dest / name
            if not link.exists():
                os.link(folder / name, link)
            require(link.samefile(folder / name), 'stale staging link')
        kernels = seed / 'kernel' / arch
        if arch != 'ppc64le' or any(kernels.glob('*.apk')):
            require(all(owner(p) == 'kernel' for p in
                    index(kernels, keys, Path(work) / ('kernel-' + arch + '.adb'))['packages']),
                    'wrong kernel namespace')
        for project in ('apps', 'kernel'):
            for package in (seed / project / arch).glob('*.apk'):
                inventory[str(package.relative_to(seed))] = sha(package)
validate_horizon({a: tuple(catalog[a].values()) for a in ARCHES})
for name in EXTRA['kernel']:
    inventory['kernel/' + name] = sha(seed / 'kernel' / name)
shutil.copyfile(keys / KEY, apps / KEY)
(seed / 'seed.json').write_text(json.dumps(inventory, sort_keys=True))
print('Verified', len(inventory), 'staged objects')
