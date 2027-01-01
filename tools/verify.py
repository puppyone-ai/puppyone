#!/usr/bin/env python3
"""Layered Rust/GPUI verification suite with source-bound cryptographic receipts.

Every check runs, even after one fails, and the summary lists all failures
with their logs. Checks run side by side in three lanes: quick read-only
architecture/source checks share a small pool (`light`), Cargo build/test
checks run one at a time (`cargo`). Timed benchmarks run separately with
`--layer performance`.

    python3 tools/verify.py                       # full verification + receipt
    python3 tools/verify.py --layer architecture  # fast static/AST/layout gate
    python3 tools/verify.py --layer unit          # L1 pure unit tests only
    python3 tools/verify.py --only clippy,assets  # rerun a subset; no receipt
    python3 tools/verify.py --list                # list checks, lanes, and layers
"""
import argparse
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
from datetime import datetime
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import time
from flaky_tests import skip_args as flaky_skip_args
from source_identity import source_hashes
from test_runner import outcomes

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'artifacts/gpui-verification'
PYTHON = sys.executable or 'python3'
CARGO = shutil.which('cargo') or str(Path.home() / ('.cargo/bin/cargo.exe' if os.name == 'nt' else '.cargo/bin/cargo'))

# (name, command, lane, checks it reads the output of). Lanes: `light` checks
# read sources and AST invariants; `cargo` checks build or run Rust; `alone`
# checks measure time and wait until nothing else runs.
CHECKS = [
    ('test-layout', [PYTHON, '-B', 'tools/check-test-layout.py'], 'light', ()),
    ('flaky-config', [PYTHON, '-B', 'tools/flaky_tests.py', '--validate'], 'light', ()),
    ('boundaries', [PYTHON, '-B', 'tools/check-ui-boundaries.py'], 'light', ()),
    ('platform-boundaries', [PYTHON, '-B', 'tools/check-platform-boundaries.py'], 'light', ()),
    ('mobile-ios', [PYTHON, '-B', 'mobile/tools/check_ios_structure.py'], 'light', ()),
    ('mobile-android', [PYTHON, '-B', 'mobile/tools/check_android_structure.py'], 'light', ()),
    ('core-dependencies', [PYTHON, '-B', 'tools/check-core-dependencies.py'], 'light', ()),
    ('provider-names', [PYTHON, '-B', 'tools/check-provider-names.py'], 'light', ()),
    ('editor-architecture', [PYTHON, '-B', 'tools/check-editor-architecture.py'], 'light', ()),
    ('assets', [PYTHON, '-B', 'tools/generate-assets-rs.py', '--check'], 'light', ()),
    ('test-runner', [PYTHON, '-B', 'tools/run_python_tests.py', 'architecture'], 'light', ()),
    ('release-tools', [PYTHON, '-B', 'tools/run_python_tests.py', 'release'], 'light', ()),
    ('clippy', [CARGO, 'clippy', '--locked', '--workspace', '--all-targets', '--features', 'native-probes,live-tests,perf-bench', '--', '-D', 'warnings'], 'cargo', ()),
    ('viewer-pack', [PYTHON, '-B', 'tools/verify-viewer-pack.py'], 'cargo', ()),
    ('filesystem-case-sensitivity', [PYTHON, '-B', 'tools/verify-filesystem-case-sensitivity.py'], 'cargo', ()),
    ('native-editor', [PYTHON, '-B', 'tools/verify-native-editor.py'], 'cargo', ()),
    ('workspace-tests', [PYTHON, '-B', 'tools/workspace_tests.py'], 'cargo', ()),
    ('release', [CARGO, 'build', '--locked', '--release'], 'cargo', ()),
]

