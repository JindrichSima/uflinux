"""Publish an immutable live ISO and verify the bytes at its public address."""
import hashlib
import os
import re
import time
import urllib.request

HOST = 'https://download2.uflinux.org'
BUCKET = 'uflinux-iso'


def key(tag):
    if not re.fullmatch(r'v\d+\.\d+\.\d+(?:_(?:alpha|beta|rc)\d+)?', tag):
        raise ValueError('Invalid ISO tag')
    return f'{tag}/uflinux-{tag[1:]}-x86_64.iso'


def client():
    import boto3
    from botocore.config import Config
    return boto3.client('s3', region_name='auto', endpoint_url=os.environ['R2_ENDPOINT'],
                        aws_access_key_id=os.environ['R2_ACCESS_KEY_ID'],
                        aws_secret_access_key=os.environ['R2_SECRET_ACCESS_KEY'],
                        config=Config(retries={'mode':'standard', 'max_attempts':4},
                                      request_checksum_calculation='when_required'))


def publish(s3, path, digest, name):
    from boto3.s3.transfer import TransferConfig
    from botocore.exceptions import ClientError
    try:
        info = s3.head_object(Bucket=BUCKET, Key=name)
    except ClientError as error:
        if error.response['ResponseMetadata']['HTTPStatusCode'] != 404:
            raise
        s3.upload_file(str(path), BUCKET, name, ExtraArgs={
            'ContentType':'application/x-iso9660-image', 'ContentDisposition':'attachment',
            'CacheControl':'public, max-age=31536000, immutable', 'Metadata':{'sha256':digest}},
            Config=TransferConfig(multipart_threshold=16 << 20, multipart_chunksize=64 << 20,
                                  max_concurrency=4))
        info = s3.head_object(Bucket=BUCKET, Key=name)
    size = path.stat().st_size
    if info['ContentLength'] != size or info['Metadata'].get('sha256') != digest:
        raise ValueError('R2 object conflicts with release')
    url = HOST + '/' + name
    with urllib.request.urlopen(url, timeout=120) as response:
        if (response.status != 200 or int(response.headers['Content-Length']) != size
                or hashlib.file_digest(response, 'sha256').hexdigest() != digest):
            raise ValueError('Public ISO checksum mismatch')
    start = max(0, size - 4096)
    req = urllib.request.Request(url, headers={'Range':f'bytes={start}-'})
    with urllib.request.urlopen(req, timeout=90) as response, path.open('rb') as local:
        local.seek(start)
        if (response.status != 206 or response.headers['Content-Range'] != f'bytes {start}-{size-1}/{size}'
                or response.read(4097) != local.read()):
            raise ValueError('Public ISO range mismatch')
    return url


def deliver(tag, path, digest):
    for delay in (5, 20, 0):
        try:
            return publish(client(), path, digest, key(tag))
        except Exception as error:
            print(f'::warning::R2 verification failed ({type(error).__name__})')
            if delay:
                time.sleep(delay)
    print('::warning::Using standard release delivery for x86_64')
    return None
