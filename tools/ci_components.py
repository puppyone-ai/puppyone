"""Pin the Internal gate; compile channel-specific components without signing or publish authority."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'tools/release'))
import identity  # noqa: E402
import native_ui  # noqa: E402


def select(runs, repo, branch, sha):
    if branch not in ('main', 'qubits') or not re.fullmatch('[0-9a-f]{40}', sha):
        raise ValueError('invalid release ref')
    candidates = [r for r in runs if r['event'] == 'push' and r['head_branch'] == branch
                  and r['head_sha'] == sha and r['head_repository']['full_name'] == repo]
    run = max(candidates, key=lambda r: int(r['id']), default=None)
    if not run or not str(run['id']).isdigit():
        raise ValueError('no push for this commit')
    if run['status'] == 'completed':
        if run['conclusion'] != 'success':
            raise ValueError('latest push failed or was cancelled')
    elif run['status'] not in ('queued', 'in_progress', 'waiting', 'pending', 'requested'):
        raise ValueError('unexpected push state')
    return run


def pin(verify):
    repo, branch, sha = (os.environ[k] for k in ('GITHUB_REPOSITORY', 'GITHUB_REF_NAME', 'GITHUB_SHA'))
    data = subprocess.check_output(['gh', 'api', '--method', 'GET',
        f'repos/{repo}/actions/workflows/rust-tests.yml/runs', '-f', 'event=push',
        '-f', f'branch={branch}', '-f', f'head_sha={sha}'], timeout=40)
    run = select(json.loads(data)['workflow_runs'], repo, branch, sha)
    if verify:
        if str(run['id']) != os.environ['PINNED_PUSH']:
            raise ValueError('a newer push superseded the selected run')
        if run['status'] != 'completed':
            raise ValueError('validation still pending; retry the gate after acceptance')
        return
    if branch == 'qubits' and '[full-ci]' not in run['head_commit']['message'].lower():
        raise ValueError('push the frozen qubits candidate with [full-ci] first')
    # Match the acceptance concurrency group. Queueing saves runner time.
    # Only the exact push result above authorizes downstream work.
    lane = 'candidate' if branch == 'qubits' and run['run_attempt'] == 1 else run['id']
    with open(os.environ['GITHUB_OUTPUT'], 'a', encoding='utf-8') as output:
        print(f"run={run['id']}", f"group=rust-tests-{lane}", sep='\n', file=output)


def payload_files(kind, windows):
    if kind == 'app':
        return ['release/' + name + ('.exe' if windows else '') for name in ('puppy-one-rust', 'computer')]
    if kind != 'sdk':
        raise ValueError('unknown release component')
    return ['native-ui/' + f for f in (native_ui.ARCHIVE, 'native-ui-sdk.sha256', 'native-ui-rustc.txt')]


def fingerprint(folder, files, origin):
    paths = list(folder.rglob('*'))
    if (any(p.is_symlink() for p in paths)
            or {p.relative_to(folder).as_posix() for p in paths if p.is_file()} != set(files)):
        raise ValueError('unexpected component payload')
    hashes = {}
    for filename in files:
        with (folder / filename).open('rb') as stream:
            hashes[filename] = hashlib.file_digest(stream, 'sha256').hexdigest()
    return hashlib.sha256(json.dumps([origin, hashes], sort_keys=True).encode()).hexdigest()


def rehearse_signing(source):
    # Use throwaway ad-hoc signatures on a copy. This exercises the same safe
    # tar traversal as production without touching the real Internal payload.
    def sign(path):
        subprocess.run(['codesign', '--force', '--sign', '-', '--options', 'runtime',
                        '--timestamp=none', path], check=True, timeout=60)
        subprocess.run(['codesign', '--verify', '--strict', path], check=True, timeout=60)
    with tempfile.TemporaryDirectory() as tmp:
        for name in (native_ui.ARCHIVE, 'native-ui-sdk.sha256'):
            shutil.copyfile(source / name, Path(tmp) / name)
        native_ui.sign_macos_sdk(Path(tmp), sign)


def component(kind, build):
    windows = sys.platform == 'win32'
    if not windows and sys.platform != 'darwin':
        raise ValueError('native release runner required')
    commit, dirty = identity.source_state(ROOT)
    version = identity.product_version(ROOT)
    ref = os.environ['GITHUB_REF']
    if (commit != os.environ['GITHUB_SHA'] or os.environ['GITHUB_EVENT_NAME'] != 'workflow_dispatch'
            or ref not in ('refs/heads/main', 'refs/heads/qubits', f'refs/tags/v{version}')):
        raise ValueError('wrong checkout or dispatch')
    channel = 'stable' if ref.startswith('refs/tags/') else 'internal'
    release = identity.release_identity(version, channel, commit, os.environ['GITHUB_RUN_NUMBER'],
                                        os.environ['COMPONENT_TIMESTAMP'], dirty)
    stamps = identity.build_environment(release, target_os='win' if windows else 'mac')
    origin = [os.environ[k] for k in ('GITHUB_REPOSITORY', 'GITHUB_RUN_ID', 'GITHUB_REF',
              'VITE_DESKTOP_CLOUD_API_URL', 'VITE_DESKTOP_CLOUD_WEB_URL')]
    origin.extend([kind, stamps, sys.platform, platform.machine(),
                   subprocess.check_output(['rustc', '-vV'], text=True)])
    target = ROOT / 'target' / ('package-win' if windows else 'package')
    folder = Path(os.environ['RUNNER_TEMP']) / (channel + '-' + kind)
    files = payload_files(kind, windows)
    if build:
        env = {**os.environ, **stamps, 'CARGO_TARGET_DIR': str(target)}
        if kind == 'app':
            subprocess.run(['cargo', 'build', '--locked', '--offline', '--release'],
                           cwd=ROOT, env=env, check=True)
        else:
            native_ui.build(target / 'native-ui', env=env, profile='native-sdk')
            if not windows and channel == 'internal':
                rehearse_signing(target / 'native-ui')
        folder.mkdir()
        for filename in files:
            dest = folder / filename
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(target / filename, dest)
        digest = fingerprint(folder, files, origin)
        with open(os.environ['GITHUB_OUTPUT'], 'a', encoding='utf-8') as output:
            print(f'digest={digest}', file=output)
    else:
        if fingerprint(folder, files, origin) != os.environ[kind.upper() + '_DIGEST']:
            raise ValueError('wrong run, build stamps, platform, compiler or component bytes')
        for filename in files:
            dest = target / filename
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.unlink(missing_ok=True)
            shutil.copyfile(folder / filename, dest)
            if kind == 'app':
                dest.chmod(0o755)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices=('pin', 'verify', 'app', 'sdk', 'restore'))
    action = parser.parse_args().action
    if action in ('pin', 'verify'):
        pin(action == 'verify')
    elif action == 'restore':
        for item in ('app', 'sdk'):
            component(item, False)
    else:
        component(action, True)
