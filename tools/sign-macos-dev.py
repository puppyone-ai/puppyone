#!/usr/bin/env python3
"""Refresh and sign a local macOS dev wrapper after cargo build -p po-app --bins.

Pass the existing target/debug/*.app as the only argument. Refresh its dev icon
and keep the profile and bundle ID. Use a local Apple Development identity so privacy
grants can follow changes to the binary. Never sign Cargo's hard links, modify
the keychain, or fall back to an ad-hoc identity.
"""
import argparse
import ctypes
import fcntl
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent / 'release'))
import icon  # noqa: E402


def signed_requirement(app):
    """Preserve the old app's identity when refreshing a signed wrapper."""
    if not (app / 'Contents/_CodeSignature/CodeResources').is_file():
        return None
    result = subprocess.check_output(
        ['/usr/bin/codesign', '-d', '-r-', app], stderr=subprocess.STDOUT, text=True)
    for line in result.splitlines():
        if line.startswith('designated => '):
            requirement = line.removeprefix('designated => ').strip()
            if requirement.startswith('cdhash '):
                return None  # Linker signatures cannot survive a rebuild.
            return requirement
    raise SystemExit('Existing signed development app has no designated requirement')


def source_stamp(paths):
    # This is only a cache key. The actual trust decision is codesign --verify.
    stamp = {}
    for path in paths:
        stat = path.stat()
        stamp[path.name] = f'{stat.st_ino}:{stat.st_size}:{stat.st_mtime_ns}'
    return stamp


def swap_contents(first, second):
    # macOS renamex_np(RENAME_SWAP) publishes a complete, signed Contents
    # tree without removing the registered .app or exposing a partial update.
    rename = ctypes.CDLL(None, use_errno=True).renamex_np
    rename.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint]
    rename.restype = ctypes.c_int
    if rename(os.fsencode(first), os.fsencode(second), 0x00000002):
        code = ctypes.get_errno()
        raise OSError(code, os.strerror(code))


def stage_wrapper(contents, staged):
    for directory in (contents, contents / 'MacOS', contents / 'Resources'):
        if directory.is_symlink():
            raise SystemExit(f'Unexpected redirected directory: {directory}')
    # The SDK and any other bundled resources must be part of the signature.
    # Exclude replaceable paths before copying so a legacy link is never written
    # through and the linker-owned executables are never signed in place.
    generated = {
        contents: {'Info.plist', '_CodeSignature'},
        contents / 'MacOS': {'puppy-one-rust', 'puppyone'},
        contents / 'Resources': {'desktop-cloud.json', 'icon.icns', '.icon.blake3'},
    }
    shutil.copytree(contents, staged / 'Contents', symlinks=True,
                    ignore=lambda folder, names: generated.get(Path(folder), set()))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('app', type=Path)
    parser.add_argument('--ensure', action='store_true', help='Reuse a verified, up-to-date wrapper')
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    dev = (root / 'target/debug').resolve()
    app = args.app.resolve(strict=True)
    if app.parent != dev or app.suffix != '.app' or args.app.is_symlink():
        parser.error('Expected a local target/debug/*.app wrapper')
    with (dev / f'.{app.name}.sign.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        refresh(root, dev, app, args.ensure)


def refresh(root, dev, app, ensure):
    contents = app / 'Contents'
    info = plistlib.loads((contents / 'Info.plist').read_bytes())
    exe = 'puppy-one-rust'
    if (not info['CFBundleIdentifier'].startswith('local.puppyone.gpui.')
            or info['CFBundleExecutable'] != exe or info['CFBundleName'] != app.stem):
        raise SystemExit('Expected the local GPUI development bundle')
    sources = [dev / name for name in (exe, 'puppyone', 'desktop-cloud.json')]
    sources.append(icon.source_for('dev'))
    stamp = source_stamp(sources)
    previous = signed_requirement(app)
    verify = ['/usr/bin/codesign', '--verify', '--deep', '--strict']
    if previous:
        verify.extend(['-R', '=' + previous])
        if ensure and info.get('PuppyOneDevelopmentSources') == stamp:
            subprocess.run([*verify, app], check=True)
            return

    build = json.loads(subprocess.check_output([dev / exe, '--puppyone-build-identity']))
    if build['channel'] != 'dev' or build['runtime'] != 'gpui':
        raise SystemExit('Only GPUI development builds are supported')
    info['CFBundleVersion'] = info['CFBundleShortVersionString'] = build['version']
    info['PuppyOneDevelopmentCommit'] = subprocess.check_output(
        ['git', 'rev-parse', 'HEAD'], cwd=root, text=True).strip()

    info['PuppyOneDevelopmentSources'] = stamp
    with tempfile.TemporaryDirectory(dir=dev) as tmp:
        staged = Path(tmp) / app.name
        mac = staged / 'Contents/MacOS'
        resources = staged / 'Contents/Resources'
        stage_wrapper(contents, staged)
        mac.mkdir(exist_ok=True)
        resources.mkdir(exist_ok=True)
        icon.build_for('dev', staged)
        info['CFBundleIconFile'] = 'icon.icns'
        (staged / 'Contents/Info.plist').write_bytes(plistlib.dumps(info))
        for name in (exe, 'puppyone'):
            shutil.copy(dev / name, mac / name)
        shutil.copyfile(dev / 'desktop-cloud.json', resources / 'desktop-cloud.json')
        for target in [mac / 'puppyone', staged]:
            subprocess.run(['/usr/bin/codesign', '--force', '--sign', 'Apple Development',
                            '--timestamp=none', target], check=True)
        subprocess.run([*verify, staged], check=True)
        if source_stamp(sources) != stamp:
            raise SystemExit('Cargo outputs changed during signing. Run the build again.')
        swap_contents(staged / 'Contents', contents)
        try:
            subprocess.run([*verify, app], check=True)
        except BaseException:
            swap_contents(staged / 'Contents', contents)
            raise
    print(f"Signed {app.name} at {info['PuppyOneDevelopmentCommit'][:9]}")


if __name__ == '__main__':
    main()
