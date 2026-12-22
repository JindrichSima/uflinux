#!/usr/bin/env python3
"""Set repository-scoped SFTP credentials from the local keyring, without logging values."""
import base64
import argparse
import json
from ipaddress import IPv6Address
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

from nacl.public import PublicKey, SealedBox
from feed import PROJECTS, URL

directory = Path.home() / '.config/uflinux-repo'
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--stdin', action='store_true', help='Read the GitHub token from stdin')
parser.add_argument('--project', choices=PROJECTS, action='append',
                    help='Configure only this publishing repository (repeatable)')
args = parser.parse_args()
if args.stdin:
    token = sys.stdin.read().strip()
else:
    token = subprocess.run(['secret-tool', 'lookup', 'service', 'github-uflinux',
                            'account', 'deployment'], capture_output=True,
                           timeout=30, text=True).stdout.strip()
if not token:
    raise SystemExit('Missing GitHub token in desktop keyring')


def api(path, method='GET', data=None):
    req = urllib.request.Request(base + path, method=method, headers={
        'Authorization': 'Bearer ' + token, 'Accept': 'application/vnd.github+json',
        'Content-Type': 'application/json', 'X-GitHub-Api-Version': '2022-11-28'},
        data=None if data is None else json.dumps(data).encode())
    try:
        with urllib.request.urlopen(req, timeout=30) as response:
            return json.loads(response.read() or 'null')
    except urllib.error.HTTPError as error:
        raise SystemExit(f'{project} {method} {path}: HTTP {error.code}') from None


for project in args.project or PROJECTS:
    base = f'https://api.github.com/repos/UFlinux-project/{project}/actions/'
    pub = api('secrets/public-key')
    box = SealedBox(PublicKey(base64.b64decode(pub['key'])))
    sealed = box.encrypt((directory / project).read_bytes())
    api('secrets/REPO_SFTP_PRIVATE_KEY', 'PUT', {
        'encrypted_value': base64.b64encode(sealed).decode(), 'key_id': pub['key_id']})
    api('secrets/REPO_SFTP_PRIVATE_KEY')
    existing = {v['name'] for v in api('variables?per_page=30')['variables']}
    for name, value in {
        'REPO_SFTP_HOST': str(IPv6Address((directory / 'host').read_text().strip())), 'REPO_SFTP_PORT': '22',
        'REPO_SFTP_USER': 'repo-' + project, 'APK_REPOSITORY_URL': URL,
        'REPO_SFTP_KNOWN_HOSTS': (directory / 'known_hosts').read_text().strip()
    }.items():
        api('variables/' + name if name in existing else 'variables',
            'PATCH' if name in existing else 'POST', {'name': name, 'value': value})
        if api('variables/' + name)['value'] != value:
            raise SystemExit(f'{project}: {name} mismatch')
    print(project, 'deployment secret metadata and all five variables verified')
