import json
from pathlib import Path
import tempfile
import unittest

import flaky_tests


def valid_entry(**overrides):
    base = {
        'name': 'app::integration_tests::example::flaky_case',
        'package': 'po-app',
        'owner': '@alice',
        'issue': 'https://github.com/puppyone-ai/puppyone/issues/42',
        'reason': 'Intermittent timing flake awaiting test clock',
        'added': '2026-12-11',
    }
    base.update(overrides)
    return base


class FlakyQuarantineValidation(unittest.TestCase):
    def test_repository_config_is_valid(self):
        entries = flaky_tests.load_entries(flaky_tests.DEFAULT_CONFIG)
        self.assertIsInstance(entries, list)

    def test_empty_quarantine_passes_validation(self):
        data = {'schema_version': 1, 'policy': {'max_entries': 0}}
        self.assertEqual(flaky_tests.validate_data(data), [])

    def test_valid_quarantined_entry_passes_and_emits_skip_args(self):
        toml_text = """
schema_version = 1

[policy]
max_entries = 1

[[tests]]
name = "app::integration_tests::example::flaky_case"
package = "po-app"
owner = "@alice"
issue = "#123"
reason = "Intermittent timing flake"
added = "2026-12-11"
"""
        with tempfile.TemporaryDirectory() as tmp:
            cfg = Path(tmp) / 'flaky-tests.toml'
            cfg.write_text(toml_text)
            entries = flaky_tests.load_entries(cfg)
            self.assertEqual(len(entries), 1)
            self.assertEqual(
                flaky_tests.skip_args(cfg),
                ['--skip', 'app::integration_tests::example::flaky_case'],
            )

    def test_missing_owner_or_issue_is_rejected(self):
        for field, bad_value in [
            ('owner', ''),
            ('owner', 'TBD'),
            ('owner', 'has spaces'),
            ('issue', ''),
            ('issue', 'not-an-issue'),
            ('reason', '   '),
            ('added', '2026-13-45'),
            ('name', 'bare_name_without_module'),
            ('package', 'INVALID PACKAGE'),
        ]:
            with self.subTest(field=field, bad_value=bad_value):
                data = {
                    'schema_version': 1,
                    'policy': {'max_entries': 1},
                    'tests': [valid_entry(**{field: bad_value})],
                }
                errors = flaky_tests.validate_data(data)
                self.assertTrue(errors, f'expected validation failure for {field}={bad_value!r}')

    def test_duplicate_test_names_are_rejected(self):
        data = {
            'schema_version': 1,
            'policy': {'max_entries': 2},
            'tests': [valid_entry(), valid_entry()],
        }
        errors = flaky_tests.validate_data(data)
        self.assertTrue(any('duplicate' in err for err in errors), errors)

    def test_shrink_only_ratchet_rejects_growth_and_stale_ceiling(self):
        grew = {
            'schema_version': 1,
            'policy': {'max_entries': 0},
            'tests': [valid_entry()],
        }
        self.assertTrue(any('grew' in err for err in flaky_tests.validate_data(grew)))

        stale = {
            'schema_version': 1,
            'policy': {'max_entries': 1},
            'tests': [],
        }
        self.assertTrue(any('lower max_entries' in err for err in flaky_tests.validate_data(stale)))


class FlakyQuarantineRunner(unittest.TestCase):
    def test_empty_quarantine_runs_nothing_and_passes(self):
        called = []
        with tempfile.TemporaryDirectory() as tmp:
            cfg = Path(tmp) / 'flaky-tests.toml'
            out = Path(tmp) / 'out'
            cfg.write_text('schema_version = 1\n\n[policy]\nmax_entries = 0\n')
            report = flaky_tests.run_quarantined(
                cfg,
                out_dir=out,
                runner=lambda cmd, **kwargs: called.append(cmd) or (0, ''),
            )
            self.assertTrue(report['passed'])
            self.assertEqual(report['count'], 0)
            self.assertEqual(called, [])
            self.assertTrue((out / 'result.json').exists())

    def test_runner_executes_exact_test_and_reports_pass_and_failure(self):
        toml_text = """
schema_version = 1

[policy]
max_entries = 2

[[tests]]
name = "app::integration_tests::alpha::passes_now"
package = "po-app"
owner = "@alice"
issue = "#10"
reason = "Previously flaky"
added = "2026-12-11"

[[tests]]
name = "app::integration_tests::beta::still_fails"
package = "po-app"
owner = "@bob"
issue = "#11"
reason = "Still timing dependent"
added = "2026-12-11"
"""
        commands = []

        def fake_runner(cmd, **kwargs):
            commands.append(cmd)
            if 'app::integration_tests::alpha::passes_now' in cmd:
                out = (
                    'running 1 test\n'
                    'test app::integration_tests::alpha::passes_now ... ok\n\n'
                    'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n'
                )
                return 0, out
            out = (
                'running 1 test\n'
                'test app::integration_tests::beta::still_fails ... FAILED\n\n'
                'test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n'
            )
            return 101, out

        with tempfile.TemporaryDirectory() as tmp:
            cfg = Path(tmp) / 'flaky-tests.toml'
            out = Path(tmp) / 'out'
            cfg.write_text(toml_text)
            report = flaky_tests.run_quarantined(cfg, out_dir=out, runner=fake_runner)
            self.assertFalse(report['passed'])
            self.assertEqual(report['count'], 2)
            self.assertEqual([r['passed'] for r in report['results']], [True, False])
            self.assertIn('--exact', commands[0])
            self.assertIn('app::integration_tests::alpha::passes_now', commands[0])
            saved = json.loads((out / 'result.json').read_text())
            self.assertEqual(saved['count'], 2)


if __name__ == '__main__':
    unittest.main()
