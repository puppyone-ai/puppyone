import copy
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import ci_sections as ci
import ci_test_binary as binaries


class SectionReceipts(unittest.TestCase):
    def setUp(self):
        self.context = dict(baseCommit='a' * 40, runId='27', repository='org/repo')
        self.hashes = {'Cargo.lock': 'f' * 64}
        self.parts = {
            name: dict(**self.context, section=name, platform='macOS',
                       checks=[dict(name=key, exit=0, seconds=1.0) for key in checks],
                       passed=True, sourceHashes=self.hashes, sourceUnchangedDuringVerification=True,
                       releaseBinarySha256='e' * 64 if name == 'release' else None)
            for name, checks in ci.SECTIONS.items()
        }

    def test_complete_and_normal_plans_are_exact(self):
        full = ci.combine(self.parts, self.context, self.hashes, full=True)
        self.assertEqual([row['name'] for row in full['checks']], list(ci.ALL))
        self.assertEqual(full['skipped'], [])
        self.assertEqual(full['releaseBinarySha256'], 'e' * 64)
        ci.validate_candidate(full, '27')
        with self.assertRaises(ValueError):
            ci.validate_candidate(full, '28')
        del self.parts['release']
        default = ci.combine(self.parts, self.context, self.hashes, full=False)
        self.assertEqual(default['skipped'], ['editor-frames', 'release'])
        self.assertIsNone(default['releaseBinarySha256'])
        with self.assertRaises(ValueError):
            ci.validate_candidate(default, '27')
        with self.assertRaises(ValueError):
            ci.combine(self.parts, self.context, self.hashes, full=True)

    def test_wrong_commit_run_source_and_failed_or_duplicate_checks_are_refused(self):
        mutations = [
            dict(section='native'), dict(baseCommit='0' * 40), dict(runId='26'),
            dict(repository='another/repo'), dict(passed=False), dict(sourceHashes={}),
            dict(sourceUnchangedDuringVerification=False), dict(checks=[]),
            dict(checks=[dict(name='coverage', exit=101)]),
            dict(checks=[dict(name='coverage', exit=0)] * 2),
        ]
        for change in mutations:
            parts = copy.deepcopy(self.parts)
            parts['coverage'].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                ci.combine(parts, self.context, self.hashes, full=True)

    def test_release_checksum_and_all_sections_are_required(self):
        for key in ci.SECTIONS:
            parts = self.parts.copy()
            del parts[key]
            with self.subTest(key=key), self.assertRaises(ValueError):
                ci.combine(parts, self.context, self.hashes, full=True)
        self.parts['release']['releaseBinarySha256'] = 'invalid'
        with self.assertRaises(ValueError):
            ci.combine(self.parts, self.context, self.hashes, full=True)

    def test_join_rechecks_coverage_and_discards_stale_receipt(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            out = root / 'artifacts/gpui-verification'
            coverage = root / 'artifacts/coverage/result.json'
            coverage.parent.mkdir(parents=True)
            out.mkdir()
            for name, section in self.parts.items():
                ci.write(out / f'{name}-section.json', section)
            passing = dict(self.parts['coverage'], thresholdFailures=[])
            ci.write(coverage, passing)
            with patch.multiple(ci, ROOT=root, OUT=out), patch.object(ci, 'context', return_value=self.context), \
                    patch.object(ci, 'source_hashes', return_value=self.hashes), \
                    patch('source_identity.source_hashes', return_value=self.hashes), \
                    patch.dict('os.environ', {'GITHUB_STEP_SUMMARY': ''}), patch('builtins.print'):
                ci.join(True)
                self.assertTrue(json.loads((out / 'result.json').read_text())['passed'])
                ci.write(coverage, dict(passing, thresholdFailures=['regressed']))
                with self.assertRaises(ValueError):
                    ci.join(True)
                self.assertFalse((out / 'result.json').exists())


class TestPrograms(unittest.TestCase):
    def test_coverage_filters_partition_shell_tests_without_gaps_or_duplicates(self):
        coverage = runpy.run_path(str(ci.ROOT / 'tools/verify-coverage.py'))
        prefix = coverage['APP_TESTS']
        cases = [prefix + letter + '_window::case' for letter in 'abcdefghijklmnopqrstuvwxyz']
        cases += [coverage['AGENT_VIEW'] + '::case', 'app::unit_tests::x', 'workspace::case']
        for case in cases:
            matches = []
            for name, filters in coverage['WORKSPACE_SHARDS']:
                included = '' if filters[0] == '--skip' else filters[0]
                skips = filters[1::2] if not included else filters[2::2]
                if included in case and not any(skip in case for skip in skips):
                    matches.append(name)
            self.assertEqual(len(matches), 1, (case, matches))
            if case.startswith(prefix + 'f'):
                self.assertEqual(matches, ['app-f'])

    def test_standalone_coverage_requires_its_own_whiteboard_pack_before_cargo(self):
        coverage = runpy.run_path(str(ci.ROOT / 'tools/verify-coverage.py'))
        with tempfile.TemporaryDirectory() as tmp:
            env = {'PUPPYONE_RUST_DATA_DIR': tmp}
            root = Path(tmp)
            with patch.dict(coverage['verify'].__globals__, ROOT=root, source_hashes=lambda: {}), \
                    patch.object(sys, 'platform', 'darwin'), \
                    patch('subprocess.run', side_effect=subprocess.CalledProcessError(1, 'pack')) as run:
                with self.assertRaises(subprocess.CalledProcessError):
                    coverage['verify'](None, env)
                run.assert_called_once_with(
                    [sys.executable, '-B', 'tools/release/package-excalidraw-pack.py'],
                    cwd=root, env=env, check=True, timeout=240)


    def test_renamed_or_missing_filters_cannot_pass_with_zero_cases(self):
        chat = '\n'.join(group + 'example: test' for group in binaries.CHAT)
        self.assertEqual(binaries.test_args('chat', chat)[1], len(binaries.CHAT))
        with self.assertRaises(ValueError):
            binaries.test_args('chat', chat.splitlines()[0])
        with self.assertRaises(ValueError):
            binaries.test_args('windows-update', 'a_new_name: test')
        self.assertEqual(binaries.test_args('windows-update', binaries.UPDATE + ': test')[1], 1)

    def test_modified_program_is_rejected_before_execution(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'chat'
            path.write_bytes(b'original')
            ci.write(path.with_suffix('.json'), {'digest': binaries.digest(path)})
            path.write_bytes(b'changed')
            with patch.object(binaries, 'identity', return_value={}), \
                    patch('subprocess.check_output') as execute, self.assertRaises(ValueError):
                binaries.run('chat', path)
            execute.assert_not_called()


if __name__ == '__main__':
    unittest.main()
