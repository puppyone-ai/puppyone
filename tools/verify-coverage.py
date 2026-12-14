#!/usr/bin/env python3
"""Collect production line/branch coverage from a stable, source-bound workspace."""
import argparse
from datetime import datetime, timezone
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
from coverage_report import measure, failures
from flaky_tests import load_entries as load_flaky_entries, skip_args as flaky_skip_args
from test_runner import CARGO, ROOT, execute, isolated_test_environment, outcomes, source_hashes, validate_result


# Each test runs in exactly one shard: libtest filters and `--skip`s match
# substrings of the test path.
APP_TESTS = 'app::integration_tests::'
# Keep file-window admission separate from the editor and sidebar suites.
# They share an instrumented binary but each process gets fresh GPUI workers.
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--baseline', type=Path, default=ROOT / 'fixtures/coverage-baseline.json')
    args = parser.parse_args()
    # Coverage is also a direct entry point, so never inherit a user's profile.
    # Use the same compiler channel and dependency cfgs as the application;
    # RUSTC_BOOTSTRAP only enables LLVM's unstable branch instrumentation.
    with isolated_test_environment({'RUSTC_BOOTSTRAP': '1'}) as env:
        return verify(args, env)


def failed_test_names(output):
    """Return deduplicated libtest names that reported FAILED, in observed order."""
    seen = set()
    failed = []
    for name, status in outcomes(output):
        if status == 'FAILED' and name not in seen:
            seen.add(name)
            failed.append(name)
    return failed


def prepare_native_fixtures(env):
    # workspace-rest runs the whiteboard probe on a clean runner. The separate
    # viewer-pack job does not share its filesystem with instrumented tests.
    if sys.platform in ('darwin', 'win32'):
        subprocess.run([sys.executable, '-B', 'tools/release/package-excalidraw-pack.py'],
                       cwd=ROOT, env=env, check=True, timeout=240)


