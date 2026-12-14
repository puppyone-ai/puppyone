"""Verify the app users actually install from each macOS delivery format."""
from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[4] / 'tools/release'))
import identity
import packaged


@contextmanager
def unpack(archive):
    with tempfile.TemporaryDirectory(prefix='puppyone-archive-') as folder:
        root = Path(folder)
        if archive.suffix == '.zip':
            subprocess.run(['ditto', '-x', '-k', archive, root], check=True, timeout=180)
            yield root
        else:
            mount = root / 'mounted'
            subprocess.run(['hdiutil', 'attach', '-readonly', '-nobrowse', '-mountpoint', mount,
                            archive], check=True, timeout=120)
            try:
                yield mount
            finally:
                subprocess.run(['hdiutil', 'detach', mount], check=True, timeout=60)


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def verify(directory, channel):
    name = identity.policy(channel)['name'] + '.app'
    source = directory / name
    executable = Path('Contents/MacOS') / packaged.EXECUTABLE
    expected = packaged.read_identity(source)
    if expected.get('channel') != channel:
        raise ValueError('Unexpected application channel')
    proofs = []
    for suffix in ('dmg', 'zip'):
        archive, = directory.glob(f'*.{suffix}')
        with unpack(archive) as root:
            app, = root.glob('*.app')
            if app.name != name or app.is_symlink() or digest(source / executable) != digest(app / executable):
                raise ValueError(f'Unexpected executable in {archive.name}')
            subprocess.run(['codesign', '--verify', '--deep', '--strict', app], timeout=90, check=True)
            if packaged.read_identity(app) != expected:
                raise ValueError(f'Unexpected build identity in {archive.name}')
            proofs.append({'archive': archive.name, 'sha256': digest(archive), 'channel': channel})
    return proofs


if __name__ == '__main__':
    print(json.dumps(verify(Path(sys.argv[1]).resolve(), sys.argv[2]), indent=2))
