"""Reassemble an existing GitHub release's split disks without rebuilding it."""
import os
from pathlib import Path
import re
import subprocess
import tempfile

from image_delivery import deliver
from release_images import REPO, checksum, github, notes


def restore(tag):
    if not re.fullmatch(r'v\d+\.\d+\.\d+', tag):
        raise ValueError('Expected stable release tag')
    url = f'https://api.github.com/repos/{REPO}/releases/latest'
    release = github(url)
    if release['tag_name'] != tag:
        raise ValueError('Only restore the latest release')
    assets = {x['name']: x for x in release['assets'] if x['state'] == 'uploaded'}
    records = {}
    for fs in ('f2fs', 'xfs'):
        name = f'uflinux-{tag[1:]}-pc-{fs}-x86_64.img.zst'
        with tempfile.TemporaryDirectory() as work:
            def download(suffix):
                asset = assets[name + suffix]
                path = Path(work) / asset['name']
                subprocess.run(['curl', '-fsSL', '--retry', '4', '--proto', '=https',
                                '-o', path, asset['browser_download_url']], check=True)
                if 'sha256:' + checksum(path) != asset['digest']:
                    raise ValueError('Bad asset ' + path.name)
                return path
            digest, filename = download('.sha256').read_text().split()
            path = Path(work) / name
            parts = []
            with path.open('wb') as out:
                while name + (suffix := f'.part{len(parts):02d}') in assets:
                    part = download(suffix)
                    parts.append(assets[part.name]['digest'].removeprefix('sha256:'))
                    with part.open('rb') as stream:
                        while block := stream.read(1024 * 1024):
                            out.write(block)
                    part.unlink()
            if filename != name or len(parts) < 2 or checksum(path) != digest:
                raise ValueError('Incomplete disk image')
            print(deliver(tag, path, digest), flush=True)
            records[name] = dict(name=name, size=path.stat().st_size, sha256=digest, parts=parts)
    if github(url)['body'] != release['body']:
        raise RuntimeError('Release changed during restoration')
    body = release['body']
    if tag == 'v0.3.2' and '**PC disk images** — Download both parts' in body:
        body = body.split('**PC disk images** — Download both parts')[0].rstrip()
    updated = notes(body, tag, records)
    if updated != release['body']:
        github(release['url'], 'PATCH', {'body': updated})


if __name__ == '__main__':
    restore(os.environ['TAG'])
