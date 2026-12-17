"""Retire downloads only after verifying the public GitHub backups."""
import json
import re

from image_delivery import connection, sftp_request
from release_images import REPO, github

API = f'https://api.github.com/repos/{REPO}/releases/'


def backed_up(record, release):
    if release['tag_name'] != record['tag'] or release['draft']:
        return False
    assets = {x['name']: x for x in release['assets'] if x['state'] == 'uploaded'}
    name = record['name']
    checksum = 'SHA256SUMS' if name.endswith('.iso') else name + '.sha256'
    if checksum not in assets:
        return False
    body = release['body'] or ''
    block = re.search(r'<!-- uflinux-images-v1 (.+?) -->', body)
    if not block:
        return False
    for image in json.loads(block[1]):
        if any(image[k] != record[k] for k in ('name', 'sha256', 'size')):
            continue
        parts = image.get('parts', [])
        total = 0
        for i, digest in enumerate(parts):
            key = f'{name}.part{i:02d}'
            asset = assets.get(key)
            if (not asset or not re.fullmatch('[0-9a-f]{64}', digest)
                    or asset.get('digest') != 'sha256:' + digest
                    or asset['browser_download_url'] not in body):
                return False
            total += asset['size']
        return len(parts) >= 2 and total == record['size']
    return False


def main():
    latest = github(API + 'latest')
    tag = latest['tag_name']
    if latest['draft'] or latest['prerelease'] or not latest['published_at']:
        raise ValueError('Expected published release')
    with connection() as directory:
        inventory = sftp_request(directory, dict(operation='inventory'), None)
        if not isinstance(inventory, list):
            raise RuntimeError('No verified inventory')
        releases = {}
        for item in inventory:
            old = item['tag']
            if old == tag:
                continue
            if not re.fullmatch(r'v[0-9]+[.][0-9]+[.][0-9]+(?:_(?:alpha|beta|rc)[0-9]+)?', old):
                raise ValueError('Invalid release tag')
            if old not in releases:
                releases[old] = github(API + 'tags/' + old)
            release = releases[old]
            if (not release['published_at'] or release['published_at'] >= latest['published_at']
                    or not backed_up(item, release)):
                print('Retained', item['name'], 'until a complete backup exists')
                continue
            request = dict(item, operation='retire', current=tag)
            result = sftp_request(directory, request, None)
            if result not in ('retained', 'retired'):
                raise RuntimeError('Server rejected retirement for ' + item['name'])
            print(result, item['name'])


if __name__ == '__main__':
    main()
