"""Import checked sections only from a successful qubits push of the exact main SHA."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

import ci_sections as sections
from source_identity import source_hashes


def trusted_run(runs, current):
    # Never fall back past a failed, pending or cancelled run for this commit.
    matches = [run for run in runs
               if run['event'] == 'push' and run['head_branch'] == 'qubits'
               and run['head_sha'] == current['baseCommit']
               and run['head_repository']['full_name'] == current['repository']]
    latest = max(matches, key=lambda run: run['id'], default=None)
    if latest and latest['status'] == 'completed' and latest['conclusion'] == 'success':
        return str(latest['id'])
    return None


def prepare(folder, expected, hashes, dest):
    """Only copy the validated JSON evidence. No executable or untrusted workspace is restored."""
    root = folder / 'gpui-verification'
    parts = {p.name.removesuffix('-section.json'): json.loads(p.read_text())
             for p in root.glob('*-section.json')}
    full = 'release' in parts
    sections.combine(parts, expected, hashes, full=full)
    receipt = json.loads((root / 'result.json').read_text())
    sections.require(all(receipt.get(k) == v for k, v in expected.items()), 'wrong receipt origin')
    sections.require(receipt.get('sourceHashes') == hashes and receipt.get('passed') is True,
                     'unverified source')
    if full:
        sections.validate_candidate(receipt, expected['runId'])
        sections.require(receipt['releaseBinarySha256'] == parts['release']['releaseBinarySha256'],
                         'release binary mismatch')
    workspace = json.loads((folder / 'workspace-tests/result.json').read_text())
    sections.validate_workspace(workspace)
    (dest / 'gpui-verification').mkdir(parents=True)
    (dest / 'workspace-tests').mkdir()
    for name, part in parts.items():
        sections.write(dest / 'gpui-verification' / f'{name}-section.json', part)
    sections.write(dest / 'workspace-tests/result.json', workspace)
    return 'full' if full else 'regression'


def main():
    if os.environ.get('GITHUB_EVENT_NAME') != 'push' or os.environ.get('GITHUB_REF') != 'refs/heads/main':
        return
    current = sections.context()
    repo, sha = current['repository'], current['baseCommit']
    try:
        data = subprocess.check_output(['gh', 'api', '--method', 'GET',
            f'repos/{repo}/actions/workflows/rust-tests.yml/runs', '-f', 'branch=qubits',
            '-f', 'event=push', '-f', f'head_sha={sha}'], timeout=25)
        previous = trusted_run(json.loads(data)['workflow_runs'], current)
        if not previous:
            print('No successful push for the exact SHA. Running the desktop suite.')
            return
        with tempfile.TemporaryDirectory() as directory:
            subprocess.run(['gh', 'run', 'download', previous, '-R', repo, '-n',
                            'rust-macos-acceptance', '-D', directory], timeout=100, check=True)
            subprocess.run([sys.executable, '-B', 'tools/fetch-pdfium.py', '--target', 'mac-arm64'],
                           check=True, timeout=100)
            mode = prepare(Path(directory), dict(current, runId=previous), source_hashes(),
                           Path(os.environ['RUNNER_TEMP']) / 'prior-sections')
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError) as error:
        print(f'No reusable evidence ({type(error).__name__}). Running the desktop suite.')
        return
    with open(os.environ['GITHUB_OUTPUT'], 'a') as output:
        print(f'mode={mode}', file=output)
        print(f'run={previous}', file=output)


if __name__ == '__main__':
    main()