# Standalone per-layer Rust invocations exposed via `--layer <name>`.
LAYER_CHECKS = {
    'architecture': [
        c for c in CHECKS if c[0] in ('test-layout', 'flaky-config', 'boundaries', 'platform-boundaries', 'mobile-ios', 'mobile-android', 'core-dependencies', 'provider-names', 'editor-architecture', 'assets', 'test-runner', 'release-tools')
    ],
    'unit': [
        ('unit', [CARGO, 'test', '--locked', '--workspace', '--', 'unit_tests::'], 'cargo', ()),
    ],
    'component': [
        ('component', [CARGO, 'test', '--locked', '--workspace', '--', 'component_tests::'], 'cargo', ()),
    ],
    'integration': [
        ('integration', [CARGO, 'test', '--locked', '--workspace', '--', 'integration_tests::'], 'cargo', ()),
    ],
    'flaky': [
        ('flaky', [PYTHON, '-B', 'tools/flaky_tests.py', '--run'], 'cargo', ()),
    ],
    'e2e-native': [
        ('native-dependencies', [PYTHON, '-B', 'tools/verify-native-dependencies.py'], 'cargo', ()),
        ('viewer-pack', [PYTHON, '-B', 'tools/verify-viewer-pack.py'], 'cargo', ()),
    ],
    'performance': [
        ('editor-frames', [PYTHON, '-B', 'tools/bench-editor.py', '--check', '--repeat', '3'], 'alone', ()),
    ],
}

# The order the `cargo` lane takes during a full verification run.
CARGO_ORDER = [
    'clippy',
    'viewer-pack',
    'filesystem-case-sensitivity',
    'native-editor',
    'workspace-tests',
    'release',
]


def schedule(checks, light_slots, serial=False):
    """Yield batches of checks that may start now, given what finished.

    A generator protocol keeps the policy testable without processes: send
    it the names that finished since the last batch.
    """
    pending = list(checks)
    running = set()
    finished = set()
    lanes = {name: lane for name, _, lane, _ in checks}
    while pending or running:
        ready = []
        for check in list(pending):
            name, _, lane, needs = check
            # Running includes what this batch already started.
            busy = [lanes[other] for other in running]
            if serial:
                allowed = not busy
            elif lane == 'alone':
                # Everything else first, then this one by itself.
                allowed = not busy and all(other[2] == 'alone' for other in pending)
            elif lane == 'cargo':
                allowed = 'cargo' not in busy and 'alone' not in busy
            else:
                allowed = 'alone' not in busy and busy.count('light') < light_slots
            if allowed and all(dependency in finished or dependency not in lanes for dependency in needs):
                ready.append(check)
                pending.remove(check)
                running.add(name)
        done = yield ready
        for name in done or ():
            running.discard(name)
            finished.add(name)


def ordered(checks):
    """Light checks as listed, then the cargo lane in CARGO_ORDER, then the timed ones."""
    rank = {name: index for index, name in enumerate(CARGO_ORDER)}
    return ([check for check in checks if check[2] == 'light']
            + sorted((check for check in checks if check[2] == 'cargo'),
                     key=lambda check: rank.get(check[0], len(CARGO_ORDER)))
            + [check for check in checks if check[2] == 'alone'])


def run(check):
    name, command, _, _ = check
    started = time.monotonic()
    with (OUT / f'{name}.log').open('w', encoding='utf-8') as log:
        code = subprocess.run(command, cwd=ROOT, stdout=log, stderr=subprocess.STDOUT).returncode
    return {'name': name, 'exit': code, 'seconds': round(time.monotonic() - started, 1)}


def duration(seconds):
    minutes, seconds = divmod(int(seconds), 60)
    return f'{minutes}m{seconds:02d}s' if minutes else f'{seconds}s'


FAILURE_LINE = re.compile(r'FAILED|panicked|[Ee]rror|: exit \d|timed out|not discovered|exceeded')
RUN_GATE_FAILURE = re.compile(r'^([A-Za-z0-9_]+(?:::[A-Za-z0-9_]+)+): (?!passed$).+$', re.M)
EXPLICIT_FAILED_TEST = re.compile(r'^\s*FAILED test:\s*(\S+)\s*$', re.M)


