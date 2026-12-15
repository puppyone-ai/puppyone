#!/usr/bin/env python3
"""Collect production line/branch coverage from a stable, source-bound workspace."""
import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import subprocess
from coverage_report import measure, failures
from flaky_tests import load_entries as load_flaky_entries
from test_runner import CARGO, ROOT, execute, isolated_test_environment, source_hashes
from workspace_tests import prepare_native_fixtures, run_checks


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
    prepare_native_fixtures(env, ROOT)
    compiler = subprocess.check_output([CARGO, '--version'], text=True).strip()
    quarantined = [entry['name'] for entry in load_flaky_entries()]
    checks = run_checks(out, env, instrumented=True)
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
