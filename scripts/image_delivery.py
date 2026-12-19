"""Whole-image SFTP delivery. A public URL is returned only after verification."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time
import urllib.request
import uuid

HOST = 'https://download.uflinux.org'


def sftp_request(directory, request, image):
    job = uuid.uuid4().hex
    meta, status = directory / 'request', directory / 'status'
    meta.write_text(json.dumps(request))
    host, port, user = (os.environ['REPO_SFTP_' + k] for k in ('HOST', 'PORT', 'USER'))
    if user != 'repo-uflinux':
        raise ValueError('Wrong release account')
    args = ['sftp', '-q', '-6', '-b', '-', '-P', port, '-i', str(directory / 'key'),
            '-oUserKnownHostsFile=' + str(directory / 'hosts'), '-oStrictHostKeyChecking=yes',
            '-oIdentitiesOnly=yes', '-oConnectTimeout=20', '-oServerAliveInterval=20',
            f'{user}@[{host}]']
    commands = []
    if image:
        commands.append(f'put "{image}" {job}.blob')
    commands.extend([f'put "{meta}" {job}.tmp', f'rename {job}.tmp {job}.image'])
    sp.run(args, input='\n'.join(commands) + '\n', text=True, check=True, stdout=sp.DEVNULL)
    for _ in range(120):
        time.sleep(4)
        if sp.run(args, input=f'get /status/image-{job} "{status}"\n', text=True,
                  stderr=sp.DEVNULL, stdout=sp.DEVNULL).returncode == 0:
            receipt = json.loads(status.read_text())
            print(f"Download server free space: {receipt['free']/2**30:.1f} GiB", flush=True)
            return receipt['result']
    raise TimeoutError('No image publication receipt')


@contextmanager
def connection():
    if os.environ.get('GITHUB_ACTIONS') == 'true':
        sp.run(['bash', 'repository/ipv6.sh'], check=True,
               env={k: v for k, v in os.environ.items() if k not in ('GH_TOKEN', 'DEPLOY_KEY') and not k.startswith('R2_')})
    with tempfile.TemporaryDirectory() as work:
        directory = Path(work)
        for file, key in [('key', 'DEPLOY_KEY'), ('hosts', 'REPO_SFTP_KNOWN_HOSTS')]:
            target = directory / file
            target.touch(mode=0o600)
            target.write_text(os.environ[key].strip() + '\n')
        yield directory


def deliver(tag, path, digest):
    size = path.stat().st_size
    data = dict(tag=tag, name=path.name, size=size, sha256=digest)
    with connection() as directory:
        for attempt in range(3):
            try:
                status = sftp_request(directory, dict(data, operation='check'), None)
                if status == 'upload':
                    status = sftp_request(directory, dict(data, operation='publish'), path)
                if status != 'published':
                    raise RuntimeError('Image refused. Check disk reserve, filename and digest')
                break
            except (sp.CalledProcessError, TimeoutError):
                if attempt == 2:
                    raise
                time.sleep(15)
    url = f'{HOST}/{tag}/{path.name}'
    for attempt in range(4):
        try:
            request = urllib.request.Request(url, headers={'Range': 'bytes=0-4095'})
            with urllib.request.urlopen(request, timeout=90) as response, path.open('rb') as local:
                end = min(size, 4096) - 1
                if (response.status != 206 or response.headers.get('Content-Range') != f'bytes 0-{end}/{size}'
                        or response.read(4097) != local.read(4096)):
                    raise ValueError('Download endpoint did not return the expected range')
            return url
        except (OSError, ValueError):
            if attempt == 3:
                raise
            time.sleep(15)