def excerpt(name, flagged=30, last=40):
    """The log lines that name a failure, then the end of the log.

    A gate that runs thousands of tests prints the one that failed long
    before its last line."""
    text = (OUT / f'{name}.log').read_text(encoding='utf-8', errors='replace').rstrip('\n').splitlines()
    failures = [line for line in text[:-last] if FAILURE_LINE.search(line)]
    shown = failures[:flagged] + ([f'… {len(failures) - flagged} more'] if len(failures) > flagged else [])
    return '\n'.join(shown + (['…'] if shown else []) + text[-last:])


def _extract_failed_from_log(text):
    seen = set()
    found = []
    for name, status in outcomes(text):
        if status == 'FAILED' and name not in seen:
            seen.add(name)
            found.append(name)
    for match in EXPLICIT_FAILED_TEST.finditer(text):
        name = match.group(1)
        if name not in seen:
            seen.add(name)
            found.append(name)
    for match in RUN_GATE_FAILURE.finditer(text):
        name = match.group(1)
        if name not in seen:
            seen.add(name)
            found.append(name)
    return found


def collect_failed_tests(check_names=None, *, artifacts_dir=None, out_dir=None):
    """Collect (source, test_name) pairs for failed tests across verification artifacts."""
    out = out_dir or OUT
    artifacts = artifacts_dir or out.parent
    seen = set()
    found = []

    def add(source, test_name):
        key = (source, test_name)
        if key not in seen:
            seen.add(key)
            found.append(key)

    scan_workspace = check_names is None or 'workspace-tests' in check_names
    workspace_dir = artifacts / 'workspace-tests'
    if scan_workspace and workspace_dir.is_dir():
        receipt_path = workspace_dir / 'result.json'
        scanned_logs = set()
        if receipt_path.is_file():
            try:
                receipt = json.loads(receipt_path.read_text(errors='replace'))
            except json.JSONDecodeError:
                receipt = {}
            for entry in receipt.get('checks', []):
                if entry.get('passed', True):
                    continue
                shard = entry.get('name', 'workspace-tests')
                if entry.get('package'):
                    add(f'workspace-tests/{entry["package"]}', shard)
                    continue
                if entry.get('failedTests'):
                    for test_name in entry['failedTests']:
                        add(f'workspace-tests/{shard}', test_name)
                shard_log = workspace_dir / f'{shard}.log'
                if shard_log.is_file():
                    scanned_logs.add(shard_log.name)
                    for test_name in _extract_failed_from_log(shard_log.read_text(errors='replace')):
                        add(f'workspace-tests/{shard}', test_name)
        for log_path in sorted(workspace_dir.glob('*.log')):
            if log_path.name in scanned_logs:
                continue
            for test_name in _extract_failed_from_log(log_path.read_text(errors='replace')):
                add(f'workspace-tests/{log_path.stem}', test_name)

    if check_names is None:
        log_names = [p.stem for p in sorted(out.glob('*.log'))] if out.is_dir() else []
    else:
        log_names = list(check_names)
    for name in log_names:
        log_path = out / f'{name}.log'
        if not log_path.is_file():
            continue
        for test_name in _extract_failed_from_log(log_path.read_text(errors='replace')):
            if name == 'workspace-tests' and any(src.startswith('workspace-tests/') and t == test_name for src, t in found):
                continue
            add(name, test_name)
    return found


def write_step_summary(failed_checks, failed_tests, *, summary_path=None):
    target = summary_path or os.environ.get('GITHUB_STEP_SUMMARY')
    if not target or (not failed_checks and not failed_tests):
        return
    lines = ['### Rust verification failures\n']
    if failed_checks:
        lines.append('- Failed checks: ' + ', '.join(f'`{name}`' for name in failed_checks))
    if failed_tests:
        lines.append(f'\n#### Failed tests ({len(failed_tests)})\n')
        for source, test_name in failed_tests:
            lines.append(f'- `[{source}]` `{test_name}`')
    lines.append('')
    with Path(target).open('a', encoding='utf-8') as handle:
        handle.write('\n'.join(lines) + '\n')


