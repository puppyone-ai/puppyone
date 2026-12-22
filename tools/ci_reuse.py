"""Reuse only a verified qubits push, never code or programs from its artifacts."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

import ci_sections as sections
from source_identity import source_hashes


def trusted_run(runs, current, *, branch='qubits'):
    # Never fall back past a failed, pending or cancelled run for this commit.
    matches = [run for run in runs
               if run['event'] == 'push' and run['head_branch'] == branch
               and run['head_sha'] == current['baseCommit']
               and run['head_repository']['full_name'] == current['repository']]
    latest = max(matches, key=lambda run: run['id'], default=None)
    if latest and latest['status'] == 'completed' and latest['conclusion'] == 'success':
        return str(latest['id'])
    return None


def latest_push(expected, branch):
    repo, sha = expected['repository'], expected['baseCommit']
    data = subprocess.check_output(['gh', 'api', '--method', 'GET',
        f'repos/{repo}/actions/workflows/rust-tests.yml/runs', '-f', f'branch={branch}',
        '-f', 'event=push', '-f', f'head_sha={sha}'], timeout=25)
    return trusted_run(json.loads(data)['workflow_runs'], expected, branch=branch)


def git(*args):
    return subprocess.check_output(['git', *args], cwd=sections.ROOT, text=True).strip()


def promotion_source(event, payload, current):
    """Accept GitHub's test merge or real merge only if it adds no source changes."""
    sha = current['baseCommit']
    parents = git('show', '-s', '--format=%P', sha).split()
    if event == 'pull_request':
        pr = payload['pull_request']
        base, head = pr['base'], pr['head']
        if (base['ref'] != 'main' or head['ref'] != 'qubits'
                or base['repo']['full_name'] != current['repository']
                or head['repo']['full_name'] != current['repository']
                or parents != [base['sha'], head['sha']]):
            return None
        before = base['sha']
    elif event == 'push' and payload['ref'] == 'refs/heads/main':
        before = payload['before']
    else:
        return None
    if not re.fullmatch('[0-9a-f]{40}', before) or before == '0' * 40:
        return None
    tree = git('rev-parse', f'{sha}^{{tree}}')
    source = sha
    if len(parents) == 2 and parents[0] == before:
        if git('rev-parse', f'{parents[1]}^{{tree}}') != tree:
            return None
        source = parents[1]
    elif event == 'pull_request':
        return None
    if git('merge-base', before, source) != before:
        return None
    return source, before, tree


def prepare(folder, expected, hashes, dest, *, promotion=None):
    root = folder / 'gpui-verification'
    parts = {p.name.removesuffix('-section.json'): json.loads(p.read_text())
             for p in root.glob('*-section.json')}
    full = 'release' in parts
    combined = sections.combine(parts, expected, hashes, full=full)
    receipt = json.loads((root / 'result.json').read_text())
    sections.require(all(receipt.get(k) == v for k, v in expected.items()), 'wrong receipt origin')
    sections.require(receipt.get('sourceHashes') == hashes and receipt.get('passed') is True
                     and receipt.get('sourceUnchangedDuringVerification') is True,
                     'unverified source')
    if promotion:
        base, tree = promotion
        sections.require(full and receipt.get('promotionBase') == base and receipt.get('sourceTree') == tree,
                         'candidate does not cover this release diff')
        sections.verify_scope(receipt.get('platformMatrix'), base, expected['baseCommit'])
        for key in ('sectionRuns', 'sectionCommits', 'checks'):
            sections.require(receipt.get(key) == combined[key], f'inconsistent candidate {key}')
    if full:
        sections.validate_candidate(receipt, expected['runId'])
        sections.require(receipt['releaseBinarySha256'] == parts['release']['releaseBinarySha256'],
                         'release binary mismatch')
    workspace = json.loads((folder / 'workspace-tests/result.json').read_text())
    sections.validate_workspace(workspace)
    (dest / 'gpui-verification').mkdir(parents=True)
    (dest / 'workspace-tests').mkdir()
    if promotion:
        sections.write(dest / 'gpui-verification/prior-matrix.json', receipt['platformMatrix'])
    for name, part in parts.items():
        sections.write(dest / 'gpui-verification' / f'{name}-section.json', part)
    sections.write(dest / 'workspace-tests/result.json', workspace)
    return 'full' if full else 'regression'


def main():
    event = os.environ['GITHUB_EVENT_NAME']
    current = sections.context()
    repo = current['repository']
    try:
        payload = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text())
        source = promotion_source(event, payload, current)
        if not source:
            print('Not a clean release promotion; using the normal plan.')
            return
        sha, before, tree = source
        expected = dict(current, baseCommit=sha)
        previous = latest_push(expected, 'qubits')
        if not previous or not previous.isdigit():
            print('No successful candidate push; using the normal plan.')
            return
        with tempfile.TemporaryDirectory() as directory:
            subprocess.run(['gh', 'run', 'download', previous, '-R', repo, '-n',
                            'rust-macos-acceptance', '-D', directory], timeout=100, check=True)
            subprocess.run([sys.executable, '-B', 'tools/fetch-pdfium.py', '--target', 'mac-arm64'],
                           check=True, timeout=100)
            mode = prepare(Path(directory), dict(expected, runId=previous), source_hashes(),
                           Path(os.environ['RUNNER_TEMP']) / 'prior-sections', promotion=(before, tree))
    except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError, AttributeError) as error:
        print(f'No reusable evidence ({type(error).__name__}). Using the normal plan.')
        return
    if event == 'pull_request':
        mode = 'promotion'
    print(f'Validated {mode} evidence for {sha} from qubits push {previous} (tree {tree}).')
    with open(os.environ['GITHUB_OUTPUT'], 'a', encoding='utf-8') as output:
        print(f'mode={mode}', f'run={previous}', f'commit={sha}', sep='\n', file=output)


if __name__ == '__main__':
    main()
