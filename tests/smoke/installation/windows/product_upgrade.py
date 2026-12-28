"""Exercise real, unmodified Windows delivery bytes, never the simulated auto-update feed."""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

from check_install import digest
import smoke_windows_nsis as smoke

sys.path.insert(0, str(smoke.ROOT / 'tools/release'))
import identity  # noqa: E402
import feed  # noqa: E402
from targets import windows  # noqa: E402


def previous(latest, candidate):
    tag = latest['tag_name']
    if (latest['prerelease'] is not False or latest['draft'] is not False
            or not re.fullmatch(r'v\d+\.\d+\.\d+', tag)
            or not re.fullmatch(r'\d+\.\d+\.\d+', candidate)
            or tuple(map(int, tag[1:].split('.'))) >= tuple(map(int, candidate.split('.')))):
        raise ValueError('expected an older, public Stable release')
    name = f'puppyone-{tag[1:]}-x64-setup.exe'
    asset, = [a for a in latest['assets'] if a['name'] == name]
    if (asset['state'] != 'uploaded' or asset['size'] <= 0
            or not re.fullmatch('sha256:[a-f0-9]{64}', asset['digest'] or '')):
        raise ValueError('no trusted GitHub release digest for the previous Windows installer')
    return tag, name, asset['digest'][7:]


def fetch(folder, version):
    repo = os.environ['GITHUB_REPOSITORY']
    if repo != 'puppyone-ai/puppyone':
        raise ValueError('wrong release repository')
    latest = json.loads(subprocess.check_output(['gh', 'api', f'repos/{repo}/releases/latest'], timeout=60))
    tag, name, expected = previous(latest, version)
    commit = subprocess.check_output(['git', 'rev-parse', f'{tag}^{{commit}}'], text=True).strip()
    subprocess.run(['git', 'merge-base', '--is-ancestor', commit, os.environ['GITHUB_SHA']], check=True)
    folder.mkdir()
    subprocess.run(['gh', 'release', 'download', tag, '--repo', repo, '--pattern', name, '--dir', folder],
                   check=True, timeout=300)
    if digest(folder / name) != expected:
        raise ValueError('previous release digest mismatch')
    proof = dict(version=tag[1:], name=name, commit=commit, digest=expected)
    (folder / 'previous.json').write_text(json.dumps(proof))
    print('Verified public release:', proof)


def require_identity(exe, channel, version, commit):
    actual = json.loads(smoke.run([exe, '--puppyone-build-identity'], capture=True, timeout=30).stdout)
    expected = dict(channel=channel, version=version, commitSha=commit, runtime='gpui',
                    updateFeedUrl=identity.platform_feed(channel, 'win'))
    if any(actual.get(k) != v for k, v in expected.items()):
        raise ValueError(f'wrong installed build: {actual}')


def keys(channel):
    policy = identity.policy(channel)
    return (rf"Software\Classes\{policy['scheme']}",
            rf"Software\Microsoft\Windows\CurrentVersion\Uninstall\{policy['id']}")


def installed(folder, data, channel, version, commit, *, baseline=False):
    exe = folder / 'puppy-one-rust.exe'
    require_identity(exe, channel, version, commit)
    if not all((folder / f).is_file() for f in ('pdfium.dll', 'Uninstall.exe')):
        raise ValueError('missing installed payload')
    if not baseline:
        if (folder / 'native-ui-sdk.tar.gz').exists() or not all(
                (folder / name).is_file() for name in
                ('native-ui-sdk.parts', 'native-ui-sdk.sha256', 'native-ui-rustc.txt')):
            raise ValueError('missing Creative SDK pins or stale embedded SDK')
    scheme, registration = keys(channel)
    reg = smoke.winreg
    for key, name, value in [(registration, 'DisplayVersion', version),
                             (registration, 'InstallLocation', str(folder)),
                             (scheme + r'\shell\open\command', '', f'"{exe}" "%1"')]:
        with reg.OpenKey(reg.HKEY_CURRENT_USER, key) as handle:
            if reg.QueryValueEx(handle, name)[0] != value:
                raise ValueError(f'wrong Windows registration: {key} / {name}')
    with launch(exe, data, '--puppyone-cli-launch') as proc:
        reply = smoke.named_pipe_hello(data)
        if (reply['ok'] is not True or reply['protocol'] != 1 or reply['app']['version'] != version
                or reply['app']['channel'] != channel or proc.wait(timeout=30) != 0):
            raise ValueError(f'CLI handshake or clean exit failed: {reply}')


@contextmanager
def launch(exe, data, mode):
    data.mkdir(exist_ok=True)
    proc = subprocess.Popen([exe, mode], env={**os.environ, 'PUPPYONE_ISOLATED_HOST': '1',
        'PUPPYONE_RUST_DATA_DIR': str(data), 'PUPPYONE_HOST_DATA_DIR': str(data)})
    try:
        if mode == '--puppyone-host':
            smoke.wait_for_file(data / 'channel1.sock', should_exist=True, timeout_s=30)
            if proc.poll() is not None:
                raise ValueError('Host exited before installer ran')
        yield proc
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=10)


def uninstall(folder, channel):
    smoke.run([folder / 'Uninstall.exe', '/S'], timeout=120)
    smoke.wait_for_file(folder, should_exist=False)
    if any(smoke.check_hkcu_key_exists(k) for k in keys(channel)):
        raise ValueError('uninstaller left Windows registration')


