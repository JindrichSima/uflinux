"""Remove superseded R2 objects only after publishing verified recovery links."""
import json
import re
import urllib.request

import r2_iso
from release_images import REPO, github, notes

API = f'https://api.github.com/repos/{REPO}/releases/'


def fetch(url):
    request = urllib.request.Request(url, headers={'User-Agent':'UFLinux-Downloads/1.0'})
    with urllib.request.urlopen(request, timeout=60) as response:
        return response.read(4 << 20)


def verified(record, release, info):
    name = record['name']
    digest = record['sha256']
    if (info['ContentLength'] != record['size'] or info['Metadata'].get('sha256') != digest
            or not re.fullmatch('[a-f0-9]{64}', digest)):
        return False
    assets = {x['name']: x for x in release['assets'] if x['state'] == 'uploaded'}
    if 'SHA256SUMS' not in assets:
        return False
    sums = fetch(assets['SHA256SUMS']['browser_download_url']).decode().splitlines()
    if [digest, name] not in [line.split() for line in sums]:
        return False
    parts = record['parts']
    if record.get('whole'):
        if parts:
            return False
        files = [(name, digest)]
    else:
        if len(parts) < 2:
            return False
        files = [(f'{name}.part{i:02d}', part) for i, part in enumerate(parts)]
    total = 0
    for filename, sha in files:
        asset = assets.get(filename)
        if (not asset or not re.fullmatch('[a-f0-9]{64}', sha)
                or asset.get('digest') != 'sha256:' + sha or asset['browser_download_url'] not in release['body']):
            return False
        total += asset['size']
    return total == record['size']


def retire(s3, latest, key):
    tag, _, name = key.partition('/')
    if tag == latest['tag_name'] or not re.fullmatch(r'v\d+\.\d+\.\d+(?:_(?:alpha|beta|rc)\d+)?', tag):
        return
    if key != r2_iso.key(tag):
        return
    release = github(API + 'tags/' + tag)
    if release['draft'] or not release['published_at'] or release['published_at'] >= latest['published_at']:
        return
    body = release['body'] or ''
    blocks = re.findall(r'<!-- uflinux-images-v1 (.+?) -->', body)
    if len(blocks) != 1:
        return
    records = {x['name']:x for x in json.loads(blocks[0])}
    item = records.get(name)
    if not item or item.get('provider') not in ('r2', 'github'):
        return
    info = s3.head_object(Bucket=r2_iso.BUCKET, Key=key)
    if not verified(item, release, info):
        print('Retaining', key, 'until backup verification passes')
        return
    item['provider'] = 'github'
    updated = notes(body, tag, records)
    if r2_iso.HOST + '/' + key in updated:
        return
    if updated != body:
        if github(release['url'])['body'] != body:
            raise RuntimeError('Release changed during retirement')
        github(release['url'], 'PATCH', {'body':updated})
    confirmation = github(release['url'])
    if confirmation['body'] != updated or not verified(item, confirmation, info):
        raise RuntimeError('Backup links not confirmed')
    s3.delete_object(Bucket=r2_iso.BUCKET, Key=key)
    print('Retired', key)


def main():
    latest = github(API + 'latest')
    site = json.loads(fetch('https://uflinux.org/releases.json'))
    tag = latest['tag_name']
    name = r2_iso.key(tag).split('/')[1]
    if latest['draft'] or latest['prerelease'] or site['tag'] != tag:
        return
    if not any(a['name'] == name and a['key'] == 'x86_64' and a['url'].endswith('/'+tag+'/'+name)
               for a in site['assets']):
        return
    client = r2_iso.client()
    for page in client.get_paginator('list_objects_v2').paginate(Bucket=r2_iso.BUCKET, Prefix='v'):
        for obj in page.get('Contents', []):
            if all(a['url'] != r2_iso.HOST + '/' + obj['Key'] for a in site['assets']):
                retire(client, latest, obj['Key'])


if __name__ == '__main__':
    main()
