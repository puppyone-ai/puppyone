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
ALL = {'mac', 'windows', 'linux', 'ios', 'android', 'bridge', 'server'}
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
    """Return known package names. An empty list alone never selects a scope."""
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
    # Include downstream desktop consumers, not only the crate owning a file.
    if 'po-ui' in crates:
        crates.add('po-file-bench')
    if crates:
        crates.add('po-app')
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


def version_only(path, base, head):
    if path not in ('package.json', 'package-lock.json'):
        return False
    if not all(re.fullmatch('[0-9a-f]{40}', ref or '') for ref in (base, head)):
        return False
    def normalized(ref):
        value = json.loads(subprocess.check_output(['git', 'show', f'{ref}:{path}'], cwd=ROOT))
        version = value.pop('version')
        if not re.fullmatch(r'\d+\.\d+\.\d+', version):
            raise ValueError('not a stable version')
        if path == 'package-lock.json' and value['packages'][''].pop('version') != version:
            raise ValueError('inconsistent lockfile')
        return value
    try:
        return normalized(base) == normalized(head)
    except (ValueError, KeyError, TypeError, AttributeError, subprocess.CalledProcessError):
        return False


def impacted(files, base=None, head=None):
    # A known empty diff (e.g. after promoting the same tree) is different
    # from unavailable history. An unknown diff keeps every functional check.
    if files is None:
        return ALL | {'windows-package', 'linux-package'}
    targets = set()
    for path in files:
        if version_only(path, base, head):
            continue
        affected = classify(path)
        targets.update(affected)
        if affected == ALL and not path.startswith(('client/', 'shared/rust/', 'agent/', 'vendor/', 'contracts/', 'tests/regression/')):
            # No known owner, including changes to the planner and lockfiles.
            targets.update(('windows-package', 'linux-package'))
        if (path.startswith(('server/', 'shared/rust/platform/src/platform/updates/',
                             'desktop/app/src/features/updates/', 'tools/release/nsis/'))
                and 'windows' in affected):
            targets.update(('windows', 'windows-package'))
    return targets


def plan(event, branch, files, *, full=False, packages=False, reuse=None, release_base=None,
         head=None):
    nightly = event == 'schedule'
    pr = event == 'pull_request'
    manual = event == 'workflow_dispatch'
    candidate = (event == 'push' and (branch == 'main' or branch.startswith('release/') or full)
                 or manual and full)
    promotion_fallback = pr and branch == 'main' and not reuse
    exhaustive = candidate or nightly or promotion_fallback
    targets = impacted(files, release_base, head)
    if nightly or manual:
        targets.update(ALL | {'windows-package', 'linux-package'})
    if packages:
        targets.update(('windows', 'linux', 'windows-package', 'linux-package'))
    if exhaustive:
        # Always check the real desktop, Server and updater. Packaging Linux
        # depends on its own inputs. The two phone builds have their own
        # push workflow; shared Rust must still compile for both phones.
        targets.update(DESKTOP | {'server', 'windows-package'})
        if candidate and not manual:
            targets.difference_update(('ios', 'android'))
    # Preserve the Server workflow's shared dependency coverage even when a
    # narrower installer or desktop routing rule determines the other jobs.
    server = 'server' in targets or any(
        path.startswith(('client/', 'shared/rust/', 'agent/', 'vendor/'))
        or (path.startswith('tests/regression/') and '/po_platform/' in path)
        for path in files or ()
    )
    mac = 'mac' in targets
    windows = 'windows' in targets
    linux = 'linux' in targets
    selected = pr_packages(files)
    # Narrow ordinary desktop pushes only for known owners. Shared or unknown
    # inputs still get the conservative regression plan.
    targeted = event == 'push' and branch == 'qubits' and not candidate and bool(selected)
    quick = (pr or targeted) and not exhaustive and not reuse
    modes = ['native', 'workspace', 'release'] if exhaustive else ['native', 'workspace']
    if reuse:
        if not (event == 'push' and branch == 'main' and reuse in ('regression', 'full')
                or pr and reuse == 'promotion' and not packages and branch == 'main'):
            raise ValueError('Evidence reuse requires verified promotion')
        if reuse in ('full', 'promotion'):
            mac = windows = linux = False
            targets.clear()
            server = False
        else:
            modes = ['release']
    return {
        'installer': 'light' if 'windows-package' in targets else 'none',
        'diagnostics': nightly or manual,
        'quick_scope': ('NAMED' if selected else 'FULL') if quick and (mac or windows or linux) else 'NONE',
        'reuse': reuse or '', 'release_base': release_base or '',
        'pr_packages': selected if quick and not reuse else [],
        'full': candidate, 'quick': quick, 'nightly': nightly, 'mac': mac,
        'cross': windows or linux, 'windows': windows, 'linux': linux,
        'ios': 'ios' in targets, 'android': 'android' in targets, 'bridge': 'bridge' in targets,
        'server': (pr or candidate or nightly) and server,
        'mobile': (pr or candidate or nightly) and bool({'ios', 'android', 'bridge'} & targets),
        'packages': 'windows-package' in targets, 'linux_packages': 'linux-package' in targets,
        'sections': ['quick'] if quick else modes,
        'receipt': candidate or (mac and not quick and not pr),
        'desktop': candidate or mac or windows or linux or bool(reuse),
    }


