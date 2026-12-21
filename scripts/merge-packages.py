#!/usr/bin/env python3
"""Validate and collect independently built package origins before signing."""
import argparse
import os
import json
from pathlib import Path
import shutil
import tempfile

import ananicy_sources
from builder import ARCHES, BUILD_KEY, CARGO_ORIGINS, CLANG_APORT_PROFILES, CLANG_APORTS, LOCK, PROFILE_ARCHES, PACKAGE_NAMES, link_or_copy, origins_for, package_revision, package_version, sha, unsigned_digest
from sbom import apk_metadata


def collect(out, arch, version, ananicy=None):
    out = Path(out).resolve()
    retain = os.environ.get("RETAIN_REBUILD_INPUTS", "true") == "true"
    shards = out / 'package-shards' / arch
    # An arch-limited origin (see builder.PACKAGE_ARCHES) has no shard at all here.
    if {p.name for p in shards.iterdir()} != set(origins_for(arch)):
        raise ValueError('All package shards are required')
    keys, packages, records, baseline, reused = {}, {}, {}, {}, []
    identity = None
    restore = os.getenv("RESTORE_V034") == "50768448538"
    revisions = {}
    for origin, expected_names in ((name, PACKAGE_NAMES[name]) for name in origins_for(arch)):
        shard = shards / origin
        source = shard / 'packages' / arch
        record = json.loads((shard / 'metadata' / arch / 'compile.json').read_text())
        expected_lock = LOCK
        if restore and origin not in ('apk-tools', 'uflinux-install'):
            expected_lock = {**LOCK, 'apk-tools': {'version': '3.0.13', 'revision': '100'}}
        if (record['arch'], record['version'], record['package'], record['sources']) != (arch, version, origin, expected_lock):
            raise ValueError('Mismatched build inputs in shard ' + origin)
        current_identity = [record[key] for key in ('source_commit', 'source_date_epoch', 'repository_url')]
        if restore:
            if origin == 'apk-tools':
                expected = ['976270d6bdea9d4f3d485fdbb1f2084cd59d3352', 1797881407]
            elif origin == 'uflinux-install':
                expected = [os.environ['GITHUB_SHA'], int(os.environ['SOURCE_DATE_EPOCH'])]
            elif origin == 'uflinux-settings':
                expected = ['6fb39305d9039971e92e5de22ddc0e6de6d27e18', 1797866593]
            elif origin == 'uflinux':
                expected = ['72bcc69de3b83a12b676fd8d6fd3c13cf1688c07', 1797878765]
            else:
                expected = ['c97bfbaf1e2e3ebb9c9a4f68c64d226fabe42506', 1797819380]
            if version != '0.3.4' or current_identity[:2] != expected:
                raise ValueError('Unexpected source revision for ' + origin)
            revisions[origin] = dict(zip(('source_commit', 'source_date_epoch'), expected))
            current_identity = current_identity[2:]
        if identity is not None and current_identity != identity:
            raise ValueError('Package shards come from different builds')
        identity = current_identity
        recorded_sources = record.get("ananicy_sources")
        if origin == ananicy_sources.PACKAGE or (ananicy is None and recorded_sources is not None):
            ananicy_sources.validate(recorded_sources)
        if ananicy is None:
            ananicy = recorded_sources
        if recorded_sources is not None and recorded_sources != ananicy:
            raise ValueError('Mismatched Ananicy sources in shard ' + origin)
        revision = package_revision(origin)
        upstream = package_version(origin, version, ananicy)
        names, payloads = set(), {}
        key = (source / BUILD_KEY).read_text()
        for package in sorted(source.glob('*.apk')):
            info = apk_metadata(package)
            if (info.get('origin'), info.get('pkgver')) != (origin, upstream + '-r' + revision) or info.get('arch') not in {arch, 'noarch'}:
                raise ValueError('Incorrect package metadata: ' + package.name)
            if package.name != info['pkgname'] + '-' + info['pkgver'] + '.apk' or info['pkgname'] in names or package.name in packages:
                raise ValueError('Duplicate or invalid package: ' + package.name)
            relative = str(package.relative_to(shard))
            if record['files'].get(relative, {}).get('sha256') != sha(package):
                raise ValueError('Package differs from compilation record: ' + package.name)
            names.add(info['pkgname'])
            packages[package.name] = package
            keys[package.name] = key
            payloads[package.name] = unsigned_digest(package)
        if names != expected_names:
            raise ValueError('Incomplete or unexpected package set for ' + origin)
        inputs = shard / 'inputs' / arch
        required = {'build-apks.tar.gz', 'sources.tar.gz'}
        if origin == 'musl' and arch in PROFILE_ARCHES:
            required.add('musl-bolt-profiles.tar.gz')
        if origin in CARGO_ORIGINS:
            required.add('cargo-sources.tar.gz')
        if origin in CLANG_APORTS and arch in PROFILE_ARCHES:
            required.add(CLANG_APORT_PROFILES)
        if record.get('settings_pgo'):
            if origin != 'uflinux-settings' or arch not in PROFILE_ARCHES:
                raise ValueError('Unexpected Settings optimization shard')
            required.add('settings-pgo-profiles.tar.gz')
        archives = {p.name for p in inputs.glob('*.tar.gz')}
        if arch not in PROFILE_ARCHES and archives & {
                CLANG_APORT_PROFILES, 'musl-bolt-profiles.tar.gz', 'settings-pgo-profiles.tar.gz'}:
            raise ValueError('Unexpected optimization profiles for ' + arch)
        if retain and not required.issubset(archives):
            raise ValueError('Missing rebuild inputs for ' + origin)
        if arch == 'x86_64':
            if record.get('reused'):
                reused.append(origin)
            else:
                proof = json.loads((shard / 'metadata' / arch / 'reproducibility.json').read_text())
                if not proof.get('fresh_compiler_target') or not proof.get('matched') or proof.get('baseline') != payloads or proof.get('rebuilt') != payloads:
                    raise ValueError('Reproducibility proof does not cover shard ' + origin)
            baseline.update(payloads)
        records[origin] = record
    # Nothing is copied into the signing input until the entire set validates.
    destination = out / 'packages' / arch
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='merged-', dir=destination.parent) as temporary:
        staging = Path(temporary)
        for name, package in packages.items():
            link_or_copy(package, staging / name)
        (staging / 'build-keys.json').write_text(json.dumps(keys, indent=2) + '\n')
        # Legacy callers use this key only as a fallback. build-keys.json selects
        # the exact shard key for each input APK during cryptographic verification.
        (staging / BUILD_KEY).write_text(next(iter(keys.values())))
        if destination.exists():
            shutil.rmtree(destination)
        staging.rename(destination)
        # TemporaryDirectory tolerates the renamed directory during cleanup.
    metadata = out / 'metadata' / arch
    metadata.mkdir(parents=True, exist_ok=True)
    for origin in origins_for(arch):
        shard = shards / origin
        shutil.copytree(shard / 'metadata' / arch, metadata / 'package-shards' / origin, dirs_exist_ok=True)
        if not retain:
            continue
        target = out / 'inputs' / arch / origin
        if target.exists():
            shutil.rmtree(target)
        shutil.copytree(shard / 'inputs' / arch, target)
    merged = dict(records['uflinux-install'] if restore else next(iter(records.values())))
    if restore:
        merged.update(package_sources=revisions, restored_runs=[50768448538, 50833221223, 50872834578, 50881049474])
    merged.update(package=None, package_shards=list(origins_for(arch)), reused=reused, ananicy_sources=ananicy, files={
        'packages/' + arch + '/' + name: {'sha256': sha(package), 'bytes': package.stat().st_size}
        for name, package in packages.items()})
    (metadata / 'compile.json').write_text(json.dumps(merged, indent=2) + '\n')
    if arch == 'x86_64':
        (metadata / 'reproducibility.json').write_text(json.dumps({
            'arch': arch, 'version': version, 'fresh_compiler_target': True,
            'signature_streams_excluded': True, 'baseline': baseline, 'rebuilt': baseline,
            'matched': True, 'package_shards': list(origins_for(arch)), 'reused': reused}, indent=2) + '\n')
    compiled = len(origins_for(arch)) - len(reused)
    print(f'Collected {len(packages)} APKs from {compiled} independent {arch} jobs'
          + (f' and {len(reused)} reused origins' if reused else ''))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--arch', choices=ARCHES, required=True)
    parser.add_argument('--version', required=True)
    parser.add_argument('--outdir', default='out')
    parser.add_argument('--ananicy-inputs', type=Path)
    args = parser.parse_args()
    directory = args.ananicy_inputs or os.environ.get("UFLINUX_ANANICY_INPUTS")
    manifest = ananicy_sources.read_bundle(Path(directory)) if directory else None
    collect(args.outdir, args.arch, args.version, manifest)


if __name__ == '__main__':
    main()
