"""Small signed transport fixture, not a product, candidate or signing receipt."""
import argparse
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import sys
import tempfile
import time

import smoke_windows_nsis as smoke

sys.path.insert(0, str(smoke.ROOT / 'tools/release'))
from targets import windows  # noqa: E402

VERSIONS = ('0.4.90', '0.4.91')
NAME = 'PuppyOneMechanismTest'
POLICY = dict(name=NAME, scheme='puppyone-mechanism-test', id='ai.puppyone.ci.mechanism')
KEYS = (rf"Software\Classes\{POLICY['scheme']}",
        rf"Software\Microsoft\Windows\CurrentVersion\Uninstall\{POLICY['id']}")


def prepare(work, out):
    # The full installer template is used verbatim. Only the payload is tiny.
    compiler = Path(os.environ['WINDIR']) / 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
    out.mkdir()
    thumbprint = smoke.create_ci_signing_cert(work / 'ci-signing.pfx', secrets.token_hex(24))
    try:
        signing = dict(mode='thumbprint', thumbprint=thumbprint, timestamp_url='none')
        for version in VERSIONS:
            stage = work / version
            stage.mkdir()
            code = work / f'{version}.cs'
            code.write_text('using System; class Fixture { static void Main() { '
                            f'Console.WriteLine("{version}");' + ' } }')
            exe = stage / windows.EXECUTABLE
            subprocess.run([compiler, '/nologo', '/target:exe', '/platform:x64',
                            f'/out:{exe}', code], check=True, timeout=45)
            windows.sign_binary(exe, signing)
            shutil.copy2(exe, stage / 'puppyone.exe')
            installer = out / f'puppyone-{version}-x64-setup.exe'
            script = windows.render_nsis(work / f'{version}.nsi', release={'version': version},
                                         policy=POLICY, stage_dir=stage, out_installer=installer)
            subprocess.run(['makensis', '/V2', script], check=True, timeout=60)
            windows.sign_binary(installer, signing)
        windows.feed.write(out, 'stable', VERSIONS[1], [installer], target_os='win')
        (out / 'ci-signing.cer').write_bytes((work / 'ci-signing.cer').read_bytes())
    finally:
        smoke.remove_ci_signing_cert(thumbprint)


def user_path():
    import winreg
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, 'Environment') as key:
        try:
            return winreg.QueryValueEx(key, 'Path')
        except FileNotFoundError:
            return ('', None)


def verify_version(app, version):
    if user_path()[0].lower().split(';').count(str(app.parent).lower()) != 1:
        raise ValueError('Expected a single per-user CLI path')
    if subprocess.check_output([app.with_name('puppyone.exe')], text=True, timeout=15).strip() != version:
        raise ValueError('Unexpected bundled CLI version')
    value = subprocess.check_output([app], text=True, timeout=15).strip()
    if value != version or not all(smoke.check_hkcu_key_exists(k) for k in KEYS):
        raise ValueError('wrong installed program or missing NSIS registration')


def exercise(folder):
    if (os.environ.get('PUPPYONE_CI_UPDATE_PROBE') != '1'
            or smoke.pair_digest(folder, 'light') != os.environ['NSIS_PAIR_DIGEST']):
        raise ValueError('untrusted lightweight fixture or missing probe')
    directory = Path(os.environ['LOCALAPPDATA']) / 'Programs' / NAME
    app = directory / windows.EXECUTABLE
    uninstaller = directory / 'Uninstall.exe'
    if directory.exists() or any(smoke.check_hkcu_key_exists(k) for k in KEYS):
        raise ValueError('a clean disposable Windows runner is required')
    before = user_path()
    thumbprint = smoke.trust_pair(folder)
    try:
        try:
            smoke.run([folder / f'puppyone-{VERSIONS[0]}-x64-setup.exe', '/S'], timeout=60)
            verify_version(app, VERSIONS[0])
            smoke.run_updater(folder, app, light=True)
            verify_version(app, VERSIONS[1])
        finally:
            if uninstaller.is_file():
                smoke.run([uninstaller, '/S'], timeout=60)
                smoke.wait_for_file(directory, should_exist=False)
        if directory.exists() or any(smoke.check_hkcu_key_exists(k) for k in KEYS):
            raise ValueError('NSIS uninstall left files or registry keys')
        if user_path() != before:
            raise ValueError('Uninstall changed unrelated PATH entries')
    finally:
        smoke.remove_ci_signing_cert(thumbprint)


def main():
    if sys.platform != 'win32' or os.getenv('GITHUB_ACTIONS') != 'true':
        raise SystemExit('Use only on disposable hosted Windows runners')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', choices=['prepare', 'exercise'])
    parser.add_argument('directory', type=Path)
    args = parser.parse_args()
    start = time.monotonic()
    passed = False
    try:
        if args.mode == 'prepare':
            with tempfile.TemporaryDirectory() as work:
                prepare(Path(work), args.directory)
            with open(os.environ['GITHUB_OUTPUT'], 'a', encoding='utf-8') as output:
                print('digest=' + smoke.pair_digest(args.directory, 'light'), file=output)
        else:
            exercise(args.directory.resolve())
        passed = True
    finally:
        seconds = time.monotonic() - start
        with open(os.environ['GITHUB_STEP_SUMMARY'], 'a', encoding='utf-8') as output:
            print(f'NSIS mechanism / {args.mode}: {seconds:.2f}s · passed={passed}', file=output)
        if args.mode == 'exercise' and seconds > 120:
            print('::warning::NSIS mechanism exceeded 120s; correctness remains mandatory')


if __name__ == '__main__':
    main()
