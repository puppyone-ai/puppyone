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


# This is intentionally a narrow allowlist, not a list of known hazards. A new
# source area, either side of a rename, or missing history keeps the full pair.
LIGHT_PATHS = ('desktop/app/src/features/chat_session/', 'desktop/app/src/features/settings/',
               'desktop/ui/src/', 'desktop/ui-templates/src/', 'styles/', 'assets/native-locales/',
               'mobile/ios/', 'mobile/android/', 'tests/regression/chat/', 'tests/regression/editor/',
               'tests/regression/settings/', 'tests/regression/ui/')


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


def installer_mode(files, *, approved, force, base=None, head=None):
    if force or not approved or not files:
        return 'full'
    for path in files:
        if path in ('README.md', 'DEVELOPMENT.md', 'TESTING.md') or version_only(path, base, head):
            continue
        if (not path.startswith(LIGHT_PATHS) or '..' in path.split('/')
                or re.search(r'install|updat|signing|host|nsis|build\.rs|cargo\.', path, re.I)):
            return 'full'
    return 'light'


def plan(event, branch, files, *, full=False, packages=False, reuse=None, release_base=None,
         light_approved=False, head=None):
    nightly = event == 'schedule'
    pr = event == 'pull_request'
    candidate = (event == 'push' and (branch == 'main' or branch.startswith('release/') or full)
                 or event == 'workflow_dispatch' and full)
    targets = set().union(*(classify(p) for p in files)) if files else ALL.copy()
    if nightly or event == 'workflow_dispatch':
        targets = ALL.copy()
    if packages or nightly or not files:
        targets.update(('windows', 'linux', 'windows-package', 'linux-package'))
    # A frozen candidate owns the entire promotion diff, not just the final
    # version bump. Its Build includes every gate the release PR would select.
    release = candidate and event == 'push' and branch in ('qubits', 'main')
    # An unproven promotion must not reduce the required Build to PR quick tests.
    promotion_fallback = pr and branch == 'main' and not reuse
    exhaustive = candidate or nightly or promotion_fallback
    if exhaustive:
        targets.update(ALL | {'windows-package', 'linux-package'})
    elif any(p.startswith(('host/', 'core/platform/src/platform/updates/',
                           'desktop/app/src/features/updates/', 'tools/release/nsis/'))
             and 'windows' in classify(p) for p in files or ()):
        targets.update(('windows', 'windows-package'))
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
            host = False
        else:
            modes = ['release']
    installer = 'none'
    if 'windows-package' in targets:
        installer = installer_mode(files, approved=light_approved,
                                   force=packages or nightly or not release or branch != 'qubits',
                                   base=release_base, head=head)
    return {
        'installer': installer,
        'diagnostics': (exhaustive or 'diagnostics' in targets) and reuse not in ('full', 'promotion'),
        'quick_scope': ('NAMED' if selected else 'FULL') if quick and (mac or windows or linux) else 'NONE',
        'reuse': reuse or '', 'release_base': release_base or '',
        'pr_packages': selected if quick and not reuse else [],
        'full': candidate, 'quick': quick, 'nightly': nightly, 'mac': mac,
        'cross': windows or linux, 'windows': windows, 'linux': linux,
        'ios': 'ios' in targets, 'android': 'android' in targets, 'bridge': 'bridge' in targets,
        'host': (pr or candidate or nightly) and host,
        'mobile': (pr or candidate or nightly) and bool({'ios', 'android', 'bridge'} & targets),
        'packages': 'windows-package' in targets, 'linux_packages': 'linux-package' in targets,
        'sections': ['quick'] if quick else modes,
        'receipt': candidate or (mac and not quick and not pr),
        'desktop': candidate or mac or windows or linux or bool(reuse),
    }


def validate_jobs(plan, results):
    """The always-running status accepts only explicitly planned skips."""
    expected = {'fast-gate': True, 'macos': plan['mac'], 'cross-platform': plan['cross'],
                'mobile': plan['mobile'], 'host': plan['host'], 'receipt': plan['receipt'],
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
                    packages=os.getenv('PACKAGES') == 'true', reuse=os.getenv('PRIOR_MODE'), head=head,
                    light_approved=os.getenv('NSIS_PARITY') == 'approved-v1')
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
