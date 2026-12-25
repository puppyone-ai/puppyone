"""Promotion boundaries using real Git objects and synthetic CI evidence."""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import ci_plan
import ci_reuse
import ci_sections as sections
import ci_stable


class Promotion(unittest.TestCase):
    def test_clean_merge_uses_the_checked_parent_not_an_arbitrary_equal_tree(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(sections, 'ROOT', Path(tmp)):
            def git(*args, data=''):
                return subprocess.check_output(['git', '-c', 'user.name=CI', '-c', 'user.email=ci@example.invalid',
                                                *args], cwd=tmp, input=data, text=True).strip()
            git('init', '-q')
            empty = git('mktree')
            base = git('commit-tree', empty, '-m', 'main')
            blob = git('hash-object', '-w', '--stdin', data='tested')
            tree = git('mktree', data=f'100644 blob {blob}\tapp\n')
            tip = git('commit-tree', tree, '-p', base, '-m', 'candidate')
            merge = git('commit-tree', tree, '-p', base, '-p', tip, '-m', 'merge')
            changed = git('commit-tree', empty, '-p', base, '-p', tip, '-m', 'changed')
            payload = dict(ref='refs/heads/main', before=base)
            context = dict(repository='a/b', baseCommit=merge)
            self.assertEqual(ci_reuse.promotion_source('push', payload, context), (tip, base, tree))
            self.assertEqual(ci_reuse.promotion_source('push', payload, dict(context, baseCommit=tip)),
                             (tip, base, tree))
            self.assertIsNone(ci_reuse.promotion_source('push', payload, dict(context, baseCommit=changed)))
            self.assertIsNone(ci_reuse.promotion_source('push', dict(payload, ref='refs/heads/qubits'), context))
            receipt = dict(context, runId='83', sourceTree=tree, promotedFrom=tip, passed=True,
                           sectionCommits=dict.fromkeys(sections.SECTIONS, tip),
                           releaseBinarySha256='a' * 64, skipped=[],
                           checks=[dict(name=n, exit=0) for n in sections.ALL])
            self.assertEqual(ci_stable.internal_commit(receipt, merge, '83', 'a/b'), tip)
            for override in (dict(sourceTree=empty), dict(promotedFrom=base), dict(baseCommit=tip),
                             dict(repository='other/repo'), dict(sectionCommits={}), dict(passed=False)):
                with self.subTest(override=override), self.assertRaises(ValueError):
                    ci_stable.internal_commit(dict(receipt, **override), merge, '83', 'a/b')

    def test_candidate_uses_release_diff_not_just_last_push(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / 'output'
            env = dict(GITHUB_EVENT_NAME='push', GITHUB_REF_NAME='qubits', GITHUB_SHA='a'*40,
                       BASE_SHA='b'*40, FULL='true', GITHUB_OUTPUT=str(output))
            with patch.dict(os.environ, env, clear=True), patch.object(sys, 'argv', ['ci_plan.py']), \
                    patch('ci_plan.subprocess.check_output', return_value='c'*40), \
                    patch('ci_plan.changed_files', return_value=['tools/release/identity.py', 'mobile/ios/App.swift']) as diff, \
                    patch('builtins.print') as printer:
                ci_plan.main()
                diff.assert_called_once_with('c'*40, 'a'*40, False)
                result = json.loads(printer.call_args_list[0].args[0])
                self.assertTrue(result['linux_packages'] and result['full'])
                self.assertFalse(result['mobile'])
                self.assertEqual(result['release_base'], 'c'*40)

    def test_no_reuse_after_missing_or_partial_evidence(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            evidence = root / 'gpui-verification'
            evidence.mkdir()
            (root / 'workspace-tests').mkdir()
            ctx = dict(baseCommit='a'*40, runId='12', repository='a/b')
            hashes = {'Cargo.lock': 'c'*64}
            parts = {name: dict(**ctx, section=name, passed=True, sourceHashes=hashes,
                                sourceUnchangedDuringVerification=True, platform='macOS',
                                releaseBinarySha256='d'*64 if name == 'release' else None,
                                checks=[dict(name=n, exit=0, seconds=1) for n in names])
                     for name, names in sections.SECTIONS.items()}
            for name, part in parts.items():
                sections.write(evidence / f'{name}-section.json', part)
            proof = sections.combine(parts, ctx, hashes, full=True)
            proof.update(promotionBase='b'*40, sourceTree='f'*40, platformMatrix=sections.matrix_evidence(
                ci_plan.plan('push', 'qubits', ['README.md'], full=True)))
            workspace = dict(proof, checks=[dict(name=name, passed=True, passedTests=1, exit=0)
                             for name in sections.workspace_tests.expected_check_names()])
            sections.write(root / 'workspace-tests/result.json', workspace)
            def prepare():
                return ci_reuse.prepare(root, ctx, hashes, root / 'out', promotion=('b'*40, 'f'*40))
            with patch('ci_plan.changed_files', return_value=['README.md']), patch('source_identity.source_hashes', return_value=hashes):
                for change in (dict(promotionBase='e'*40), dict(sourceTree='b'*40), dict(skipped=['release']),
                               dict(platformMatrix=None), dict(platformMatrix={'schema': 1}),
                               dict(sectionRuns={}), dict(sectionCommits={}), dict(sourceUnchangedDuringVerification=False)):
                    sections.write(evidence / 'result.json', dict(proof, **change))
                    with self.subTest(change=change), self.assertRaises(ValueError):
                        prepare()
                sections.write(evidence / 'result.json', proof)
                self.assertEqual(prepare(), 'full')
                (evidence / 'release-section.json').unlink()
                with self.assertRaises(ValueError):
                    prepare()


class WindowsSmoke(unittest.TestCase):
    def test_only_the_prepared_pair_from_this_run_can_reach_install(self):
        source = ci_plan.ROOT / 'tests/smoke/installation/windows/smoke_windows_nsis.py'
        spec = importlib.util.spec_from_file_location('smoke', source)
        smoke = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(smoke)
        env = dict(GITHUB_REPOSITORY='org/repo', GITHUB_RUN_ID='12', GITHUB_SHA='a'*40,
                   PUPPYONE_CI_UPDATE_PROBE='1')
        with tempfile.TemporaryDirectory() as tmp, patch.dict(os.environ, env, GITHUB_EVENT_NAME='push'):
            pair = Path(tmp)
            for name in ('ci-signing.cer', 'stable.yml', 'puppyone-0.4.90-x64-setup.exe',
                         'puppyone-0.4.91-x64-setup.exe'):
                (pair / name).write_bytes(name.encode())
            os.environ['NSIS_PAIR_DIGEST'] = smoke.pair_digest(pair)
            self.assertNotEqual(smoke.pair_digest(pair, 'light'), smoke.pair_digest(pair))
            with patch.object(sys, 'argv', ['test', '--prepared', tmp]), patch.object(sys, 'platform', 'win32'), \
                    patch.object(smoke, 'build_pair') as build, patch.object(smoke, 'exercise') as install:
                smoke.main()
                install.assert_called_once()
                for key in (*env, 'NSIS_PAIR_DIGEST'):
                    with patch.dict(os.environ, {key: 'other'}), self.assertRaises(ValueError):
                        smoke.main()
                (pair / 'stable.yml').write_bytes(b'wrong')
                with self.assertRaises(ValueError):
                    smoke.main()
                (pair / 'private.pfx').touch()
                with self.assertRaises(ValueError):
                    smoke.main()
                install.assert_called_once()
                build.assert_not_called()
