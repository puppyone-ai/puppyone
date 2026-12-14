#!/usr/bin/env python3
"""Shrink-only flaky test quarantine configuration, validation, and runner.

Reads `tests/config/flaky-tests.toml`:
  - `--validate`: verify schema, required owner/issue metadata, uniqueness, and ratchet.
  - `--count`: print the number of quarantined tests.
  - `--skip-args`: print libtest `--skip` arguments (one token per line).
  - `--run`: run every quarantined test in isolation and write a JSON summary.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import re
import shutil
import sys
import tomllib

from test_runner import CARGO, ROOT, execute, isolated_test_environment, validate_result

DEFAULT_CONFIG = ROOT / 'tests/config/flaky-tests.toml'
OUT_DIR = ROOT / 'artifacts/flaky-quarantine'

TEST_NAME_RE = re.compile(r'^[A-Za-z0-9_]+(?:::[A-Za-z0-9_]+)+$')
PACKAGE_RE = re.compile(r'^[a-z0-9][a-z0-9_-]*$')
ISSUE_RE = re.compile(r'^(?:#\d+|https://github\.com/[^/\s]+/[^/\s]+/issues/\d+)$')
DATE_RE = re.compile(r'^\d{4}-\d{2}-\d{2}$')
PLACEHOLDER_OWNERS = {'tbd', 'todo', 'none', 'unknown', 'unassigned', 'n/a'}


def validate_data(data: dict) -> list[str]:
    """Validate parsed TOML data for tests/config/flaky-tests.toml."""
    errors: list[str] = []
    if not isinstance(data, dict):
        return ['quarantine config root must be a TOML table']

    if data.get('schema_version') != 1:
        errors.append('schema_version must be 1')

    policy = data.get('policy')
    max_entries = None
    if not isinstance(policy, dict):
        errors.append('[policy] table is required')
    else:
        raw_max = policy.get('max_entries')
        if isinstance(raw_max, bool) or not isinstance(raw_max, int) or raw_max < 0:
            errors.append('policy.max_entries must be a non-negative integer')
        else:
            max_entries = raw_max

    raw_tests = data.get('tests', [])
    if not isinstance(raw_tests, list):
        errors.append('tests must be an array of [[tests]] tables')
        return errors

    seen_names: set[str] = set()
    for index, entry in enumerate(raw_tests):
        prefix = f'tests[{index}]'
        if not isinstance(entry, dict):
            errors.append(f'{prefix}: entry must be a table')
            continue

        name = entry.get('name')
        if not isinstance(name, str) or not TEST_NAME_RE.match(name):
            errors.append(
                f'{prefix}.name: must be a fully-qualified Rust test path (e.g. mod::test_name)'
            )
        else:
            if name in seen_names:
                errors.append(f'{prefix}.name: duplicate quarantined test {name!r}')
            seen_names.add(name)

        package = entry.get('package')
        if not isinstance(package, str) or not PACKAGE_RE.match(package):
            errors.append(f'{prefix}.package: must name a valid Cargo workspace package')

        owner = entry.get('owner')
        if (
            not isinstance(owner, str)
            or not owner.strip()
            or any(ch.isspace() for ch in owner)
            or owner.strip().lstrip('@').lower() in PLACEHOLDER_OWNERS
        ):
            errors.append(f'{prefix}.owner: must name a responsible owner handle (no spaces or TBD)')

        issue = entry.get('issue')
        if not isinstance(issue, str) or not ISSUE_RE.match(issue.strip()):
            errors.append(
                f'{prefix}.issue: must reference a tracking issue (#123 or GitHub issue URL)'
            )

        reason = entry.get('reason')
        if not isinstance(reason, str) or not reason.strip():
            errors.append(f'{prefix}.reason: must explain why this test is temporarily quarantined')

        added = entry.get('added')
        if not isinstance(added, str) or not DATE_RE.match(added):
            errors.append(f'{prefix}.added: must be an ISO date (YYYY-MM-DD)')
        else:
            try:
                datetime.strptime(added, '%Y-%m-%d')
            except ValueError:
                errors.append(f'{prefix}.added: invalid calendar date {added!r}')

        target = entry.get('target')
        if target is not None and (not isinstance(target, str) or not target.strip()):
            errors.append(f'{prefix}.target: when set, must be a non-empty string')

    if max_entries is not None:
        count = len(raw_tests)
        if count > max_entries:
            errors.append(
                f'quarantine grew to {count} entries, exceeding shrink-only policy.max_entries={max_entries}'
            )
        elif count < max_entries:
            errors.append(
                f'policy.max_entries={max_entries} exceeds current count {count}; '
                'lower max_entries so the quarantine list only shrinks'
            )

    return errors


def load_entries(path: Path = DEFAULT_CONFIG) -> list[dict]:
    """Load and validate quarantined tests from disk."""
    with path.open('rb') as handle:
        data = tomllib.load(handle)
    errors = validate_data(data)
    if errors:
        joined = '\n  - '.join(errors)
        raise ValueError(f'Invalid flaky test quarantine {path}:\n  - {joined}')
    return list(data.get('tests', []))


def skip_args(path: Path = DEFAULT_CONFIG) -> list[str]:
    """Return libtest `--skip <test>` arguments for every quarantined test."""
    if not path.exists():
        return []
    args: list[str] = []
    for entry in load_entries(path):
        args.extend(['--skip', entry['name']])
    return args


def build_test_command(entry: dict, *, offline: bool = True, cargo: str = CARGO) -> list[str]:
    """Build the exact Cargo command to execute a single quarantined test."""
    cmd = [cargo, 'test', '--locked']
    if offline:
        cmd.append('--offline')
    cmd.extend(['-p', entry['package']])
    if entry.get('target'):
        cmd.extend(['--bin', entry['target']])
    cmd.extend(['--', entry['name'], '--exact', '--nocapture', '--color=never'])
    return cmd


def run_quarantined(
    path: Path = DEFAULT_CONFIG,
    *,
    offline: bool = True,
    out_dir: Path = OUT_DIR,
    runner=execute,
) -> dict:
    """Execute every quarantined test in isolation and return a JSON-serializable report."""
    entries = load_entries(path)
    out_dir.mkdir(parents=True, exist_ok=True)
    results = []
    if not entries:
        print('Flaky quarantine is empty (0 tests). Nothing to run.', flush=True)
    for index, entry in enumerate(entries):
        name = entry['name']
        cmd = build_test_command(entry, offline=offline)
        with isolated_test_environment() as test_env:
            code, output = runner(cmd, env=test_env, timeout=300)
        error = validate_result(name, code, output)
        log_name = f'{index:02d}-{name.split("::")[-1]}.log'
        (out_dir / log_name).write_text(output)
        passed = error is None
        status = 'PASSED (candidate to graduate out of quarantine)' if passed else f'FAILED ({error})'
        print(f'[quarantine] {name} (owner={entry["owner"]}, issue={entry["issue"]}): {status}', flush=True)
        results.append({
            'name': name,
            'package': entry['package'],
            'owner': entry['owner'],
            'issue': entry['issue'],
            'passed': passed,
            'exit': code,
            'error': error,
            'log': log_name,
        })

    report = {
        'capturedAt': datetime.now(timezone.utc).isoformat(),
        'config': str(path.relative_to(ROOT)) if path.is_relative_to(ROOT) else str(path),
        'count': len(entries),
        'passed': all(row['passed'] for row in results),
        'results': results,
    }
    (out_dir / 'result.json').write_text(json.dumps(report, ensure_ascii=False, indent=2) + '\n')
    return report


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--config', type=Path, default=DEFAULT_CONFIG)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument('--validate', action='store_true', help='validate quarantine config and shrink-only ratchet')
    group.add_argument('--count', action='store_true', help='print number of quarantined tests')
    group.add_argument('--skip-args', action='store_true', help='print libtest --skip arguments (one per line)')
    group.add_argument('--run', action='store_true', help='run all quarantined tests')
    parser.add_argument('--online', action='store_true', help='omit --offline when invoking cargo test')
    args = parser.parse_args(argv)

    try:
        entries = load_entries(args.config)
    except (OSError, tomllib.TOMLDecodeError, ValueError) as exc:
        print(str(exc), file=sys.stderr)
        return 1

    if args.validate:
        print(f'Flaky quarantine valid: {len(entries)} quarantined test(s).')
        return 0
    if args.count:
        print(len(entries))
        return 0
    if args.skip_args:
        for arg in skip_args(args.config):
            print(arg)
        return 0
    if args.run:
        report = run_quarantined(args.config, offline=not args.online)
        return 0 if report['passed'] else 1
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
