"""Table tests for the GitHub planner and required status."""
import unittest
from unittest.mock import patch

import ci_plan
import ci_quick


def select(*paths, event='pull_request', branch='qubits', **kwargs):
    return ci_plan.plan(event, branch, paths, **kwargs)


class RoutingTests(unittest.TestCase):
    def test_mobile_native_changes_do_not_compile_desktop(self):
        for platform, source in [('ios', 'mobile/ios/PuppyOne/Chat.swift'),
                                 ('ios', 'mobile/tools/check_ios_structure.py'),
                                 ('android', 'mobile/tools/check_android_structure.py'),
                                 ('ios', 'tests/smoke/chat/ios/SmokeTests.swift'),
                                 ('android', 'mobile/android/ui/Chat.kt'),
                                 ('android', 'tests/regression/workbench/unit/android/StoreTest.kt')]:
            result = select(source)
            self.assertEqual([p for p in ('ios', 'android') if result[p]], [platform])
            self.assertTrue(result['mobile'])
            for key in ('mac', 'windows', 'linux', 'bridge', 'receipt', 'desktop'):
                self.assertFalse(result[key], (key, source))

    def test_bridge_and_mobile_fixtures_reach_both_apps(self):
        for path in ('mobile/bridge/src/chat.rs', 'mobile/bindgen/Cargo.toml',
                     'mobile/shared/sample-data.json', 'mobile/tools/gen_assets.py',
                     'tests/regression/chat/unit/po_mobile/chat.rs'):
            result = select(path)
            self.assertTrue(all(result[k] for k in ('ios', 'android', 'bridge')))
            self.assertFalse(result['desktop'])

    def test_shared_mobile_contract_reaches_every_consumer(self):
        checks = select('mobile/tools/bridge_boundaries.py')
        self.assertTrue(checks['ios'] and checks['android'])
        self.assertFalse(checks['desktop'])
        fixture = select('tests/regression/chat/unit/fixtures/mobile-chat.json')
        self.assertTrue(all(fixture[k] for k in ('ios', 'android', 'bridge', 'desktop')))

    def test_crate_selection_and_rename_union(self):
        result = select('desktop/ui/src/chat.rs', 'tests/regression/chat/component/po_app/ui/chat.rs')
        self.assertEqual(result['pr_packages'], ['po-app', 'po-file-bench', 'po-ui'])
        self.assertTrue(result['quick'])
        self.assertFalse(result['mobile'])
        self.assertTrue(result['mac'] and result['windows'])
        self.assertFalse(result['receipt'])
        self.assertEqual(select('desktop/app/src/main.rs', 'Cargo.lock')['pr_packages'], [])
        self.assertTrue(select('mobile/ios/old.swift', 'desktop/app/new.rs')['mobile'])
        with patch('ci_plan.subprocess.check_output', return_value=b'a\x00b\x00') as run:
            self.assertEqual(ci_plan.changed_files('a'*40, 'b'*40, True), ['a', 'b'])
            self.assertIn('--no-renames', run.call_args.args[0])
            self.assertIn('a'*40 + '...' + 'b'*40, run.call_args.args[0])

    def test_new_unknown_and_shared_changes_expand(self):
        for paths in [['shared/rust/contracts/src/lib.rs'], ['Cargo.lock'], ['tests/config/testing-contract.toml'],
                      ['future-platform/ui'], ['tools/ci_plan.py']]:
            result = select(*paths)
            self.assertTrue(all(result[k] for k in ('ios', 'android', 'bridge', 'mac', 'windows', 'linux')))
        self.assertIsNone(ci_plan.changed_files('0'*40, 'a'*40, False))
        self.assertIsNone(ci_plan.changed_files('--bad-ref', 'b'*40, True))

    def test_unavailable_history_expands_but_identical_trees_do_not_repeat_the_matrix(self):
        missing = ci_plan.plan('push', 'qubits', None)
        same = ci_plan.plan('push', 'qubits', [])
        for key in ('mac', 'windows', 'linux', 'bridge', 'ios', 'android', 'packages', 'linux_packages'):
            self.assertTrue(missing[key], key)
            self.assertFalse(same[key], key)
        self.assertTrue(select(event='push', full=True)['packages'])

    def test_native_package_checks_stay_on_their_os(self):
        win = select('tools/release/windows_signing_policy.py')
        self.assertTrue(win['windows'] and win['packages'])
        self.assertFalse(win['linux'] or win['mac'] or win['mobile'])
        mac = select('tools/release/package-macos.py')
        self.assertFalse(mac['cross'] or mac['mobile'])
        self.assertTrue(mac['mac'])
        for path in ('tests/smoke/installation/linux/smoke_linux_packages.py',
                     '.github/workflows/desktop-linux-build.yml',
                     '.github/actions/linux-packaging/action.yml'):
            linux = select(path)
            self.assertTrue(linux['linux_packages'] and linux['linux'], path)
            self.assertFalse(linux['mac'] or linux['windows'] or linux['mobile'], path)

    def test_installer_regressions_exercise_the_matching_package(self):
        for path in ('shared/rust/platform/src/platform/updates/installer/windows.rs',
                     'tests/regression/release/native/po_platform/updates/installer/windows.rs',
                     'tests/regression/release/integration/po_platform/updates/installer/windows.rs'):
            self.assertEqual(ci_plan.classify(path), {'windows', 'windows-package'})
        self.assertEqual(ci_plan.classify('shared/rust/platform/src/platform/updates/installer/linux.rs'),
                         {'linux', 'linux-package'})
        shared = select('shared/rust/platform/src/platform/updates/installer/mod.rs')
        self.assertTrue(shared['linux_packages'] and shared['packages'] and shared['mac'])

    def test_targeted_push_and_full_candidate_have_different_receipts(self):
        push = select('desktop/app/src/main.rs', event='push')
        self.assertFalse(push['receipt'])
        self.assertEqual(push['sections'], ['quick'])
        self.assertEqual(push['pr_packages'], ['po-app'])
        shared = select('Cargo.lock', event='push')
        self.assertTrue(shared['receipt'])
        self.assertEqual(shared['sections'], ['native', 'workspace'])
        for kwargs in [dict(full=True), dict(branch='main'), dict(branch='release/v1')]:
            full = select('mobile/ios/Page.swift', event='push', **kwargs)
            self.assertTrue(full['full'] and full['receipt'] and full['windows'] and full['packages'])
            self.assertTrue(full['linux'] and full['server'])
            self.assertFalse(any(full[k] for k in ('linux_packages', 'mobile', 'ios',
                                                    'android', 'bridge', 'diagnostics')))
            self.assertEqual(full['sections'], ['native', 'workspace', 'release'])
        pr = select('README.md', branch='main', full=True)
        self.assertFalse(pr['full'] or pr['receipt'])

    def test_prior_evidence_only_applies_to_the_same_main_promotion(self):
        candidate = dict(branch='main', event='push')
        prior = select('client/x', reuse='regression', **candidate)
        self.assertEqual(prior['sections'], ['release'])
        self.assertTrue(prior['windows'] and prior['packages'] and prior['receipt'])
        full = select('client/x', reuse='full', **candidate)
        self.assertFalse(full['mac'] or full['cross'])
        self.assertTrue(full['receipt'])
        for event, branch in [('push', 'qubits'), ('pull_request', 'main'), ('workflow_dispatch', 'main')]:
            with self.assertRaises(ValueError):
                select('client/x', reuse='full', branch=branch, event=event)

    def test_candidate_covers_the_whole_release_and_promotion_runs_no_second_matrix(self):
        files = ['client/src/lib.rs', 'tools/release/identity.py', 'mobile/ios/App.swift']
        candidate = select(*files, event='push', full=True, release_base='b' * 40)
        self.assertTrue(all(candidate[k] for k in ('linux', 'linux_packages', 'windows', 'packages',
                                                  'mac', 'mobile', 'server', 'receipt', 'full')))
        self.assertEqual(candidate['release_base'], 'b' * 40)
        results = {name: {'result': 'skipped'} for name in ('server', 'mobile', 'macos', 'cross-platform', 'receipt', 'diagnostics')}
        results['fast-gate'] = {'result': 'success'}
        for event, reuse in [('pull_request', 'promotion'), ('push', 'full')]:
            result = select(*files, event=event, branch='main', reuse=reuse)
            self.assertTrue(result['desktop'])
            self.assertFalse(any(result[k] for k in ('windows', 'linux', 'mac', 'packages', 'linux_packages', 'mobile', 'server')))
            results['receipt']['result'] = 'success' if event == 'push' else 'skipped'
            ci_plan.validate_jobs(result, results)
            with self.assertRaises(ValueError):
                ci_plan.validate_jobs(candidate, results)
        with self.assertRaises(ValueError):
            select(*files, event='pull_request', reuse='promotion', packages=True)
        with self.assertRaises(ValueError):
            select(*files, event='push', reuse='promotion')

    def test_specialist_work_is_independent(self):
        self.assertFalse(select('tests/performance/editor/bench/po_file_bench/test.rs')['desktop'])
        nightly = select('README.md', event='schedule', branch='main')
        self.assertTrue(nightly['linux_packages'] and nightly['packages'] and nightly['ios'])
        self.assertFalse(nightly['full'])
        self.assertIn('release', nightly['sections'])
        self.assertTrue(nightly['mobile'] and nightly['server'] and nightly['diagnostics'])
        self.assertEqual(nightly['installer'], 'light')

    def test_build_accepts_only_the_planned_skips(self):
        result = select('mobile/ios/Chat.swift')
        jobs = {name: {'result': outcome} for name, outcome in
                [('fast-gate', 'success'), ('macos', 'skipped'), ('cross-platform', 'skipped'),
                 ('receipt', 'skipped'), ('server', 'skipped'), ('mobile', 'success'),
                 ('diagnostics', 'skipped')]}
        ci_plan.validate_jobs(result, jobs)
        for name in jobs:
            for state in ('failure', 'cancelled', 'skipped' if jobs[name]['result'] == 'success' else 'success'):
                with self.assertRaises(ValueError):
                    ci_plan.validate_jobs(result, {**jobs, name: {'result': state}})
        with self.assertRaises(ValueError):
            ci_plan.validate_jobs(select('Cargo.lock', event='push', full=True), jobs)
        release = select('Cargo.lock', event='push', full=True)
        selected = {k: {'result': 'success'} for k in jobs}
        selected['diagnostics'] = {'result': 'skipped'}
        ci_plan.validate_jobs(release, selected)
        for name in ('receipt', 'macos', 'cross-platform', 'server', 'mobile', 'diagnostics'):
            wrong = 'success' if name == 'diagnostics' else 'skipped'
            with self.assertRaises(ValueError):
                ci_plan.validate_jobs(release, {**selected, name: {'result': wrong}})

    def test_server_is_required_on_affected_pr_and_has_one_owner_on_push(self):
        for path in ('server/app/src/lib.rs', 'client/src/lib.rs',
                     'tests/regression/screen/unit/puppyone_stream/quality.rs',
                     'tools/test-server.py', 'server/modules/screen/stream/Cargo.lock',
                     'tests/regression/server/integration/puppyone_server/bridge.rs',
                     'shared/rust/platform/src/platform/updates/installer/windows.rs',
                     'tests/regression/release/integration/po_platform/updates/installer/linux.rs',
                     'vendor/gpui/src/lib.rs', '.github/workflows/server-tests.yml', 'Cargo.lock'):
            self.assertTrue(select(path)['server'], path)
            self.assertFalse(select(path, event='push')['server'], path)
        self.assertFalse(select('desktop/app/src/lib.rs')['server'])
        server = select('tests/regression/server/integration/puppyone_server/bridge.rs')
        expected = {'fast-gate': 'success', 'server': 'success', 'mobile': 'skipped',
                    'macos': 'skipped', 'cross-platform': 'skipped', 'receipt': 'skipped',
                    'diagnostics': 'skipped'}
        jobs = {k: {'result': v} for k, v in expected.items()}
        ci_plan.validate_jobs(server, jobs)
        for result in ('skipped', 'failure', 'cancelled'):
            with self.assertRaisesRegex(ValueError, 'server'):
                ci_plan.validate_jobs(server, {**jobs, 'server': {'result': result}})

    def test_quick_selection_cannot_add_arguments(self):
        self.assertIn('--workspace', ci_quick.command('FULL', []))
        self.assertIn('po-ui', ci_quick.command('NAMED', ['po-ui']))
        self.assertEqual(select('mobile/ios/Page.swift')['quick_scope'], 'NONE')
        self.assertEqual(select('desktop/app/src/main.rs')['quick_scope'], 'NAMED')
        self.assertEqual(select('Cargo.lock')['quick_scope'], 'FULL')
        for scope, packages in [('NONE', []), ('NAMED', []), ('FULL', ['po-ui']), ('', [])]:
            with self.assertRaises(ValueError):
                ci_quick.command(scope, packages)
        for invalid in (['--help'], ['po-app; ls'], 'po-ui'):
            with self.assertRaises(ValueError):
                ci_quick.command('NAMED', invalid)

    def test_native_swift_and_kotlin_tests_reach_the_right_runner(self):
        for suffix, os_name in [('swift', 'ios'), ('kt', 'android')]:
            paths = list((ci_plan.ROOT / 'tests').rglob(f'*.{suffix}'))
            self.assertTrue(paths)
            for path in paths:
                relative = path.relative_to(ci_plan.ROOT).as_posix()
                expected = 'mac' if '/native/macos/' in relative else os_name
                self.assertEqual(ci_plan.classify(relative), {expected}, relative)

    def test_android_shares_one_bridge_build_with_the_emulator(self):
        workflow = (ci_plan.ROOT / '.github/workflows/mobile-android.yml').read_text()
        self.assertEqual(workflow.count('          mobile/tools/build_bridge_android.sh'), 1)
        for step in ('x86_64-linux-android', 'assembleDebugAndroidTest', 'testDebugUnitTest',
                     'connectedDebugAndroidTest', 'check_mobile_results.py android-ui'):
            self.assertIn(step, workflow)

    def test_diagnostics_only_run_on_nightly_or_manual_snapshots(self):
        workflows = ci_plan.ROOT / '.github/workflows'
        desktop = (workflows / 'rust-tests.yml').read_text()
        diagnostics = (workflows / 'rust-editor-gates.yml').read_text()
        self.assertIn('uses: ./.github/workflows/rust-editor-gates.yml', desktop)
        self.assertIn('workflow_call:', diagnostics)
        self.assertFalse(select('desktop/app/src/main.rs')['diagnostics'])
        self.assertFalse(select('README.md', event='push', full=True)['diagnostics'])
        self.assertTrue(select('README.md', event='schedule')['diagnostics'])
        self.assertNotIn('schedule:', diagnostics)
        self.assertIn('schedule:', desktop)
        self.assertIn('git/ref/heads/qubits', desktop)
        self.assertIn('nightly-pin', desktop)
        self.assertIn('workflow_dispatch:', diagnostics)
        self.assertIn('tools/bench-editor.py --check', diagnostics)
        self.assertIn('PUPPYONE_PIPELINE_FUZZ_ITERATIONS', diagnostics)
        self.assertNotIn('pull_request:', diagnostics)
        for name in ('desktop-stable-release.yml', 'desktop-internal-build.yml'):
            workflow = (workflows / name).read_text()
            for entry in ('validate_candidate(receipt,', 'tests/smoke/installation/windows/check_install.py',
                          'tests/smoke/installation/macos/check_archives.py'):
                self.assertIn(entry, workflow)
