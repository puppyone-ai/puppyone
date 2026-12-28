"""Build one libtest executable and run it again on the same CI snapshot."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
CHAT = ('features::chat_session::', 'features::agent_bench::',
        'app::integration_tests::agent_view::', 'app::integration_tests::multi_machine_switch::')
UPDATE = ('platform::updates::installer::windows::e2e_native_tests::'
          'windows_local_feed_update_smoke_installs_signed_nsis_installer')
TARGETS = {
    'chat': ('puppy-one-rust', 'desktop/app', ['-p', 'po-app', '--bin', 'puppy-one-rust', '--features', 'dev-capture']),
    'windows-update': ('po_platform', 'shared/rust/platform', ['-p', 'po-platform', '--lib', '--features', 'native-probes']),
}


def digest(binary):
    with binary.open('rb') as handle:
        return hashlib.file_digest(handle, 'sha256').hexdigest()


def identity(name):
    sha = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip()
    requested = 'NIGHTLY_SHA' if os.getenv('GITHUB_EVENT_NAME') == 'schedule' else 'GITHUB_SHA'
    if sha != os.environ[requested]:
        raise ValueError('test checkout does not match workflow SHA')
    return dict(sha=sha, run=os.environ['GITHUB_RUN_ID'], repository=os.environ['GITHUB_REPOSITORY'],
                os=sys.platform, machine=platform.machine(), suite=name, flags=TARGETS[name][2])


def build(name, dest):
    target, _, flags = TARGETS[name]
    command = ['cargo', 'test', '--locked', '--offline', *flags, '--no-run', '--message-format=json-render-diagnostics']
    rows = subprocess.check_output(command, cwd=ROOT, text=True, encoding='utf-8').splitlines()
    artifacts = [json.loads(line) for line in rows if line.startswith('{')]
    binaries = [Path(a['executable']) for a in artifacts
                if a.get('reason') == 'compiler-artifact' and a.get('executable')
                and a['profile']['test'] and a['target']['name'] == target]
    if len(binaries) != 1:
        raise ValueError(f'expected one {target} test executable, got {len(binaries)}')
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(binaries[0], dest)
    dest.with_suffix('.json').write_text(json.dumps(dict(identity(name), digest=digest(dest))), encoding='utf-8')


def test_args(name, listing):
    cases = [line.removesuffix(': test') for line in listing.splitlines() if line.endswith(': test')]
    if name == 'windows-update':
        if cases.count(UPDATE) != 1:
            raise ValueError('missing Windows installer test')
        return [UPDATE, '--exact', '--nocapture'], 1
    for group in CHAT:
        if not any(group in case for case in cases):
            raise ValueError(f'empty Chat test filter: {group}')
    return ['--test-threads=3', *CHAT], sum(any(g in case for g in CHAT) for case in cases)


def run(name, binary):
    recorded = json.loads(binary.with_suffix('.json').read_text(encoding='utf-8'))
    if recorded != dict(identity(name), digest=digest(binary)):
        raise ValueError('wrong CI run, source, target or executable digest')
    binary.chmod(0o700)
    cwd = ROOT / TARGETS[name][1]
    listing = subprocess.check_output([binary, '--list', '--format=terse'], cwd=cwd, text=True, encoding='utf-8')
    args, count = test_args(name, listing)
    result = subprocess.run([binary, *args], cwd=cwd, stdout=subprocess.PIPE, text=True, encoding='utf-8', errors='replace')
    print(result.stdout, flush=True)
    if result.returncode or f'test result: ok. {count} passed; 0 failed; 0 ignored;' not in result.stdout:
        raise SystemExit(f'{name}: expected {count} passing cases, no skipped or failed tests')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices=['build', 'run'])
    parser.add_argument('suite', choices=TARGETS)
    args = parser.parse_args()
    path = ROOT / 'target' / 'ci-binaries' / (args.suite + ('.exe' if os.name == 'nt' else ''))
    (build if args.action == 'build' else run)(args.suite, path)
