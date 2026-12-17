#!/usr/bin/env python3
"""Run the workspace suite with plain Cargo. Only verify-coverage opts into LLVM."""
from datetime import datetime, timezone
import json
import re
import runpy
import subprocess
import sys
import time

from flaky_tests import load_entries as load_flaky_entries, skip_args as flaky_skip_args
from test_runner import CARGO, ROOT, execute, isolated_test_environment, outcomes, source_hashes, validate_result


# Each test runs in exactly one shard: libtest filters and `--skip`s match
# substrings of the test path.
APP_TESTS = 'app::integration_tests::'
# Keep file-window admission separate from the editor and sidebar suites.
# They share one binary but each process gets fresh GPUI workers.
OWN_SHARDS = ('a', 'c', 'e', 'f', 'h', 'p', 's')
# agent_view alone is two thirds of the `a` tests; together they ran out of
# threads on CI's macOS runner, so it gets its own shard.
AGENT_VIEW = APP_TESTS + 'agent_view'
WORKSPACE_SHARDS = [
    ('rest', ['--skip', 'app::']),
    ('app', ['app::', '--skip', APP_TESTS]),
    ('app-agent-view', [AGENT_VIEW]),
    ('app-a', [APP_TESTS + 'a', '--skip', AGENT_VIEW]),
    *((f'app-{letter}', [APP_TESTS + letter]) for letter in OWN_SHARDS if letter != 'a'),
    ('app-other', [APP_TESTS, *(arg for letter in OWN_SHARDS for arg in ('--skip', APP_TESTS + letter))]),
]


def failed_test_names(output):
    """Return deduplicated libtest names that reported FAILED, in observed order."""
    seen = set()
    failed = []
    for name, status in outcomes(output):
        if status == 'FAILED' and name not in seen:
            seen.add(name)
            failed.append(name)
    return failed


def prepare_native_fixtures(env, root):
    # workspace-rest runs the whiteboard probe on a clean runner. The separate
    # viewer-pack job does not share its filesystem with the workspace suite.
    if sys.platform in ('darwin', 'win32'):
        subprocess.run([sys.executable, '-B', 'tools/release/package-excalidraw-pack.py'],
                       cwd=root, env=env, check=True, timeout=240)


def required_native_checks():
    native = runpy.run_path(str(ROOT / 'tools/verify-native-dependencies.py'))
    return [*native['CHECKS'], (
        'po-providers',
        'agent::runtimes::puppyone_agent::native_kernel::tests::e2e_native_tests::native_puppyone_http_approval_resume_stop_and_binding',
    )]


def expected_check_names():
    return ['source-index-tests', *(f'workspace-{name}' for name, _ in WORKSPACE_SHARDS),
            *(test for _, test in required_native_checks())]


def run_checks(out, env, *, instrumented=False):
    commands = []
    if instrumented:
        # LLVM scans old workspace binaries too. Only the optional report
        # needs a clean, instrumented build with accumulated profiles.
        commands.append(('clean-workspace', [CARGO, 'llvm-cov', 'clean', '--workspace']))
        base = [CARGO, 'llvm-cov', 'test', '--branch', '--no-report']
    else:
        base = [CARGO, 'test', '--tests']
    base += ['--locked', '--offline', '--workspace', '--features', 'native-probes']
    commands.append(('source-index-tests', [CARGO, 'test', '--locked', '--offline',
                                            '--manifest-path', 'tools/source-index/Cargo.toml']))
    quarantine_skips = flaky_skip_args()
    for name, filters in WORKSPACE_SHARDS:
        commands.append((f'workspace-{name}', [*base, '--no-fail-fast', '--', *filters,
                                                '--skip', 'e2e_native_tests', *quarantine_skips,
                                                '--test-threads=4']))

    checks = []
    for name, command in commands:
        print(f'Running {name}', flush=True)
        # The first shard builds the full workspace on a cold runner.
        start = time.monotonic()
        code, output = execute(command, env=env, timeout=3600 if name == 'workspace-rest' else 1800)
        seconds = round(time.monotonic() - start, 2)
        (out / f'{name}.log').write_text(output, encoding='utf-8')
        failed_tests = failed_test_names(output)
        entry = {'name': name, 'exit': code, 'passed': code == 0, 'seconds': seconds}
        if name != 'clean-workspace':
            count = sum(map(int, re.findall(r'^test result: ok\. (\d+) passed;', output, re.M)))
            entry['passedTests'] = count
            if code == 0 and not count:
                entry.update(passed=False, error='no passing tests found')
                print(f'{name}: no passing tests found', flush=True)
        if failed_tests:
            entry['failedTests'] = failed_tests
        checks.append(entry)
        status = 'passed' if entry['passed'] else f'FAILED (exit {code})'
        print(f'{name}: {status} ({seconds}s)', flush=True)
        for test_name in failed_tests:
            print(f'  FAILED test: {test_name}', flush=True)

    # Use the same workspace features so exact tests reuse the built programs.
    for index, (package, test) in enumerate(required_native_checks()):
        start = time.monotonic()
        code, output = execute([*base, test, '--', '--exact', '--test-threads=1'], env=env, timeout=300)
        seconds = round(time.monotonic() - start, 2)
        (out / f'native-{index}.log').write_text(output, encoding='utf-8')
        error = validate_result(test, code, output)
        checks.append({'package': package, 'name': test, 'exit': code, 'passed': error is None,
                       'error': error, 'seconds': seconds, 'passedTests': int(error is None)})
        print(f'{test}: {error or "passed"}', flush=True)
    return checks


def main():
    out = ROOT / 'artifacts/workspace-tests'
    out.mkdir(parents=True, exist_ok=True)
    receipt = out / 'result.json'
    receipt.unlink(missing_ok=True)
    before = source_hashes()
    with isolated_test_environment() as env:
        prepare_native_fixtures(env, ROOT)
        checks = run_checks(out, env)
    unchanged = source_hashes() == before
    report = dict(checks=checks, quarantinedTests=[entry['name'] for entry in load_flaky_entries()],
                  sourceHashes=before, sourceUnchangedDuringVerification=unchanged,
                  capturedAt=datetime.now(timezone.utc).isoformat(),
                  passed=unchanged and all(check['passed'] for check in checks))
    receipt.write_text(json.dumps(report, indent=2) + '\n', encoding='utf-8')
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