def dependency_tree():
    tree = subprocess.check_output([CARGO, 'tree', '--locked'], cwd=ROOT, text=True, encoding='utf-8')
    (OUT / 'dependencies.txt').write_text(tree, encoding='utf-8')
    problems = []
    if 'gpui-kit v0.8.0' not in tree or 'gpui v0.2.2' in tree:
        problems.append('the app must build on gpui-kit 0.8.0 and not gpui 0.2.2')
    if 'gpui-pre v0.3.9' not in tree:
        problems.append('the app must build on gpui-pre 0.3.9')
    for name in ['egui v', 'eframe v', 'gpui-kit-markdown-editor v']:
        if name in tree:
            problems.append(f'retired dependency in the tree: {name.strip()}')
    return problems


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--only', help='comma-separated checks to run; no receipt is written')
    parser.add_argument('--layer', choices=sorted(LAYER_CHECKS),
                        help='run a single canonical verification layer; no release receipt is written')
    parser.add_argument('--jobs', type=int, default=min(4, os.cpu_count() or 1),
                        help='light checks that may run at once (default: up to 4)')
    parser.add_argument('--serial', action='store_true', help='one check at a time, in the listed order')
    parser.add_argument('--list', action='store_true', help='print the checks and their lanes')
    parser.add_argument('--summarize-failures', action='store_true',
                        help='print failed test names from existing verification artifacts')
    args = parser.parse_args()

    if args.summarize_failures:
        failed_tests = collect_failed_tests()
        if failed_tests:
            print(f'Failed tests ({len(failed_tests)}):')
            for source, test_name in failed_tests:
                print(f'  - [{source}] {test_name}')
            write_step_summary([], failed_tests)
        else:
            print('No individual failed Rust tests recorded in verification artifacts.')
        return 0

    active_pool = list(LAYER_CHECKS[args.layer]) if args.layer else CHECKS
    if args.layer in ('unit', 'component', 'integration'):
        skips = flaky_skip_args()
        if skips:
            active_pool = [
                (name, [*cmd, *skips], lane, needs)
                for name, cmd, lane, needs in active_pool
            ]
    names = {name for name, _, _, _ in active_pool}
    if args.list:
        for name, _, lane, needs in ordered(active_pool):
            print(f'{name:<30}{lane:<7}{", ".join(needs)}')
        return 0
    if args.layer and args.only:
        raise SystemExit('--layer and --only cannot be combined')

    skipped = sorted(filter(None, os.environ.get('PUPPYONE_VERIFY_SKIP', '').split(',')))
    only = sorted(filter(None, (args.only or '').split(',')))
    for label, chosen in (('PUPPYONE_VERIFY_SKIP', skipped), ('--only', only)):
        if set(chosen) - names:
            raise SystemExit(f'{label} names no such check: {", ".join(sorted(set(chosen) - names))}')

    OUT.mkdir(parents=True, exist_ok=True)
    is_partial = bool(only or args.layer)
    if not is_partial:
        (OUT / 'result.json').unlink(missing_ok=True)
    verified_sources = source_hashes()
    selected = [check for check in ordered(active_pool)
                if check[0] not in skipped and (not only or check[0] in only)]
    for name in skipped:
        print(f'Skipping {name} (PUPPYONE_VERIFY_SKIP).', flush=True)

    started = time.monotonic()
    results = {}
    plan = schedule(selected, max(args.jobs, 1), serial=args.serial)
    batch = next(plan)
    with ThreadPoolExecutor(max_workers=max(args.jobs, 1) + 1) as pool:
        running = {}
        while batch is not None:
            for check in batch:
                print(f'Checking {check[0]}…', flush=True)
                running[pool.submit(run, check)] = check[0]
            if not running:
                break
            finished, _ = wait(running, return_when=FIRST_COMPLETED)
            names_done = []
            for future in finished:
                result = future.result()
                results[result['name']] = result
                names_done.append(running.pop(future))
                mark = 'passed' if result['exit'] == 0 else f'FAILED (exit {result["exit"]})'
                print(f'{result["name"]}: {mark} in {duration(result["seconds"])}', flush=True)
            try:
                batch = plan.send(names_done)
            except StopIteration:
                batch = None

    checks = [results[name] for name, _, _, _ in active_pool if name in results]
    failed = [check for check in checks if check['exit']]
    needs = {name: dependencies for name, _, _, dependencies in active_pool}
    for check in failed:
        upstream = [name for name in needs[check['name']] if results.get(name, {}).get('exit')]
        if upstream:
            check['afterFailed'] = upstream
    problems = dependency_tree() if not is_partial else []
    unchanged = source_hashes() == verified_sources
    failed_tests = collect_failed_tests([check['name'] for check in failed]) if failed else []
    summary = {
        'passed': not failed and not problems and unchanged,
        'complete': not is_partial,
        'layer': args.layer,
        'seconds': round(time.monotonic() - started, 1),
        'checks': checks, 'skipped': skipped, 'dependencyProblems': problems,
        'failedTests': [{'check': src, 'test': test} for src, test in failed_tests],
        'sourceUnchangedDuringVerification': unchanged,
    }
    (OUT / 'summary.json').write_text(json.dumps(summary, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')

    for check in failed:
        print(f'\n──── {check["name"]} (exit {check["exit"]}) · {OUT / (check["name"] + ".log")}')
        print(excerpt(check['name']))
    print(f'\n{len(checks) - len(failed)} of {len(checks)} checks passed in {duration(summary["seconds"])}'
          + (f'; {len(skipped)} skipped' if skipped else '') + '.')
    if failed:
        print('Failed: ' + ', '.join(check['name'] + (f' (after {", ".join(check["afterFailed"])} failed)'
                                                       if check.get('afterFailed') else '')
                                     for check in failed))
        if failed_tests:
            print(f'Failed tests ({len(failed_tests)}):')
            for source, test_name in failed_tests:
                print(f'  - [{source}] {test_name}')
        write_step_summary([check['name'] for check in failed], failed_tests)
    for problem in problems:
        print(f'Dependency tree: {problem}')
    if not unchanged:
        print('Local implementation changed during verification; rerun against one stable source snapshot.')
    if not summary['passed']:
        return 1
    if is_partial:
        print('Selected checks passed. Run every check to write the release receipt.')
        return 0

    receipt = {
        'framework': 'gpui-kit 0.8.0 / gpui-pre 0.3.9', 'passed': True,
        'verifiedAt': datetime.now().astimezone().isoformat(),
        'platform': platform.platform(), 'checks': checks, 'skipped': skipped,
        'baseCommit': subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip(),
        'implementation': 'puppy-one-rust at baseCommit; sourceHashes record the verified files, including uncommitted changes',
        'sourceUnchangedDuringVerification': True,
        'sourceHashes': verified_sources,
        'releaseBinarySha256': None if 'release' in skipped else hashlib.sha256((Path(json.loads(
            subprocess.check_output([CARGO, 'metadata', '--locked', '--offline', '--no-deps', '--format-version=1'],
                                    cwd=ROOT, text=True, encoding='utf-8'))['target_directory']) / ('release/puppy-one-rust.exe' if os.name == 'nt' else 'release/puppy-one-rust')).read_bytes()).hexdigest(),
    }
    (OUT / 'result.json').write_text(json.dumps(receipt, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')
    print('GPUI verification passed.', flush=True)
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
