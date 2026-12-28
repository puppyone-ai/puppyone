"""Split the final signed SDK once, and publish exactly those bytes before the app.

The installed app pins the whole archive and each immutable part. There is no
mutable "latest SDK" URL or remotely supplied executable manifest.
"""
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

PART_BYTES = 64 * 1024 * 1024
MAX_PARTS = 32
ARCHIVE = 'native-ui-sdk.tar.gz'
CHECKSUM = 'native-ui-sdk.sha256'
PARTS = 'native-ui-sdk.parts'
CHANNELS = {
    'stable': ('puppyone-desktop', 'desktop/creative-sdk'),
    'internal': ('puppyone-desktop-internal', 'desktop/internal/creative-sdk'),
}


def detach(resources, out):
    """Call after SDK signing, before app signing, archiving or NSIS staging."""
    source = resources / ARCHIVE
    digest = hashlib.sha256()
    parts = []
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        tmp = Path(tmp)
        with source.open('rb') as stream:
            while data := stream.read(PART_BYTES):
                if len(parts) >= MAX_PARTS:
                    raise ValueError('Creative SDK exceeds the supported download limit')
                digest.update(data)
                key = hashlib.sha256(data).hexdigest()
                (tmp / f'{key}.part').write_bytes(data)
                parts.append(f'{key} {len(data)}\n')
        if not parts or digest.hexdigest() != (resources / CHECKSUM).read_text().strip():
            raise ValueError('Mismatched Creative SDK before packaging')
        (tmp / CHECKSUM).write_text(digest.hexdigest())
        (tmp / PARTS).write_bytes(''.join(parts).encode())
        # Never leave an old sidecar in a repeated local build.
        dest = out / 'creative-sdk'
        if dest.exists():
            shutil.rmtree(dest)
        tmp.rename(dest)
    shutil.copyfile(dest / PARTS, resources / PARTS)
    source.unlink()


def verify(folder):
    digest = hashlib.sha256()
    files = {}
    lines = (folder / PARTS).read_text().splitlines()
    if not 1 <= len(lines) <= MAX_PARTS:
        raise ValueError('Invalid Creative SDK part count')
    for line in lines:
        key, size = line.split()
        if not re.fullmatch('[0-9a-f]{64}', key) or not 0 < int(size) <= PART_BYTES:
            raise ValueError('Invalid SDK part')
        file = folder / f'{key}.part'
        if file.is_symlink() or file.stat().st_size != int(size):
            raise ValueError('Unexpected SDK part size')
        data = file.read_bytes()
        if hashlib.sha256(data).hexdigest() != key:
            raise ValueError('Mismatched SDK part')
        digest.update(data)
        files[key] = file
    if digest.hexdigest() != (folder / CHECKSUM).read_text().strip():
        raise ValueError('Mismatched SDK archive')
    return files


def publish(folder, channel):
    bucket, prefix = CHANNELS[channel]
    account = os.environ['CLOUDFLARE_ACCOUNT_ID']
    if os.environ['R2_BUCKET'] != bucket or not re.fullmatch('[a-fA-F0-9]{32}', account):
        raise ValueError('Incorrect SDK release destination')
    files = verify(folder)
    endpoint = f'https://{account}.r2.cloudflarestorage.com'
    for key, file in files.items():
        uri = f'{prefix}/{key}.part'
        target = f's3://{bucket}/{uri}'
        subprocess.run(['aws', 's3', 'cp', str(file), target, '--endpoint-url', endpoint,
                        '--only-show-errors', '--content-type', 'application/octet-stream',
                        '--cache-control', 'public,max-age=31536000,immutable' if channel == 'stable'
                        else 'private,no-store'], check=True)
        with tempfile.TemporaryDirectory() as tmp:
            copy = Path(tmp) / 'part'
            for attempt in range(4):
                if channel == 'stable':
                    cmd = ['curl', '--fail', '--silent', '--show-error', '--max-time', '180',
                           '--max-filesize', str(PART_BYTES), '--output', str(copy),
                           f'https://downloads.puppyone.ai/{uri}']
                else:
                    cmd = ['aws', 's3', 'cp', target, str(copy), '--endpoint-url', endpoint,
                           '--only-show-errors']
                if subprocess.run(cmd).returncode == 0:
                    with copy.open('rb') as stream:
                        if hashlib.file_digest(stream, 'sha256').hexdigest() == key:
                            break
                time.sleep(2 ** attempt)
            else:
                raise ValueError(f'Could not verify SDK delivery for {uri}')


if __name__ == '__main__':
    action, folder, *channels = sys.argv[1:]
    if action == 'verify':
        verify(Path(folder))
    elif action == 'publish':
        publish(Path(folder), *channels)
    else:
        raise SystemExit('Expected verify or publish')
