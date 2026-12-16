"""Build the version-matched runtime for a locally linked GPUI window.

Only compiler metadata and the compiled desktop runtime are needed. No app
source, checkout-dependent -L paths or executable build scripts in the kit.
"""
import argparse
import hashlib
import io
import json
import os
import shutil
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[2]
ARCHIVE = 'native-ui-sdk.tar.gz'
PUBLIC = {'po_ui_templates', 'puppyone_ui', 'gpui_kit', 'puppyone_desktop'}


def collect(lines):
    files, public = {}, {}
    for line in lines:
        data = json.loads(line)
        if data.get('reason') != 'compiler-artifact':
            continue
        target = data['target']
        paths = [Path(f) for f in data['filenames']]
        if target['name'] == 'puppyone_desktop':
            kinds = ('.dylib', '.dll', '.so')
        elif 'proc-macro' in target['kind']:
            kinds = ('.dylib', '.dll', '.so')
        else:
            # Mixed cdylib/rlib targets may not have a separate rmeta file.
            kinds = ('.rmeta', '.rlib')
        match = next((p for ext in kinds for p in paths if p.suffix == ext), None)
        if match:
            files[match.name] = match
            if target['name'] in PUBLIC:
                public[target['name']] = match.name
        for path in paths:
            if path.name.endswith('.dll.lib'):
                files[path.name] = path
    if set(public) != PUBLIC:
        raise ValueError(f'Missing native SDK crates: {PUBLIC - public.keys()}')
    return files, public


def build(resources, *, env=None, capture=False, profile='dev'):
    env = os.environ.copy() if env is None else env
    compiler = subprocess.check_output(['rustc', '-vV'], env=env, cwd=ROOT)
    features = 'native-ui-sdk' + (',dev-capture' if capture else '')
    cmd = ['cargo', 'rustc', '--locked', '-p', 'po-app', '--lib', '--crate-type', 'dylib',
           '--profile', profile, '--features', features, '--message-format=json-render-diagnostics',
           '--', '-Cprefer-dynamic', '-Cstrip=none']
    if sys.platform == 'darwin':
        cmd.append('-Clink-arg=-Wl,-install_name,@rpath/libpuppyone_desktop.dylib')
    output = subprocess.check_output(cmd, env=env, cwd=ROOT)
    files, public = collect(output.splitlines())
    resources = Path(resources)
    resources.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=resources) as path:
        archive = Path(path) / ARCHIVE
        with tarfile.open(archive, 'w:gz', compresslevel=2) as kit:
            for name, dependency in sorted(files.items()):
                kit.add(dependency, arcname=name, recursive=False)
            for name, data in [('rustc.txt', compiler), ('externs.txt', ''.join(
                    f'{key}={value}\n' for key, value in sorted(public.items())).encode())]:
                entry = tarfile.TarInfo(name)
                entry.size = len(data)
                kit.addfile(entry, io.BytesIO(data))
        digest = hashlib.sha256()
        with archive.open('rb') as f:
            for chunk in iter(lambda: f.read(1024 * 1024), b''):
                digest.update(chunk)
        archive.replace(resources / ARCHIVE)
        (resources / 'native-ui-rustc.txt').write_bytes(compiler)
        (resources / 'native-ui-sdk.sha256').write_text(digest.hexdigest())


def stage(target, stamps, *destinations, skip_build=False):
    """Stage the SDK from the same build tree as the channel-stamped app."""
    source = target / 'native-ui'
    if not skip_build:
        build(source, env={**os.environ, **stamps, 'CARGO_TARGET_DIR': str(target)},
              profile='native-sdk')
    for folder in destinations:
        for name in [ARCHIVE, 'native-ui-sdk.sha256', 'native-ui-rustc.txt']:
            if not (source / name).is_file():
                raise SystemExit('Missing matching native UI SDK. Rebuild without --skip-build.')
            shutil.copy2(source / name, folder / name)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('resources', type=Path)
    parser.add_argument('--capture', action='store_true')
    args = parser.parse_args()
    build(args.resources, capture=args.capture)
