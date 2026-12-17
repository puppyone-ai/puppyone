"""Select the impacted platforms from a complete diff, including both sides of renames."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[1]
ROUTES = tomllib.loads((ROOT / 'tests/config/ci-routes.toml').read_text())['routes']
ALL = {'mac', 'windows', 'linux', 'ios', 'android', 'bridge', 'host'}
DESKTOP = {'mac', 'windows', 'linux'}


def classify(path):
    parts = path.split('/')
    if parts[0] == 'tests' and len(parts) >= 5:
        if parts[1] == 'regression':
            owner = parts[4]
        elif parts[1] == 'smoke':
            owner = parts[3]
        else:
            owner = ''
        if owner in ('android', 'ios'):
            return {owner}
        if owner == 'po_mobile':
            return {'ios', 'android', 'bridge'}
        if owner in ('po_app', 'po_file_bench', 'po_ui', 'po_ui_templates'):
            return DESKTOP.copy()
    for prefix in sorted(ROUTES, key=len, reverse=True):
        if path.startswith(prefix):
            return set(ROUTES[prefix])
    if path in ('README.md', 'CONTRIBUTING.md', 'AGENTS.md', 'DEVELOPMENT.md'):
        return set()
    return ALL.copy()


def pr_packages(files):
    """Names travel as JSON, never as shell commands. Empty means --workspace."""
    owners = {'app': 'po-app', 'ui': 'po-ui', 'ui-templates': 'po-ui-templates',
              'file-bench': 'po-file-bench'}
    crates = set()
    for path in files or []:
        parts = path.split('/')
        if path.startswith('desktop/') and len(parts) > 2 and parts[1] in owners:
            crates.add(owners[parts[1]])
        elif path.startswith('tests/regression/') and len(parts) >= 6 and parts[4].replace('_', '-') in owners.values():
            crates.add(parts[4].replace('_', '-'))
        elif not classify(path).isdisjoint(DESKTOP):
            return []
    return sorted(crates)


def changed_files(base, head, pull_request):
    if not all(re.fullmatch('[0-9a-f]{40}', ref or '') and ref != '0' * 40 for ref in (base, head)):
        return None
    revs = [base + '...' + head] if pull_request else [base, head]
    try:
        data = subprocess.check_output(['git', 'diff', '--no-renames', '--name-only', '-z', *revs, '--'], cwd=ROOT)
    except subprocess.CalledProcessError:
        return None
    return [os.fsdecode(item) for item in data.split(b'\0') if item]


def plan(event, branch, files, *, full=False, packages=False, reuse=None):
    nightly = event == 'schedule'
    pr = event == 'pull_request'
    candidate = (event == 'push' and (branch == 'main' or branch.startswith('release/') or full)
                 or event == 'workflow_dispatch' and full)
    targets = set().union(*(classify(p) for p in files)) if files else ALL.copy()
    if nightly or event == 'workflow_dispatch':
        targets = ALL.copy()
    if packages or nightly:
        targets.update(('windows', 'linux', 'windows-package', 'linux-package'))
    if candidate:
        # Linux installers and mobile apps have independent release trains.
        targets.update(('mac', 'windows', 'windows-package'))
        targets.difference_update(('linux', 'linux-package'))
    # Preserve the Host workflow's shared dependency coverage even when a
    # narrower installer or desktop routing rule determines the other jobs.
    host = 'host' in targets or any(
        path.startswith(('core/', 'vendor/'))
        or (path.startswith('tests/regression/') and '/po_platform/' in path)
        for path in files or ()
    )
    mac = 'mac' in targets
    windows = 'windows' in targets
    linux = 'linux' in targets
    modes = ['native', 'workspace', 'release'] if candidate else ['native', 'workspace']
    if reuse:
        if event != 'push' or branch != 'main' or reuse not in ('regression', 'full'):
            raise ValueError('Evidence reuse requires main promotion')
        if reuse == 'full':
            mac = windows = False
        else:
            modes = ['release']
    return {
        'reuse': reuse or '',
        'pr_packages': pr_packages(files) if pr else [],
        'full': candidate, 'quick': pr, 'nightly': nightly, 'mac': mac,
        'cross': windows or linux, 'windows': windows, 'linux': linux,
        'ios': 'ios' in targets, 'android': 'android' in targets, 'bridge': 'bridge' in targets,
        # Non-PR builds stay on the independent Host publication workflow.
        'host': pr and host,
        'mobile': pr and bool({'ios', 'android'} & targets),
        'packages': 'windows-package' in targets, 'linux_packages': 'linux-package' in targets,
        'sections': ['quick'] if pr else modes,
        'receipt': candidate or (mac and not pr),
        'desktop': candidate or mac or windows or linux,
    }


def validate_jobs(plan, results):
    """The always-running status accepts only explicitly planned skips."""
    expected = {'fast-gate': True, 'macos': plan['mac'], 'cross-platform': plan['cross'],
                'mobile': plan['mobile'], 'host': plan['host'], 'receipt': plan['receipt']}
    for name, required in expected.items():
        wanted = 'success' if required else 'skipped'
        if results.get(name, {}).get('result') != wanted:
            raise ValueError(f'{name} must be {wanted}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--gate', action='store_true')
    parser.add_argument('--event', default=os.getenv('GITHUB_EVENT_NAME', 'pull_request'))
    parser.add_argument('--branch', default=os.getenv('GITHUB_REF_NAME', 'qubits'))
    parser.add_argument('--full', action='store_true')
    parser.add_argument('paths', nargs='*')
    args = parser.parse_args()
    if args.gate:
        results = json.loads(os.environ['JOB_RESULTS'])
        validate_jobs(json.loads(results['fast-gate']['outputs']['plan']), results)
        return
    paths = args.paths or changed_files(os.getenv('BASE_SHA'), os.getenv('GITHUB_SHA'), args.event == 'pull_request')
    selected = plan(args.event, args.branch, paths, full=args.full or os.getenv('FULL') == 'true',
                    packages=os.getenv('PACKAGES') == 'true', reuse=os.getenv('PRIOR_MODE'))
    print(json.dumps(selected, indent=2))
    if os.getenv('GITHUB_OUTPUT'):
        with open(os.environ['GITHUB_OUTPUT'], 'a') as out:
            for key, value in {**selected, 'plan': selected}.items():
                print(f'{key}={json.dumps(value, separators=(",", ":"))}', file=out)
    if os.getenv('GITHUB_STEP_SUMMARY'):
        with open(os.environ['GITHUB_STEP_SUMMARY'], 'a') as out:
            print('### Selected test plan', file=out)
            print('Changed files', len(paths) if paths else 'unknown or empty — conservative selection', file=out)
            for key, value in selected.items():
                print(f'- {key} · {value}', file=out)


if __name__ == '__main__':
    main()
