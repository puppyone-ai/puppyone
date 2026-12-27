"""Exercise the CI/CD decision boundaries without uploading or executing release code."""
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import ci_audit
import ci_components
import ci_plan
import ci_sections
import ci_stable

with patch.object(sys, 'path', [str(ci_plan.ROOT / 'tests/smoke/installation/windows'), *sys.path]):
    import product_upgrade
    import light_nsis


class Delivery(unittest.TestCase):
    def test_desktop_matrix_retains_every_required_check_and_records_only_light(self):
        path = 'desktop/app/src/features/settings/main/view.rs'
        for files in ([path], [path, 'server/app/src/lib.rs'], ['unowned'], [], None,
                      [path.replace('view', 'updater')], ['tests/regression/chat/server.rs']):
            plan = ci_plan.plan('push', 'qubits', files, full=True)
            self.assertEqual(plan['installer'], 'light')
            for key in ci_sections.MATRIX:
                with self.assertRaises(ValueError):
                    ci_sections.matrix_evidence(dict(plan, **{key: False}))
            proof = ci_sections.matrix_evidence(plan)
            self.assertEqual(ci_sections.validate_matrix(proof), proof)
            for change in (dict(schema=1), dict(installer='full'), dict(required=[]),
                           dict(required=proof['required'] + ['mobile'])):
                with self.assertRaises(ValueError):
                    ci_sections.validate_matrix(dict(proof, **change))
        for event, branch in [('push', 'main'), ('schedule', 'main'), ('pull_request', 'main'),
                              ('workflow_dispatch', 'qubits')]:
            plan = ci_plan.plan(event, branch, [path], full=True)
            self.assertEqual(plan['installer'], 'light')
            self.assertTrue(plan['server'])
            self.assertEqual(plan['diagnostics'], event in ('schedule', 'workflow_dispatch'))
            self.assertFalse(plan['quick'])
            if event == 'pull_request':
                self.assertFalse(plan['receipt'])

    def test_conditional_platform_cannot_disappear_at_promotion(self):
        proof = ci_sections.matrix_evidence(ci_plan.plan('push', 'qubits', ['README.md'], full=True))
        for files in (['shared/rust/contracts/foo.rs'], ['tools/release/targets/linux.py'], None):
            with patch('ci_plan.changed_files', return_value=files), self.assertRaises(ValueError):
                ci_sections.verify_scope(proof, 'a'*40, 'b'*40)

    def test_version_exception_rejects_any_other_manifest_change(self):
        def lock(version, **extra):
            return json.dumps(dict(version=version, packages={'': {'version': version}}, **extra))
        for after, expected in [(lock('0.6.2'), True), (lock('0.6.2', scripts={}), False),
                                ('{}', False), (lock('invalid'), False)]:
            with patch('ci_plan.subprocess.check_output', side_effect=[lock('0.6.1'), after]):
                self.assertEqual(ci_plan.version_only('package-lock.json', 'a'*40, 'b'*40), expected)

    def test_only_latest_same_repo_push_can_finish_internal(self):
        args = ('org/desktop', 'qubits', 'a'*40)
        run = dict(id=1, event='push', status='completed', conclusion='success',
                   head_sha=args[2], head_branch=args[1], head_repository={'full_name': args[0]})
        self.assertEqual(ci_components.select([run], *args), run)
        queued = dict(run, id=2, status='in_progress', conclusion=None)
        self.assertEqual(ci_components.select([run, queued], *args), queued)
        for change in [dict(event='pull_request'), dict(head_branch='main'), dict(head_sha='b'*40),
                       dict(head_repository={'full_name': 'fork/desktop'})]:
            with self.assertRaises(ValueError):
                ci_components.select([dict(run, **change)], *args)
        for result in ('cancelled', 'failure', 'skipped', 'timed_out'):
            with self.assertRaises(ValueError):
                ci_components.select([run, dict(run, id=3, conclusion=result)], *args)
        env = dict(GITHUB_REPOSITORY=args[0], GITHUB_REF_NAME=args[1], GITHUB_SHA=args[2], PINNED_PUSH='1')
        with patch.dict(os.environ, env), patch('ci_components.subprocess.check_output',
                return_value=json.dumps({'workflow_runs': [run, queued]})), self.assertRaises(ValueError):
            ci_components.pin(True)

    def test_internal_queues_behind_the_exact_push_and_never_polls(self):
        for branch, attempt, group in [('qubits', 1, 'candidate'), ('main', 1, '42'), ('qubits', 2, '42')]:
            run = dict(event='push', head_branch=branch, head_sha='a'*40, id=42, run_attempt=attempt,
                       head_commit={'message': 'release [FULL-CI]'}, head_repository={'full_name': 'org/app'},
                       status='in_progress')
            with tempfile.TemporaryDirectory() as tmp:
                output = Path(tmp) / 'pin'
                env = dict(GITHUB_REPOSITORY='org/app', GITHUB_REF_NAME=branch, GITHUB_SHA=run['head_sha'],
                           GITHUB_OUTPUT=str(output), PINNED_PUSH='42')
                with patch.dict(os.environ, env), patch('ci_components.subprocess.check_output') as api:
                    api.return_value = json.dumps({'workflow_runs': [run]})
                    ci_components.pin(False)
                    self.assertEqual(output.read_text().splitlines(), ['run=42', f'group=rust-tests-{group}'])
                    with self.assertRaisesRegex(ValueError, 'pending'):
                        ci_components.pin(True)
                    api.return_value = json.dumps({'workflow_runs': [dict(run, status='completed', conclusion='success')]})
                    ci_components.pin(True)
                    self.assertEqual(api.call_count, 3)

    def test_manual_pair_is_disabled_for_every_caller_and_mandatory_when_requested(self):
        workflow = (ci_plan.ROOT / '.github/workflows/rust-cross-platform.yml').read_text()
        condition = ("github.event_name == 'workflow_dispatch' && github.workflow == 'Rust cross-platform CI'"
                     " && inputs.signed_product_pair")
        self.assertIn('default: false', workflow.split('signed_product_pair:', 1)[1].split('permissions:', 1)[0])
        for job in ('windows-nsis-fixtures', 'windows-nsis-smoke'):
            self.assertIn('if: ' + condition, workflow.split(f'  {job}:', 1)[1].split('runs-on:', 1)[0])
        self.assertIn('FULL: ${{ ' + condition + ' }}', workflow)
        self.assertIn("'windows-nsis-fixtures': 'FULL', 'windows-nsis-smoke': 'FULL'", workflow)
        self.assertIn("'windows-light-fixtures': 'INSTALL', 'windows-light-smoke': 'INSTALL'", workflow)

    def test_native_phone_push_is_independent_of_the_frozen_bridge(self):
        for paths, apps, bridge in [(['desktop/app/src/main.rs'], (False, False), False),
                                    (['mobile/ios/Chat.swift'], (True, False), False),
                                    (['mobile/android/ui/Chat.kt'], (False, True), False),
                                    (['mobile/bridge/src/lib.rs'], (True, True), True),
                                    (None, (True, True), True)]:
            desktop = ci_plan.plan('push', 'qubits', paths, full=True)
            self.assertEqual((desktop['mobile'], desktop['bridge']), (bridge, bridge))
            self.assertFalse(desktop['ios'] or desktop['android'])
            argv = ['ci_plan.py', '--event', 'push', '--branch', 'qubits', '--full', '--phone-apps-only']
            with patch.dict(os.environ, {}, clear=True), patch.object(sys, 'argv', argv), \
                    patch('ci_plan.subprocess.check_output', return_value='a'*40), \
                    patch('ci_plan.changed_files', return_value=paths), patch('builtins.print') as emit:
                ci_plan.main()
                self.assertEqual(json.loads(emit.call_args.args[0]), dict(ios=apps[0], android=apps[1], bridge=False))

    def test_signed_product_requires_trusted_source_and_the_exact_feed(self):
        with tempfile.TemporaryDirectory() as tmp:
            bundle = Path(tmp)
            new = bundle / 'puppyone-0.6.3-x64-setup.exe'
            old = bundle / 'old.exe'
            new.write_bytes(b'product')
            security = dict(kind='authenticode', signed=True, timestamped=True, digestAlgorithm='sha256',
                            publisherNames=['CN=Publisher, C=SG'])
            def resolve(**updates):
                (bundle / 'release.json').write_text(json.dumps({'security': dict(security, **updates)}))
                return product_upgrade.signed_source(old, new, bundle, '0.6.3')
            product_upgrade.feed.write(bundle, 'stable', '0.6.3', [new], target_os='win')
            with patch.object(product_upgrade.smoke, 'run') as verify:
                self.assertEqual(resolve(), 'Publisher')
                self.assertEqual(verify.call_args.kwargs['env']['PREVIOUS'], str(old))
                verify.side_effect = RuntimeError('untrusted')
                with self.assertRaises(RuntimeError):
                    resolve()
                for change in [dict(signed=False), dict(timestamped=False), dict(publisherNames=[])]:
                    with self.assertRaises(ValueError):
                        resolve(**change)
                new.write_bytes(b'changed')
                with self.assertRaises(ValueError):
                    resolve()
                self.assertEqual(verify.call_count, 2)

    def test_stable_requires_the_published_pair_for_this_exact_candidate(self):
        args = ('org/app', 'qubits', 'a'*40, 'v0.6.3-internal.55', '42')
        run = dict(id=8, event='workflow_dispatch', run_number=55, head_sha=args[2], head_branch='qubits',
                   head_repository={'full_name': args[0]}, conclusion='success', status='completed')
        job = dict(name='Internal published · v0.6.3-internal.55 · CI 42', conclusion='success')
        def verify(r, jobs):
            with patch('ci_stable.subprocess.check_output', side_effect=[
                    json.dumps({'workflow_runs': [r]}), json.dumps({'jobs': jobs})]):
                ci_stable.require_internal(*args)
        verify(run, [job])
        for jobs in ([], [job, job], [dict(job, conclusion='skipped')], [dict(job, name=job['name']+'0')]):
            with self.assertRaises(ValueError):
                verify(run, jobs)
        for change in [dict(head_branch='main'), dict(head_sha='b'*40), dict(run_number=54),
                       dict(conclusion='failure'), dict(head_repository={'full_name': 'fork/app'})]:
            with self.assertRaises(ValueError):
                verify(dict(run, **change), [job])

    def test_component_restoration_binds_every_input_and_rejects_extras(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            files = ci_components.payload_files('sdk', True)
            (folder / 'native-ui').mkdir()
            for filename in files:
                (folder / filename).write_bytes(b'sdk')
            origin = ['repo', 'run', 'ref', 'cloud', 'platform', 'rustc', {'channel': 'internal'}]
            proof = ci_components.fingerprint(folder, files, origin)
            for i in range(len(origin)):
                changed = list(origin)
                changed[i] = 'different'
                self.assertNotEqual(ci_components.fingerprint(folder, files, changed), proof)
            (folder / files[0]).write_bytes(b'wrong')
            self.assertNotEqual(ci_components.fingerprint(folder, files, origin), proof)
            (folder / 'private.pfx').touch()
            with self.assertRaises(ValueError):
                ci_components.fingerprint(folder, files, origin)

    def test_compiler_to_packager_roundtrip_without_access_to_other_runs(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            binary = folder / 'target/package/release/puppy-one-rust'
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b'compiled')
            cli = binary.with_name('puppyone')
            cli.write_bytes(b'CLI')
            self.assertIn('release/puppyone.exe', ci_components.payload_files('app', True))
            out = folder / 'out'
            env = dict(GITHUB_SHA='a'*40, GITHUB_REF='refs/tags/v0.6.2', GITHUB_EVENT_NAME='workflow_dispatch',
                       GITHUB_RUN_NUMBER='10', COMPONENT_TIMESTAMP='2026-12-18T10:00:00.000Z',
                       GITHUB_REPOSITORY='org/app', GITHUB_RUN_ID='121', VITE_DESKTOP_CLOUD_API_URL='api',
                       VITE_DESKTOP_CLOUD_WEB_URL='web', RUNNER_TEMP=tmp, GITHUB_OUTPUT=str(out))
            with patch.dict(os.environ, env), patch.object(ci_components, 'ROOT', folder), \
                    patch.object(sys, 'platform', 'darwin'), patch('ci_components.subprocess.run') as cargo, \
                    patch('ci_components.identity.source_state', return_value=('a'*40, False)), \
                    patch('ci_components.identity.product_version', return_value='0.6.2'), \
                    patch('ci_components.subprocess.check_output', return_value='rustc'):
                ci_components.component('app', True)
                self.assertEqual(cargo.call_args.kwargs['env']['PUPPYONE_BUILD_CHANNEL'], 'stable')
                os.environ['APP_DIGEST'] = out.read_text().strip().split('=')[1]
                binary.unlink()
                cli.unlink()
                ci_components.component('app', False)
                self.assertEqual(binary.read_bytes(), b'compiled')
                for key, value in [('GITHUB_SHA', 'c'*40), ('GITHUB_RUN_ID', '122'),
                                   ('COMPONENT_TIMESTAMP', '2026-12-18T11:00:00.000Z')]:
                    with patch.dict(os.environ, {key: value}), self.assertRaises(ValueError):
                        ci_components.component('app', False)
                self.assertEqual(cli.read_bytes(), b'CLI')
                (folder / 'stable-app/release/puppyone').write_bytes(b'changed')
                with self.assertRaises(ValueError):
                    ci_components.component('app', False)
                cargo.assert_called_once()

    def test_latest_is_a_unique_public_older_version_with_an_independent_digest(self):
        name = 'puppyone-0.6.1-x64-setup.exe'
        asset = dict(name=name, state='uploaded', size=334, digest='sha256:' + 'a'*64)
        release = dict(draft=False, prerelease=False, tag_name='v0.6.1', assets=[asset])
        self.assertEqual(product_upgrade.previous(release, '0.6.2'), ('v0.6.1', name, 'a'*64))
        for change in [dict(draft=True), dict(prerelease=True), dict(tag_name='../other'),
                       dict(assets=[]), dict(assets=[asset, asset]), dict(assets=[dict(asset, digest=None)]),
                       dict(assets=[dict(asset, name='foreign.exe')]), dict(assets=[dict(asset, size=0)])]:
            with self.assertRaises(ValueError):
                product_upgrade.previous(dict(release, **change), '0.6.2')
        for version in ('0.6.1', '0.5.9', '0.6.1-internal.10'):
            with self.assertRaises(ValueError):
                product_upgrade.previous(release, version)

    def test_windows_certificate_provider_is_ready_in_each_fresh_shell(self):
        smoke = light_nsis.smoke
        with patch.object(smoke, 'run') as run:
            run.return_value.stdout = 'ABCDEF\n'
            smoke.create_ci_signing_cert(Path("user's path/ci.pfx"), 'fixture-password')
            smoke.trust_pair(Path('pair'))
            smoke.remove_ci_signing_cert('ABCDEF')
        self.assertEqual(run.call_count, 3)
        for call in run.call_args_list:
            script = call.args[0][-1]
            self.assertLess(script.index('Import-Module Microsoft.PowerShell.Security'),
                            script.index('Get-PSDrive -Name Cert'))
            self.assertLess(script.index('Get-PSDrive -Name Cert'), script.index('Cert:\\'))
            self.assertNotIn('fixture-password', script)
        self.assertEqual(run.call_args_list[0].kwargs['env']['CI_PFX_PASSWORD'], 'fixture-password')

    def test_light_fixture_uses_real_template_and_feed_without_a_cargo_build(self):
        with tempfile.TemporaryDirectory() as tmp, patch.dict(os.environ, WINDIR=tmp), \
                patch.object(light_nsis.smoke, 'create_ci_signing_cert', return_value='thumb'), \
                patch.object(light_nsis.smoke, 'remove_ci_signing_cert') as clean, \
                patch.object(light_nsis.windows, 'sign_binary') as sign:
            root = Path(tmp)
            out = root / 'out'
            (root / 'ci-signing.cer').write_bytes(b'public')
            def simulate(cmd, **kwargs):
                if cmd[0] == 'makensis':
                    self.assertIn('Call StopInstalledProcesses', cmd[-1].read_text())
                    (out / f'puppyone-{cmd[-1].stem}-x64-setup.exe').write_bytes(b'fixture')
                else:
                    self.assertEqual(cmd[0].name, 'csc.exe')
                    Path(next(p[5:] for p in cmd if str(p).startswith("/out:"))).write_bytes(b"fixture")
            with patch.object(light_nsis.subprocess, 'run', side_effect=simulate):
                light_nsis.prepare(root, out)
            self.assertEqual(sign.call_count, 4)
            self.assertIn('puppyone-0.4.91-x64-setup.exe', (out / 'stable.yml').read_text())
            clean.assert_called_once_with('thumb')

    def test_nightly_reports_failures_and_skips_without_release_authority(self):
        needs = {gate: dict(result='success') for gate in ci_audit.GATES}
        needs['fast-gate']['outputs'] = dict(snapshot='a'*40, tree='b'*40, plan='{}')
        job = dict(name='Windows', id=4, run_attempt=1, conclusion='failure', steps=[dict(name='install',
                   conclusion='failure')], started_at='2026-12-17T17:30:00Z', completed_at='2026-12-17T17:32:00Z')
        result = ci_audit.summarize(needs, [job], 'now', 'url')
        self.assertFalse(result['authorizesRelease'])
        self.assertIn('120 | install', ci_audit.markdown(result))
        self.assertEqual(ci_audit.summarize(needs, None, 'now', 'url')['status'], 'INCOMPLETE')
        for status in ('failure', 'cancelled', 'skipped'):
            needs['mobile']['result'] = status
            self.assertEqual(ci_audit.summarize(needs, [job], 'now', 'url')['status'], 'BLOCKED')
        self.assertEqual(ci_audit.summarize({}, [job], 'now', 'url')['status'], 'BLOCKED')

    def test_snapshot_reaches_every_child_checkout(self):
        for name in ('mobile-tests', 'mobile-ios', 'mobile-android', 'server-tests', 'rust-editor-gates',
                     'rust-cross-platform'):
            workflow = (ci_plan.ROOT / '.github/workflows' / (name + '.yml')).read_text()
            self.assertNotIn('  schedule:', workflow)
            self.assertEqual(workflow.count('actions/checkout@'), workflow.count('ref: ${{ inputs.snapshot || github.sha }}'), name)
        env = dict(GITHUB_SHA='a'*40, NIGHTLY_SHA='b'*40, GITHUB_EVENT_NAME='schedule',
                   GITHUB_REPOSITORY='a/b', GITHUB_RUN_ID='123')
        with patch.dict(os.environ, env), patch('ci_sections.subprocess.check_output', return_value='b'*40):
            self.assertEqual(ci_sections.context()['baseCommit'], 'b'*40)
            with patch.dict(os.environ, GITHUB_EVENT_NAME='push'), self.assertRaises(ValueError):
                ci_sections.context()