def verify(args, env):
    out = ROOT / 'artifacts/coverage'
    out.mkdir(parents=True, exist_ok=True)
    receipt = out / 'result.json'
    receipt.unlink(missing_ok=True)
    before = source_hashes()
    prepare_native_fixtures(env)
    compiler = subprocess.check_output([CARGO, '--version'], text=True).strip()
    quarantined = [entry['name'] for entry in load_flaky_entries()]
    quarantine_skips = flaky_skip_args()
    commands = [
        # LLVM scans matching binaries in the target directory, including old
        # feature/source variants. Remove workspace artifacts as well as profiles
        # before compiling one measured snapshot; keep dependency caches.
        ('clean-workspace', [CARGO, 'llvm-cov', 'clean', '--workspace']),
        ('source-index-tests', [CARGO, 'test', '--locked', '--offline', '--manifest-path', 'tools/source-index/Cargo.toml']),
        # The app's shell tests leave threads behind (GPUI test apps never run
        # their quit handlers), and macOS stops one process at 4096 threads.
        # Run them in shards; profiles accumulate across runs (`--no-report`).
        *(
            (f'workspace-{name}', [CARGO, 'llvm-cov', '--branch', '--locked', '--offline', '--workspace', '--features', 'native-probes', '--no-fail-fast', '--no-report', '--', *filters, '--skip', 'e2e_native_tests', *quarantine_skips, '--test-threads=4'])
            for name, filters in WORKSPACE_SHARDS
        ),
    ]
    native = importlib.util.spec_from_file_location('native', ROOT / 'tools/verify-native-dependencies.py')
    module = importlib.util.module_from_spec(native)
    native.loader.exec_module(module)
    required = [*module.CHECKS, ('po-providers', 'agent::runtimes::puppyone_agent::native_kernel::tests::e2e_native_tests::native_puppyone_http_approval_resume_stop_and_binding')]
    checks = []
    for name, command in commands:
        print(f'Coverage: {name}', flush=True)
        # The first shard also builds the full instrumented workspace.
        # On a cold macOS runner compilation alone can take over 20 minutes.
        timeout = 3600 if name == 'workspace-rest' else 1800
        code, output = execute(command, env=env, timeout=timeout)
        (out / f'{name}.log').write_text(output, encoding='utf-8')
        failed_tests = failed_test_names(output)
        entry = {'name': name, 'exit': code, 'passed': code == 0}
        if failed_tests:
            entry['failedTests'] = failed_tests
        checks.append(entry)
        if code != 0:
            print(f'Coverage: {name}: FAILED (exit {code})', flush=True)
            for test_name in failed_tests:
                print(f'  FAILED test: {test_name}', flush=True)
    for index, (package, test) in enumerate(required):
        # Preserve workspace feature unification from the measured build.
        # Selecting one package recompiles different dependency variants and can
        # exhaust disk while linking a second instrumented editor. The exact
        # libtest validator still requires only the requested test to execute.
        code, output = execute([CARGO, 'llvm-cov', 'test', '--branch', '--no-report', '--locked', '--offline', '--workspace', '--features', 'native-probes', test, '--', '--exact', '--test-threads=1'], env=env, timeout=300)
        (out / f'native-{index}.log').write_text(output, encoding='utf-8')
        error = validate_result(test, code, output)
        checks.append({'package': package, 'name': test, 'exit': code, 'passed': error is None, 'error': error})
        print(f'Coverage: {test}: {error or "passed"}', flush=True)
    code, output = execute([CARGO, 'run', '--locked', '--offline', '--manifest-path', 'tools/source-index/Cargo.toml', '--', str(ROOT)], timeout=120)
    (out / 'source-index.log').write_text(output, encoding='utf-8')
    if code:
        raise RuntimeError(f'AST source inventory failed (exit {code}); see {out / "source-index.log"}')
    # Cargo's build messages go to the shared output stream; the JSON begins
    # on its own line after that diagnostic prefix.
    start = output.find('\n{')
    index = json.loads(output[start + 1:] if start >= 0 else output)
    (out / 'source-index.json').write_text(json.dumps(index, indent=2) + '\n', encoding='utf-8')
    lcov = out / 'workspace.lcov'
    lcov.unlink(missing_ok=True)
    code, output = execute([CARGO, 'llvm-cov', 'report', '--workspace', '--lcov', '--output-path', str(lcov)], env=env, timeout=300)
    (out / 'export.log').write_text(output, encoding='utf-8')
    if code:
        raise RuntimeError('LLVM coverage export failed')
    report = measure(lcov.read_text(encoding='utf-8'), index, ROOT)
    baseline = json.loads(args.baseline.read_text(encoding='utf-8'))
    errors = failures(report, baseline)
    unchanged = source_hashes() == before
    report.update(compiler=compiler, checks=checks, quarantinedTests=quarantined, sourceHashes=before,
                  sourceUnchangedDuringVerification=unchanged,
                  capturedAt=datetime.now(timezone.utc).isoformat(), thresholdFailures=errors,
                  passed=unchanged and all(check['passed'] for check in checks) and not errors)
    receipt.write_text(json.dumps(report, indent=2) + '\n', encoding='utf-8')
    print(json.dumps(report['domains'], indent=2))
    failed_summary = []
    for check in checks:
        if check['passed']:
            continue
        if check.get('failedTests'):
            for test_name in check['failedTests']:
                failed_summary.append(f'[{check["name"]}] {test_name}')
        elif check.get('package'):
            detail = check.get('error') or f'exit {check["exit"]}'
            failed_summary.append(f'[{check["package"]}] {check["name"]} ({detail})')
        else:
            failed_summary.append(f'[{check["name"]}] exit {check["exit"]}')
    if failed_summary:
        print('\nFailed tests in coverage:')
        for item in failed_summary:
            print(f'  - {item}')
    for error in errors:
        print(error)
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
