"""Integration check on Alpine with a read-only copy of the imported seed."""
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
from threading import Thread
import os
import shutil
import subprocess as sp
import tempfile
from pathlib import Path
import feed
import publish
from server import activate

seed = Path('/test/seed')
fixture = json.loads((seed / 'seed.json').read_text())
with tempfile.TemporaryDirectory(dir='/test') as work:
    base = Path(work)
    activate.BASE = base
    activate.LIVE = base / 'live'
    activate.KEYS = keys = base / 'keys'
    feed.KEY = 'fixture.pub'
    (base / 'seed-v3').symlink_to(seed)
    for folder in ('live', 'incoming/uflinux', 'objects', 'staging', 'keys'):
        (base / folder).mkdir(parents=True)
    for key in Path('/src/aports/uflinux').glob('*.pub'):
        shutil.copyfile(key, keys / key.name)
    private = base / 'fixture'
    sp.run(['openssl', 'ecparam', '-name', 'secp384r1', '-genkey', '-noout', '-out', private], check=True)
    sp.run(['openssl', 'pkey', '-in', private, '-pubout', '-out', keys / feed.KEY], check=True)
    root = base / 'staging'
    for path, digest in fixture.items():
        dest = root / path.split('/', 1)[1]
        dest.parent.mkdir(exist_ok=True)
        os.link(seed / path, dest)
        feed.require(feed.sha(dest) == digest, path)
    manifest = publish.sign(root, keys, private, 'uflinux', None, 'fixture', 0)
    print('Signed', len(manifest['files']), 'files', flush=True)
    job = manifest['id']
    prefix = base / 'incoming/uflinux' / job
    for name, (project, digest) in manifest['files'].items():
        if project in ('index', 'uflinux'):
            shutil.copyfile(root / name, prefix.with_suffix('.' + digest))
    shutil.copyfile(root / 'manifest.json', prefix.with_suffix('.ready'))
    prefix.with_suffix('.sig').write_bytes(b'invalid')
    try:
        with tempfile.TemporaryDirectory(dir=activate.LIVE) as temp:
            activate.activate('uflinux', job, Path(temp))
    except sp.CalledProcessError:
        print('Rejected invalid signature', flush=True)
    else:
        raise AssertionError('invalid signature accepted')
    shutil.copyfile(root / 'manifest.sig', prefix.with_suffix('.sig'))
    with tempfile.TemporaryDirectory(dir=activate.LIVE) as temp:
        assert activate.activate('uflinux', job, Path(temp)) == 'active'
    with tempfile.TemporaryDirectory(dir=activate.LIVE) as temp:
        assert activate.activate('uflinux', job, Path(temp)) == 'conflict'
    live = activate.LIVE / 'current'
    for arch, entries in manifest['catalog'].items():
        for name, item in entries.items():
            digest = item['hashes']
            assert (live / arch / digest[:40] / name).samefile(live / arch / digest / name)
    listing = base / 'repositories'
    listing.write_text(f'v3 {live}\n')
    for arch in feed.ARCHES:
        apk = ['apk', '--arch', arch, '--no-cache', '--keys-dir', keys, '--repositories-file', listing]
        names = ['uflinux-release', 'uflinux-files', 'uflinux-webbrowser']
        if arch == 'x86_64':
            names.extend(['linux-uflinux-nvidia', 'uflinux-nvidia-libs'])
        downloads = base / arch
        downloads.mkdir()
        paths = sp.check_output([*apk, 'fetch', '--url', *names], text=True, cwd=downloads).splitlines()
        print(arch, paths, flush=True)
        assert len(paths) == len(names) and all(Path(p).is_file() for p in paths)
    # Exercise build-time selection of apps without live kernels or system packages.
    source = live / 'x86_64/Packages.adb'
    server = ThreadingHTTPServer(('127.0.0.1', 0), partial(SimpleHTTPRequestHandler, directory=live))
    Thread(target=server.serve_forever, daemon=True).start()
    url_base = f'http://127.0.0.1:{server.server_port}'
    subset = base / 'image-apps.adb'
    sp.run(['apk', '--keys-dir', keys, 'mkndx', '--compression', 'zstd:9', '--index', source,
            '--filter-spec', '${name}-${version}.apk', '--pkgname-spec',
            url_base + '/x86_64/${hash}/${name}-${version}.apk', '--sign-key', private,
            '-o', subset, *[name for name, info in manifest['catalog']['x86_64'].items()
                           if info['project'] == 'apps']], check=True)
    feed.verify(keys, subset)
    assert len(feed.dump(subset)['packages']) == sum(p['project'] == 'apps' for p in manifest['catalog']['x86_64'].values())
    listing.write_text(str(subset) + '\n')
    url = sp.check_output(['apk', '--arch', 'x86_64', '--no-cache', '--keys-dir', keys,
                           '--repositories-file', listing, 'fetch', '--url', 'uflinux-files'],
                          text=True, cwd=base).strip()
    assert url.startswith(url_base + '/x86_64/'), url
    listing.write_text('')
    sp.run(['apk', '--arch', 'aarch64', '--no-cache', '--keys-dir', keys,
            '--repositories-file', listing, '--repository-config', 'v3 ' + url_base,
            'fetch', 'linux-uflinux-rpi'], check=True, cwd=base)
    server.shutdown()
    # Protect the shared base cache across publication retries.
    for path in ('release.txt', 'releases.json', 'kernels.json'):
        (root / path).unlink()
        os.link(live / path, root / path)
    for project in ('apps', 'uflinux'):
        publish.merge(root, keys, project, seed / project, manifest)
    assert feed.metadata(root, manifest['catalog']) == manifest['files']
    if not any((seed / 'kernel/ppc64le').glob('*.apk')):
        try:
            publish.merge(root, keys, 'kernel', seed / 'kernel', manifest)
        except ValueError as error:
            assert str(error) == 'missing architecture ppc64le'
        else:
            raise AssertionError('New kernel publication accepted without PPC64LE')
        fresh = base / 'kernel-with-ppc64le'
        shutil.copytree(seed / 'kernel', fresh, copy_function=os.link)
        ppc = fresh / 'ppc64le'
        ppc.mkdir(exist_ok=True)
        payload = base / 'kernel-fixture'
        payload.mkdir()
        (payload / 'fixture').touch()
        for name in ('linux-uflinux-ppc64le', 'linux-uflinux-ppc64le-modules'):
            sp.run(['apk', 'mkpkg', '--compression', 'zstd:9', '--sign-key', private,
                    '--info', 'name:' + name, '--info', 'version:1.0-r0', '--info', 'arch:ppc64le',
                    '--files', payload, '--output', ppc / (name + '-1.0-r0.apk')], check=True)
        publish.merge(root, keys, 'kernel', fresh, manifest)
        ppc_packages = feed.catalog(root, keys, private)['ppc64le']
        assert {info['name'] for info in ppc_packages.values() if info['project'] == 'kernel'} == {
            'linux-uflinux-ppc64le', 'linux-uflinux-ppc64le-modules'}
    else:
        publish.merge(root, keys, 'kernel', seed / 'kernel', manifest)
        assert feed.metadata(root, manifest['catalog']) == manifest['files']
    shutil.copyfile(live / 'manifest.json', '/test/checked.json')
    print('All four architectures passed. Stale publication rejected.')
