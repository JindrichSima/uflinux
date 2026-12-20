"""Common APK inventory and verification for the publisher and origin."""
import hashlib
import json
import re
import subprocess as sp
from pathlib import Path

ARCHES = ('x86_64', 'aarch64', 'ppc64le', 'riscv64')
PROJECTS = ('uflinux', 'apps', 'kernel')
EXTRA = {'uflinux': ('releases.json', 'kernels.json'), 'kernel': ('release.txt',), 'apps': ()}
APPS = {'hylki', 'mission-center', 'uflinux-files', 'uflinux-hardinfo2', 'uflinux-rds',
        'uflinux-rds-moonlight', 'uflinux-software', 'uflinux-webbrowser'}
HORIZON_ORIGIN = 'horizonmc'
HORIZON_PACKAGES = {'horizonmc', 'horizonmc-client'}
# FFmpeg shards also publish their bundled dependencies. Older snapshots can
# omit these origins, and rockchip-mpp is built only for aarch64.
FFMPEG_ORIGINS = {'ffmpeg', 'libvmaf', 'openapv', 'zvbi', 'rockchip-mpp'}
# Nouveau firmware first shipped after the original feed was seeded.
# Accept it from apps without requiring it in previous snapshots.
APP_ORIGINS = APPS | {HORIZON_ORIGIN, 'linux-firmware-nouveau'} | FFMPEG_ORIGINS
KEY = 'uflinux-2026.ec384.pub'
URL = 'https://repo.uflinux.org/apk/v3.25/uflinux'
NAME = re.compile(r'[A-Za-z0-9][A-Za-z0-9_+.~-]*\.apk')
DIGEST = re.compile('[0-9a-f]{64}')


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def verify_manifest(root, keys):
    sp.run(['openssl', 'dgst', '-sha256', '-verify', keys / KEY, '-signature',
            root / 'manifest.sig', root / 'manifest.json'], check=True, stdout=sp.DEVNULL)
    return json.loads((root / 'manifest.json').read_bytes())


def verify(keys, *files):
    for path in files:
        with path.open('rb') as stream:
            require(stream.read(10) == b'ADBc\x02\x09\x28\xb5\x2f\xfd',
                    f'{path.name}: expected APKv3 Zstandard level 9')
    sp.run(['apk', '--keys-dir', keys, 'verify', *files], check=True, stdout=sp.DEVNULL)


def index(directory, keys, destination, private=None):
    files = sorted(directory.glob('*.apk'))
    require(files, 'empty ' + directory.name)
    verify(keys, *files)
    args = ['apk', '--keys-dir', keys, 'mkndx', '--compression', 'zstd:9',
            '--pkgname-spec', directory.name + '/${hash}/${name}-${version}.apk',
            '-o', destination]
    if private:
        args += ['--sign-key', private]
    result = sp.run([*args, *files], stderr=sp.PIPE, check=True)
    if private:
        verify(keys, destination)
    data = dump(destination)
    require(len(data['packages']) == len(files), 'incomplete index: ' + result.stderr.decode()[-300:])
    return data


def dump(path):
    return json.loads(sp.check_output(['apk', 'adbdump', '--format', 'json', path]))


def owner(item):
    if item['name'].startswith('linux-uflinux-'):
        return 'kernel'
    origin = item.get('origin', item['name'])
    return 'apps' if origin in APP_ORIGINS else 'uflinux'


def validate_horizon(architectures):
    """If supplied, both native APKs must have one version across all targets."""
    packages = {
        arch: [item for item in entries if item.get('origin', item['name']) == HORIZON_ORIGIN]
        for arch, entries in architectures.items()
    }
    if not any(packages.values()):
        return
    versions = set()
    for arch in ARCHES:
        entries = packages.get(arch, [])
        require(len(entries) == len(HORIZON_PACKAGES) and
                {item['name'] for item in entries} == HORIZON_PACKAGES and
                all(item['arch'] == arch for item in entries), f'{arch} missing the Horizon APK pair')
        versions.update(item['version'] for item in entries)
    require(len(versions) == 1, 'Horizon launcher and client versions must match across architectures')


def filename(item):
    name = f"{item['name']}-{item['version']}.apk"
    require(NAME.fullmatch(name), 'invalid package name')
    return name


def catalog(root, keys, private=None):
    """Rebuild independently on the VM. Never serve a caller-supplied catalog."""
    result = {}
    for arch in ARCHES:
        folder = root / arch
        target = folder / 'Packages.adb'
        if private:
            data = index(folder, keys, target, private)
        else:
            verify(keys, target)
            scratch = folder / 'check.adb'
            data = index(folder, keys, scratch)
            scratch.unlink()
            require(dump(target) == data, 'wrong index for ' + arch)
        result[arch] = {}
        for item in data['packages']:
            name = filename(item)
            require(item['arch'] in (arch, 'noarch'), 'wrong architecture')
            require(re.fullmatch('[a-f0-9]{40}|[a-f0-9]{64}', item['hashes']), 'invalid hash')
            require(name not in result[arch], 'duplicate ' + name)
            require((folder / name).is_file(), 'missing ' + name)
            item['project'] = owner(item)
            result[arch][name] = item
        items = result[arch].values()
        origins = {p.get('origin', p['name']) for p in items}
        require(APPS <= origins, f'{arch} missing {APPS - origins}')
        names = {p['name'] for p in items}
        require({'uflinux-release', 'uflinux-defaults', 'musl', 'apk-tools', 'libapk', 'apk-tools-static'} <= names, 'missing OS packages')
        require(('uflinux-nvidia' in names) == (arch == 'x86_64'), 'wrong NVIDIA userland')
        kernels = {p['name'] for p in items if p['project'] == 'kernel'}
        targets = {'x86_64': ['x86_64', 'virt-x86_64', 'nvidia'],
                   'aarch64': ['aarch64', 'virt-aarch64', 'dragon-q6a', 'rpi'],
                   'riscv64': ['riscv64', 'orangepi-rv2'],
                   'ppc64le': ['ppc64le'] if kernels else []}[arch]
        expected = set()
        for target in targets:
            kernel = 'linux-uflinux-' + target
            expected.update([kernel, kernel + '-modules'])
            for item in items:
                if item['name'] == kernel:
                    require(f"{kernel}-modules-{item['version']}.apk" in result[arch],
                            'kernel/module mismatch')
        if arch == 'x86_64':
            expected.add('linux-uflinux-nvidia-nvidia-open')
        require(kernels == expected, f'incorrect kernel set {arch}')
    validate_horizon({arch: entries.values() for arch, entries in result.items()})
    return result


def metadata(root, records):
    result = {}
    for arch in ARCHES:
        for name, item in records[arch].items():
            result[f'{arch}/{name}'] = [item['project'], sha(root / arch / name)]
        result[f'{arch}/Packages.adb'] = ['index', sha(root / arch / 'Packages.adb')]
    for project, names in EXTRA.items():
        for name in names:
            result[name] = [project, sha(root / name)]
    return result