def validate_jobs(plan, results):
    """The always-running status accepts only explicitly planned skips."""
    expected = {'fast-gate': True, 'macos': plan['mac'], 'cross-platform': plan['cross'],
                'mobile': plan['mobile'], 'server': plan['server'], 'receipt': plan['receipt'],
                'diagnostics': plan['diagnostics']}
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
    parser.add_argument('--phone-apps-only', action='store_true')
    parser.add_argument('paths', nargs='*')
    args = parser.parse_args()
    if args.gate:
        results = json.loads(os.environ['JOB_RESULTS'])
        validate_jobs(json.loads(results['fast-gate']['outputs']['plan']), results)
        return
    full = args.full or os.getenv('FULL') == 'true'
    base, head = os.getenv('BASE_SHA'), os.getenv('GITHUB_SHA')
    release_base = None
    if args.event == 'push' and (args.branch == 'main' or (args.branch == 'qubits' and full)):
        if args.branch == 'qubits' and not args.paths:
            base = subprocess.check_output(['git', 'rev-parse', 'refs/remotes/origin/main'],
                                           cwd=ROOT, text=True).strip()
        release_base = base or ''
    paths = args.paths or changed_files(base, head, args.event == 'pull_request')
    branch = os.getenv('GITHUB_BASE_REF') if args.event == 'pull_request' else None
    selected = plan(args.event, branch or args.branch, paths, full=full, release_base=release_base,
                    packages=os.getenv('PACKAGES') == 'true', reuse=os.getenv('PRIOR_MODE'), head=head)
    if args.phone_apps_only:
        if args.event != 'push' or args.branch != 'qubits' or not full:
            raise ValueError('Only a frozen qubits push splits native mobile apps')
        affected = impacted(paths, release_base, head)
        selected = {'ios': 'ios' in affected, 'android': 'android' in affected, 'bridge': False}
    print(json.dumps(selected, indent=2))
    if os.getenv('GITHUB_OUTPUT'):
        with open(os.environ['GITHUB_OUTPUT'], 'a') as out:
            for key, value in {**selected, 'plan': selected}.items():
                print(f'{key}={json.dumps(value, separators=(",", ":"))}', file=out)
    if os.getenv('GITHUB_STEP_SUMMARY'):
        with open(os.environ['GITHUB_STEP_SUMMARY'], 'a') as out:
            print('### Selected test plan', file=out)
            print('Changed files', len(paths) if paths is not None else 'unknown — conservative selection', file=out)
            for key, value in selected.items():
                print(f'- {key} · {value}', file=out)


if __name__ == '__main__':
    main()
