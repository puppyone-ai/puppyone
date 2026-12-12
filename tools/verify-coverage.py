#!/usr/bin/env python3
"""Collect production line/branch coverage from a stable, source-bound workspace."""
import argparse
from datetime import datetime, timezone
import importlib.util
import json
from pathlib import Path
import subprocess
from coverage_report import measure, failures
from test_runner import CARGO, ROOT, execute, isolated_test_environment, source_hashes, validate_result


# Each test runs in exactly one shard: libtest filters and `--skip`s match
# substrings of the test path.
APP_TESTS = 'app::integration_tests::'
OWN_SHARDS = ('a', 'c', 'h', 'p')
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


def verify(args, env):
    out = ROOT / 'artifacts/coverage'
    out.mkdir(parents=True, exist_ok=True)
    receipt = out / 'result.json'
    receipt.unlink(missing_ok=True)
    before = source_hashes()
    compiler = subprocess.check_output([CARGO, '--version'], text=True).strip()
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
            (f'workspace-{name}', [CARGO, 'llvm-cov', '--branch', '--locked', '--offline', '--workspace', '--features', 'native-probes', '--no-fail-fast', '--no-report', '--', *filters, '--skip', 'e2e_native_tests', '--test-threads=4'])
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
        code, output = execute(command, env=env, timeout=1800)
        (out / f'{name}.log').write_text(output, encoding='utf-8')
        checks.append({'name': name, 'exit': code, 'passed': code == 0})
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
    report.update(compiler=compiler, checks=checks, sourceHashes=before,
                  sourceUnchangedDuringVerification=unchanged,
                  capturedAt=datetime.now(timezone.utc).isoformat(), thresholdFailures=errors,
                  passed=unchanged and all(check['passed'] for check in checks) and not errors)
    receipt.write_text(json.dumps(report, indent=2) + '\n', encoding='utf-8')
    print(json.dumps(report['domains'], indent=2))
    for error in errors:
        print(error)
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
