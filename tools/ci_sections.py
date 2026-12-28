"""Split verify.py across macOS runners. Only the join can issue a CI receipt."""
import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys

import ci_plan
import verify
import workspace_tests
from source_identity import source_hashes, verify_source_receipt

ROOT = verify.ROOT
OUT = verify.OUT
RELEASE = ('release',)
ALL = tuple(check[0] for check in verify.CHECKS)
SECTIONS = {
    'native': tuple(name for name in ALL if name not in (*RELEASE, 'workspace-tests')),
    'workspace': ('workspace-tests',),
    'release': RELEASE,
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def context():
    head = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip()
    requested = 'NIGHTLY_SHA' if os.getenv('GITHUB_EVENT_NAME') == 'schedule' else 'GITHUB_SHA'
    require(head == os.environ[requested], 'checkout is not the requested commit')
    return {'baseCommit': head, 'runId': os.environ['GITHUB_RUN_ID'],
            'repository': os.environ['GITHUB_REPOSITORY']}


def write(path, content):
    path.write_text(json.dumps(content, indent=2, ensure_ascii=False) + '\n', encoding='utf-8')


def run_section(name):
    identity = context()
    before = source_hashes()
    require(not os.environ.get('PUPPYONE_VERIFY_SKIP'), 'a section cannot skip checks')
    checks = SECTIONS[name]
    dest = OUT / f'{name}-section.json'
    dest.unlink(missing_ok=True)
    summary_path = OUT / 'summary.json'
    summary_path.unlink(missing_ok=True)
    subprocess.run([sys.executable, '-B', 'tools/verify.py', '--only', ','.join(checks)],
                   cwd=ROOT, check=True)
    summary = json.loads(summary_path.read_text(encoding='utf-8'))
    summary_path.rename(OUT / f'{name}-summary.json')
    if name == 'native':
        problems = verify.dependency_tree()
        require(not problems, f'dependency tree: {problems}')
    binary_hash = None
    if name == 'release':
        meta = json.loads(subprocess.check_output(
            [verify.CARGO, 'metadata', '--locked', '--offline', '--no-deps', '--format-version=1'],
            cwd=ROOT))
        binary = Path(meta['target_directory']) / 'release' / 'puppy-one-rust'
        with binary.open('rb') as handle:
            binary_hash = hashlib.file_digest(handle, 'sha256').hexdigest()
    require(summary['passed'] and not summary['skipped'] and
            summary['sourceUnchangedDuringVerification'] and before == source_hashes(),
            f'{name}: unverified or changed sources')
    write(dest, {**identity, 'section': name, 'checks': summary['checks'],
                 'platform': platform.platform(), 'passed': True, 'sourceHashes': before,
                 'sourceUnchangedDuringVerification': True, 'releaseBinarySha256': binary_hash})


def combine(parts, expected, hashes, *, full, prior=None):
    required = set(SECTIONS) if full else {'native', 'workspace'}
    require(set(parts) == required, 'unexpected or missing sections')
    checked = {}
    imported = set()
    if prior:
        require(full and prior['mode'] in ('full', 'regression') and prior['run'].isdigit(),
                'invalid prior evidence')
        imported = required if prior['mode'] == 'full' else {'native', 'workspace'}
    for name, part in parts.items():
        origin = (dict(expected, runId=prior['run'], baseCommit=prior.get('commit', expected['baseCommit']))
                  if name in imported else expected)
        require(part.get('section') == name and all(part.get(k) == v for k, v in origin.items()),
                f'{name}: wrong section, commit or workflow run')
        require(part.get('passed') is True and part.get('sourceUnchangedDuringVerification') is True
                and part.get('sourceHashes') == hashes and hashes, f'{name}: invalid source receipt')
        rows = part['checks']
        require(tuple(r['name'] for r in rows) == SECTIONS[name], f'{name}: incomplete check list')
        for row in rows:
            require(row['exit'] == 0 and row['name'] not in checked, f'invalid result: {row}')
            checked[row['name']] = row
    digest = parts.get('release', {}).get('releaseBinarySha256')
    if full:
        require(re.fullmatch('[a-f0-9]{64}', digest or ''), 'missing release binary checksum')
    skipped = [] if full else sorted(RELEASE)
    require(set(checked) == set(ALL) - set(skipped), 'check inventory differs from verify.py')
    return {**expected, 'framework': 'gpui-kit 0.8.0 / gpui-pre 0.3.9', 'passed': True,
            'verifiedAt': datetime.now(timezone.utc).isoformat(), 'platform': parts['native']['platform'],
            'implementation': 'Rust desktop CI with per-section source verification',
            'sectionRuns': {name: part['runId'] for name, part in parts.items()},
            'sectionCommits': {name: part['baseCommit'] for name, part in parts.items()},
            'checks': [checked[key] for key in ALL if key in checked], 'skipped': skipped,
            'sourceUnchangedDuringVerification': True, 'sourceHashes': hashes,
            'releaseBinarySha256': digest}


MATRIX = ('mac', 'windows', 'linux', 'packages', 'server', 'full', 'cross', 'receipt')
CONDITIONAL = ('linux_packages', 'bridge', 'mobile')


def matrix_evidence(plan):
    # A desktop push attests mechanism tests. Actual installed products and
    # the public-to-candidate upgrade are separate CD gates, never implied here.
    require(all(plan.get(key) is True for key in MATRIX) and not plan.get('reuse')
            and all(type(plan.get(key)) is bool for key in CONDITIONAL)
            and plan['mobile'] == plan['bridge']
            and all(plan.get(k) is False for k in ('ios', 'android', 'diagnostics', 'nightly', 'quick'))
            and plan.get('sections') == list(SECTIONS) and plan.get('installer') == 'light',
            'incomplete desktop release matrix')
    return {'schema': 2, 'required': [*MATRIX, *(k for k in CONDITIONAL if plan[k])],
            'installer': 'light'}


def validate_matrix(proof):
    require(isinstance(proof, dict) and proof.get('schema') == 2 and proof.get('installer') == 'light'
            and isinstance(proof.get('required'), list), 'missing desktop evidence')
    required = proof['required']
    require(required == [*MATRIX, *(key for key in CONDITIONAL if key in required)]
            and ('mobile' in required) == ('bridge' in required), 'invalid desktop evidence')
    return proof


def verify_scope(proof, base, head):
    # Never let a conditional skip be its own proof. Compute it independently
    # from the whole frozen diff, including both paths of any rename.
    files = ci_plan.changed_files(base, head, False)
    expected = ci_plan.plan('push', 'qubits', files, full=True, release_base=base, head=head)
    require(validate_matrix(proof) == matrix_evidence(expected), 'release diff and checks disagree')


def validate_candidate(receipt, run_id):
    """Publishing requires the complete gate from the selected push run."""
    require(receipt.get('runId') == str(run_id), 'wrong acceptance run')
    require(receipt.get('passed') is True and receipt.get('skipped') == [],
            'published candidates need a full push run with [full-ci]')
    require(tuple(r['name'] for r in receipt['checks'] if r['exit'] == 0) == ALL
            and len(receipt['checks']) == len(ALL), 'incomplete candidate checks')
    require(re.fullmatch('[a-f0-9]{64}', receipt.get('releaseBinarySha256') or ''),
            'missing release binary checksum')


def validate_workspace(workspace):
    verify_source_receipt(workspace)
    rows = workspace['checks']
    require([r['name'] for r in rows] == workspace_tests.expected_check_names()
            and all(r['exit'] == 0 and r['passed'] is True and r['passedTests'] > 0 for r in rows),
            'failed or incomplete workspace tests')
    return rows


def join(full, prior=None):
    result = OUT / 'result.json'
    result.unlink(missing_ok=True)
    parts = {p.name.removesuffix('-section.json'): json.loads(p.read_text(encoding='utf-8'))
             for p in OUT.glob('*-section.json')}
    report = combine(parts, context(), source_hashes(), full=full, prior=prior)
    if full and os.environ.get('GITHUB_EVENT_NAME') == 'push':
        if prior:
            report['platformMatrix'] = validate_matrix(json.loads((OUT / 'prior-matrix.json').read_text()))
        else:
            report['platformMatrix'] = matrix_evidence(json.loads(os.environ['RELEASE_PLAN']))
            verify_scope(report['platformMatrix'], os.environ['RELEASE_BASE'], report['baseCommit'])
        report['sourceTree'] = subprocess.check_output(
            ['git', 'rev-parse', 'HEAD^{tree}'], cwd=ROOT, text=True).strip()
        if os.environ.get('GITHUB_REF') == 'refs/heads/qubits':
            report['promotionBase'] = os.environ['RELEASE_BASE']
        elif prior and prior['mode'] == 'full':
            report['promotedFrom'] = prior['commit']
    workspace = json.loads((ROOT / 'artifacts/workspace-tests/result.json').read_text(encoding='utf-8'))
    rows = validate_workspace(workspace)
    checks = report['checks']
    write(OUT / 'summary.json', {'complete': True, 'passed': True, 'checks': checks,
                                'skipped': report['skipped'], 'dependencyProblems': [],
                                'sourceUnchangedDuringVerification': True, 'failedTests': []})
    write(result, report)
    lines = [f"Verified {len(checks)} checks for {report['baseCommit']}", '',
             '| Check | Seconds |', '| --- | ---: |']
    lines += [f"| {r['name']} | {r['seconds']} |" for r in checks]
    if prior:
        lines += ['', f"Reused {prior['mode']} evidence from qubits push {prior['run']}. Times above include prior work."]
    lines += ['', '| Workspace test group | Tests passed | Seconds (including builds) |', '| --- | ---: | ---: |']
    lines += [f"| {r['name']} | {r['passedTests']} | {r['seconds']} |" for r in rows]
    print('\n'.join(lines))
    if os.environ.get('GITHUB_STEP_SUMMARY'):
        with open(os.environ['GITHUB_STEP_SUMMARY'], 'a', encoding='utf-8') as stream:
            print('\n'.join(lines), file=stream)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('section', choices=[*SECTIONS, 'join'])
    parser.add_argument('--full', action='store_true')
    args = parser.parse_args()
    if args.section == 'join':
        mode = os.environ.get('PRIOR_MODE')
        prior = None
        if mode:
            require(os.environ.get('GITHUB_EVENT_NAME') == 'push' and
                    os.environ.get('GITHUB_REF') == 'refs/heads/main', 'invalid promotion branch')
            prior = dict(mode=mode, run=os.environ['PRIOR_RUN'], commit=os.environ['PRIOR_COMMIT'])
            require(re.fullmatch('[a-f0-9]{40}', prior['commit']), 'invalid candidate identity')
        join(args.full, prior)
    else:
        run_section(args.section)
