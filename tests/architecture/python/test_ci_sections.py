import copy
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import ci_plan
import ci_sections as ci
import ci_reuse
import ci_stable
import ci_test_binary as binaries
import workspace_tests as suite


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
        self.assertEqual(default['skipped'], ['release'])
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
            dict(checks=[dict(name='workspace-tests', exit=101)]),
            dict(checks=[dict(name='workspace-tests', exit=0)] * 2),
        ]
        for change in mutations:
            parts = copy.deepcopy(self.parts)
            parts['workspace'].update(change)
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

    def test_promotion_checks_the_latest_trusted_push_only(self):
        run = dict(id=27, head_repository={'full_name': 'org/repo'}, head_branch='qubits',
                   head_sha='a' * 40, event='push', status='completed', conclusion='success')
        self.assertEqual(ci_reuse.trusted_run([run], self.context), '27')
        for change in (dict(event='pull_request'), dict(head_branch='main'), dict(head_sha='b'*40),
                       dict(head_repository={'full_name': 'fork/repo'}), dict(status='in_progress')):
            self.assertIsNone(ci_reuse.trusted_run([dict(run, **change)], self.context))
        self.assertIsNone(ci_reuse.trusted_run([run, dict(run, id=28, conclusion='failure')], self.context))

    def test_reuse_only_the_validated_sections_and_keep_their_origin(self):
        for full in (True, False):
            parts = copy.deepcopy(self.parts)
            if not full:
                del parts['release']
            with self.subTest(full=full), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                checks = root / 'gpui-verification'
                checks.mkdir()
                (root / 'workspace-tests').mkdir()
                for key, section in parts.items():
                    ci.write(checks / f'{key}-section.json', section)
                old = ci.combine(parts, self.context, self.hashes, full=full)
                ci.write(checks / 'result.json', old)
                rows = [dict(name=name, exit=0, passed=True, passedTests=1)
                        for name in suite.expected_check_names()]
                ci.write(root / 'workspace-tests/result.json', dict(old, checks=rows))
                with patch('source_identity.source_hashes', return_value=self.hashes):
                    mode = ci_reuse.prepare(root, self.context, self.hashes, root / 'imported')
                    with self.assertRaises(ValueError):
                        ci_reuse.prepare(root, dict(self.context, baseCommit='x'), self.hashes, root / 'wrong')
                    with self.assertRaises(ValueError):
                        ci_reuse.prepare(root, self.context, {'changed': 'x'}, root / 'changed')
                self.assertEqual(mode, 'full' if full else 'regression')
                origin = dict(mode=mode, run='27')
                new = dict(self.context, runId='42')
                if not full:
                    parts['release'] = dict(self.parts['release'], runId='42')
                result = ci.combine(parts, new, self.hashes, full=True, prior=origin)
                ci.validate_candidate(result, '42')
                self.assertEqual(result['sectionRuns']['native'], '27')
                self.assertEqual(result['sectionRuns']['release'], '27' if full else '42')
                with self.assertRaises(ValueError):
                    ci.combine(parts, new, self.hashes, full=True)
                with self.assertRaises(ValueError):
                    ci.combine(parts, new, self.hashes, full=True, prior=dict(origin, run='31'))

    def test_merge_keeps_its_own_identity_and_the_real_origin_of_each_check(self):
        candidate = self.context['baseCommit']
        target = dict(self.context, baseCommit='b' * 40, runId='42')
        prior = dict(mode='full', run='27', commit=candidate)
        proof = ci.combine(self.parts, target, self.hashes, full=True, prior=prior)
        self.assertEqual(proof['baseCommit'], target['baseCommit'])
        self.assertEqual(proof['sectionCommits'], dict.fromkeys(ci.SECTIONS, candidate))
        self.assertEqual(proof['sectionRuns'], dict.fromkeys(ci.SECTIONS, '27'))
        with self.assertRaises(ValueError):
            ci.combine(self.parts, target, self.hashes, full=True, prior=dict(prior, commit='c' * 40))
        proof.update(sourceTree='t', promotedFrom=candidate)
        with patch('ci_stable.git', side_effect=['t', 'parent ' + candidate, 'parent', 't']):
            self.assertEqual(ci_stable.internal_commit(proof, 'b' * 40, '42', 'org/repo'), candidate)
        with patch('ci_stable.git', side_effect=['t', 'parent ' + candidate, 'parent', 'different']):
            with self.assertRaises(ValueError):
                ci_stable.internal_commit(proof, 'b' * 40, '42', 'org/repo')

    def test_pr_and_main_must_be_the_unchanged_candidate_tree(self):
        base, tip = 'b' * 40, 'c' * 40
        pr = dict(base=dict(ref='main', sha=base, repo=dict(full_name='org/repo')),
                  head=dict(ref='qubits', sha=tip, repo=dict(full_name='org/repo')))
        parents = base + ' ' + tip
        def resolve(event, data, refs):
            with patch('ci_reuse.git', side_effect=refs):
                return ci_reuse.promotion_source(event, data, self.context)
        for event, data in [('pull_request', dict(pull_request=pr)),
                            ('push', dict(ref='refs/heads/main', before=base))]:
            self.assertEqual(resolve(event, data, [parents, 'tree', 'tree', base]), (tip, base, 'tree'))
            self.assertIsNone(resolve(event, data, [parents, 'tree', 'tree', 'old-base']))
        self.assertIsNone(resolve('pull_request', dict(pull_request=pr), [parents, 'tree', 'different']))
        for head in (dict(ref='try/demo'), dict(repo=dict(full_name='fork/repo')), dict(sha='d' * 40)):
            changed = dict(pr, head=dict(pr['head'], **head))
            self.assertIsNone(resolve('pull_request', dict(pull_request=changed), [parents]))

    def test_join_requires_workspace_results_and_ignores_optional_coverage(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            out = root / 'artifacts/gpui-verification'
            results = root / 'artifacts/workspace-tests/result.json'
            results.parent.mkdir(parents=True)
            out.mkdir()
            for name, section in self.parts.items():
                ci.write(out / f'{name}-section.json', section)
            rows = [dict(name=name, passed=True, exit=0, passedTests=1, seconds=1) for name in suite.expected_check_names()]
            passing = dict(self.parts['workspace'], checks=rows)
            ci.write(results, passing)
            # The fixture is not a checkout. Exercise the push receipt on every runner,
            # with a fixed tree and base independent of the surrounding workflow.
            push = dict(GITHUB_EVENT_NAME='push', GITHUB_REF='refs/heads/qubits',
                        RELEASE_BASE='b' * 40, GITHUB_STEP_SUMMARY='',
                        RELEASE_PLAN=json.dumps(ci_plan.plan('push', 'qubits', ['Cargo.lock'], full=True)))
            tree = 'c' * 40
            with patch.multiple(ci, ROOT=root, OUT=out), patch.object(ci, 'context', return_value=self.context), \
                    patch.object(ci, 'source_hashes', return_value=self.hashes), \
                    patch('source_identity.source_hashes', return_value=self.hashes), \
                    patch('ci_plan.changed_files', return_value=['Cargo.lock']), patch.dict('os.environ', push), patch('builtins.print'), \
                    patch('ci_sections.subprocess.check_output', return_value=tree + '\n') as git:
                ci.join(True)
                git.assert_called_once_with(['git', 'rev-parse', 'HEAD^{tree}'], cwd=root, text=True)
                report = json.loads((out / 'result.json').read_text())
                self.assertTrue(report['passed'])
                self.assertEqual(report['sourceTree'], tree)
                self.assertEqual(report['promotionBase'], push['RELEASE_BASE'])
                self.assertEqual(ci.validate_matrix(report['platformMatrix'])['installer'], 'light')
                coverage = root / 'artifacts/coverage/result.json'
                coverage.parent.mkdir()
                ci.write(coverage, dict(passed=False, thresholdFailures=['regressed']))
                ci.join(True)
                for change in [dict(checks=rows[:-1]), dict(checks=rows[1:]),
                               dict(checks=[dict(rows[0], passed=False), *rows[1:]]),
                               dict(checks=[dict(rows[0], passedTests=0), *rows[1:]]),
                               dict(checks=[dict(rows[0], exit=101), *rows[1:]]),
                               dict(sourceHashes={'unrelated': '0'})]:
                    ci.write(results, dict(passing, **change))
                    with self.subTest(change=change), self.assertRaises(ValueError):
                        ci.join(True)
                    self.assertFalse((out / 'result.json').exists())
                results.unlink()
                ci.write(coverage, passing)
                with self.assertRaises(FileNotFoundError):
                    ci.join(True)


class TestPrograms(unittest.TestCase):
    def test_workspace_filters_partition_shell_tests_without_gaps_or_duplicates(self):
        prefix = suite.APP_TESTS
        cases = [prefix + letter + '_window::case' for letter in 'abcdefghijklmnopqrstuvwxyz']
        cases += [suite.AGENT_VIEW + '::case', 'app::unit_tests::x', 'workspace::case']
        for case in cases:
            matches = []
            for name, filters in suite.WORKSPACE_SHARDS:
                included = '' if filters[0] == '--skip' else filters[0]
                skips = filters[1::2] if not included else filters[2::2]
                if included in case and not any(skip in case for skip in skips):
                    matches.append(name)
            self.assertEqual(len(matches), 1, (case, matches))
            if case.startswith(prefix + 'f'):
                self.assertEqual(matches, ['app-f'])

    def test_default_and_optional_runs_select_the_same_tests(self):
        self.assertNotIn('coverage', ci.ALL)
        self.assertEqual(ci.SECTIONS['workspace'], ('workspace-tests',))
        with tempfile.TemporaryDirectory() as tmp, patch('builtins.print'), \
                patch.object(suite, 'flaky_skip_args', return_value=['--skip', 'quarantined::case']), \
                patch.object(suite, 'execute', return_value=(0, '')) as execute:
            checks = suite.run_checks(Path(tmp), {})
            commands = [call.args[0] for call in execute.call_args_list]
            self.assertEqual([row['name'] for row in checks], suite.expected_check_names())
            self.assertTrue(all(cmd[1] == 'test' and 'llvm-cov' not in cmd for cmd in commands))
            for cmd in commands[1:1 + len(suite.WORKSPACE_SHARDS)]:
                self.assertIn('native-probes', cmd)
                self.assertIn('quarantined::case', cmd)
                self.assertIn('e2e_native_tests', cmd)
            for row in checks:
                self.assertFalse(row['passed'], 'empty test output must fail even with exit 0')
            execute.reset_mock()
            suite.run_checks(Path(tmp), {}, instrumented=True)
            manual = [call.args[0] for call in execute.call_args_list]
            self.assertEqual(manual[0][1:], ['llvm-cov', 'clean', '--workspace'])
            self.assertEqual(manual[1], commands[0])
            for plain, measured in zip(commands[1:], manual[2:], strict=True):
                self.assertIn('--branch', measured)
                self.assertIn('--no-report', measured)
                self.assertEqual(plain[plain.index('--locked'):], measured[measured.index('--locked'):])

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