def signed_source(old, new, bundle, version):
    security = json.loads((bundle / 'release.json').read_text(encoding='utf-8'))['security']
    if (security['kind'] != 'authenticode' or security['signed'] is not True
            or security['timestamped'] is not True or security['digestAlgorithm'] != 'sha256'):
        raise ValueError('signed upgrade requires timestamped Authenticode evidence')
    subject, = security['publisherNames']
    publisher, = windows.publisher_names({'WINDOWS_SIGNER_SUBJECT': subject})
    if not publisher or any(c in publisher for c in ';\r\n'):
        raise ValueError('ambiguous update publisher')
    manifest = feed.parse((new.parent / 'stable.yml').read_text(encoding='utf-8'), target_os='win')
    if (manifest['version'] != version or manifest['path'] != new.name
            or manifest['sha512'] != feed.sha512(new) or len(manifest['files']) != 1):
        raise ValueError('update feed must reference the exact Stable installer')
    # Check both files with the system trust store before launching either.
    # The production path never imports temporary certificates.
    smoke.run(['pwsh', '-NoProfile', '-NonInteractive', '-Command', """
        $ErrorActionPreference = 'Stop'
        foreach ($file in @($env:PREVIOUS, $env:CANDIDATE)) {
            $sig = Get-AuthenticodeSignature -LiteralPath $file
            if ($sig.Status -ne 'Valid' -or !$sig.TimeStamperCertificate -or
                $sig.SignerCertificate.Subject -ne $env:PUBLISHER) {
                throw 'Signed updates require a trusted previous and candidate product from this publisher'
            }
        }
    """], timeout=90, env={**os.environ, 'PREVIOUS': str(old), 'CANDIDATE': str(new), 'PUBLISHER': subject})
    return publisher


def upgrade(work, baseline, bundle, version, commit, *, automatic=False):
    folder = Path(os.environ['LOCALAPPDATA']) / 'Programs' / identity.policy('stable')['name']
    if folder.exists() or any(smoke.check_hkcu_key_exists(k) for k in keys('stable')):
        raise ValueError('previous install must start with a clean user')
    proof = json.loads((baseline / 'previous.json').read_text())
    old = baseline / proof['name']
    new = bundle / 'assets' / f'puppyone-{version}-x64-setup.exe'
    if digest(old) != proof['digest'] or digest(new) != os.environ['CANDIDATE_SHA256']:
        raise ValueError('installer bytes changed before upgrade')
    if automatic:
        publisher = signed_source(old, new, bundle, version)
    data = work / 'profile'
    smoke.run([old, '/S'], timeout=180)
    installed(folder, data, 'stable', proof['version'], proof['commit'], baseline=True)
    preserved = {data / 'desktop-update-preferences.json':
                 b'{"schemaVersion":1,"automaticallyDownloadUpdates":false}',
                 data / 'workspace' / 'notes.md': 'Upgrade test: 用户数据\n'.encode()}
    for path, content in preserved.items():
        path.parent.mkdir(exist_ok=True)
        path.write_bytes(content)
    exe = folder / 'puppy-one-rust.exe'
    with launch(exe, work / 'old-host', '--puppyone-host') as proc:
        if automatic:
            smoke.run_updater(new.parent, exe, current=proof['version'], expected=version, publisher=publisher)
        else:
            smoke.run([new, '/S'], timeout=180)
        proc.wait(timeout=20)
    installed(folder, data, 'stable', version, commit)
    for path, content in preserved.items():
        if path.read_bytes() != content:
            raise ValueError(f'upgrade changed {path.name}')
    with launch(exe, work / 'new-host', '--puppyone-host') as proc:
        uninstall(folder, 'stable')
        proc.wait(timeout=20)
    mode = 'signed updater' if automatic else 'manual over-install'
    print(f"Passed {mode} {proof['version']} -> {version}, SHA {commit}")
    if os.getenv('GITHUB_STEP_SUMMARY'):
        with open(os.environ['GITHUB_STEP_SUMMARY'], 'a', encoding='utf-8') as out:
            print(f"- {mode} · {proof['version']} → {version} · {commit} · SHA-256 {digest(new)}", file=out)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', choices=('fetch', 'upgrade', 'signed-update', 'internal', 'stable'))
    parser.add_argument('directory', type=Path)
    args = parser.parse_args()
    if sys.platform != 'win32' or os.getenv('HOSTED_RUNNER') != 'github-hosted':
        raise SystemExit('this check requires a fresh hosted Windows runner')
    source = os.environ['GITHUB_SHA']
    base = identity.product_version(smoke.ROOT)
    baseline = Path(os.environ['RUNNER_TEMP']) / 'previous-stable'
    with tempfile.TemporaryDirectory() as temp:
        if args.mode == 'fetch':
            fetch(baseline, base)
        elif args.mode in ('upgrade', 'signed-update'):
            upgrade(Path(temp), baseline, args.directory.resolve(), base, source,
                    automatic=args.mode == 'signed-update')
        else:
            installed(args.directory, Path(temp), args.mode, os.environ['EXPECTED_VERSION'], source)
            uninstall(args.directory, args.mode)
