#!/usr/bin/env python3
"""Replay the three frozen behavioral oracles with the current Rust crates.

This is a focused regression check, not evidence of application-wide parity.
The workspace suite runs these same tests as part of its normal inventory.
"""
import argparse
import json

from test_runner import ROOT, run_gate


ORACLES = {
    'agentContract': ('po-contracts', 'agent::contract::unit_tests::public_constants_and_typed_operations_match_the_executed_typescript_contract'),
    'eventCases': ('po-client', 'cloud_access::workbench::events::unit_tests::actual_typescript_event_parser_oracle_including_fragmented_unicode'),
    'autoSave': ('po-file-bench', 'documents::auto_save::unit_tests::actual_typescript_scheduler_transition_oracle'),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--inventory-only', action='store_true', help='list bindings without claiming a verification run')
    args = parser.parse_args()
    if not args.inventory_only:
        (ROOT / 'artifacts/native-oracles/result.json').unlink(missing_ok=True)
    fixture = json.loads((ROOT / 'fixtures/test-parity-oracle.json').read_text(encoding='utf-8'))
    if set(fixture) != {*ORACLES, 'sourceCommit'} or not all(fixture.values()):
        parser.error('each non-empty oracle must have an exact Rust test')
    required = []
    for key, (package, test) in ORACLES.items():
        print(f'{key}: {package} {test}')
        required.append({'package': package, 'test': test})
    if args.inventory_only:
        return 0
    report = run_gate('native-oracles', required, lib_only=True,
                      metadata={'fixtureCommit': fixture['sourceCommit']})
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
