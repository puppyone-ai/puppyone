#!/usr/bin/env python3
"""Refresh and sign a local macOS dev wrapper after cargo build -p po-app --bins.

Pass the existing target/debug/*.app as the only argument. The profile, icon
and bundle ID stay the same. Use a local Apple Development identity so privacy
grants can follow changes to the binary. Never sign Cargo's hard links, modify
the keychain, or fall back to an ad-hoc identity.
"""
import argparse
import json
from pathlib import Path
import plistlib
import shutil
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('app', type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    dev = (root / 'target/debug').resolve()
    app = args.app.resolve(strict=True)
    if app.parent != dev or app.suffix != '.app' or args.app.is_symlink():
        parser.error('Expected a local target/debug/*.app wrapper')
    contents = app / 'Contents'
    info = plistlib.loads((contents / 'Info.plist').read_bytes())
    exe = 'puppy-one-rust'
    if (not info['CFBundleIdentifier'].startswith('local.puppyone.gpui.')
            or info['CFBundleExecutable'] != exe or info['CFBundleName'] != app.stem):
        parser.error('Expected the local GPUI development bundle')
    build = json.loads(subprocess.check_output([dev / exe, '--puppyone-build-identity']))
    if build['channel'] != 'dev' or build['runtime'] != 'gpui':
        parser.error('Only GPUI development builds are supported')
    info['CFBundleVersion'] = info['CFBundleShortVersionString'] = build['version']
    info['PuppyOneDevelopmentCommit'] = subprocess.check_output(
        ['git', 'rev-parse', 'HEAD'], cwd=root, text=True).strip()

    with tempfile.TemporaryDirectory(dir=dev) as tmp:
        staged = Path(tmp) / app.name
        mac = staged / 'Contents/MacOS'
        resources = staged / 'Contents/Resources'
        mac.mkdir(parents=True)
        resources.mkdir()
        (staged / 'Contents/Info.plist').write_bytes(plistlib.dumps(info))
        for name in (exe, 'puppyone'):
            shutil.copy(dev / name, mac / name)
        shutil.copyfile(dev / 'desktop-cloud.json', resources / 'desktop-cloud.json')
        icon = contents / 'Resources/icon.icns'
        if icon.is_file():
            shutil.copyfile(icon, resources / icon.name)
        for target in [mac / 'puppyone', staged]:
            subprocess.run(['/usr/bin/codesign', '--force', '--sign', 'Apple Development',
                            '--timestamp=none', target], check=True)
        subprocess.run(['/usr/bin/codesign', '--verify', '--deep', '--strict', staged], check=True)

        # Replace only the generated wrapper files. Leave the Cargo outputs,
        # isolated user profile and any unrelated files alone.
        for file in sorted(staged.rglob('*')):
            if file.is_file():
                dest = app / file.relative_to(staged)
                if not dest.parent.resolve().is_relative_to(app):
                    parser.error('Refusing an external destination')
                dest.parent.mkdir(exist_ok=True, parents=True)
                file.replace(dest)
        subprocess.run(['/usr/bin/codesign', '--verify', '--deep', '--strict', app], check=True)
    print(f"Signed {app.name} at {info['PuppyOneDevelopmentCommit'][:9]}")


if __name__ == '__main__':
    main()
