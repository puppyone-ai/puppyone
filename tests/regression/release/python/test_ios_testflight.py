"""Test release routing, archive contents and Apple upload without credentials."""
import json
import os
from pathlib import Path
import plistlib
import tempfile
import unittest
from unittest.mock import patch

import ios_testflight as ios


class TestFlightTest(unittest.TestCase):
    def setUp(self):
        self.env = {
            'GITHUB_REPOSITORY': 'puppyone-ai/puppyone', 'GITHUB_EVENT_NAME': 'workflow_dispatch',
            'GITHUB_REF': 'refs/heads/qubits', 'GITHUB_RUN_NUMBER': '75', 'GITHUB_RUN_ATTEMPT': '1',
            'IOS_INTERNAL_TAG': 'v0.7.2-internal.75', 'IOS_TESTFLIGHT_ENABLED': 'true',
        }

    def test_version_and_retry_sequence(self):
        version = ios.base_version()
        self.assertEqual(version, json.loads((ios.ROOT / 'package.json').read_text())['version'])
        self.assertEqual(ios.build_number('0.7.2', 'internal', self.env), '75.0.1')
        self.env['GITHUB_RUN_ATTEMPT'] = '2'
        self.assertEqual(ios.build_number('0.7.2', 'internal', self.env), '75.0.2')
        self.env.update(GITHUB_REF='refs/tags/v0.7.2', GITHUB_RUN_NUMBER='12')
        self.assertEqual(ios.build_number('0.7.2', 'stable', self.env), '75.1.2')

    def test_rejects_unrelated_or_malformed_releases(self):
        cases = [
            ('stable', {}), ('stable', {'GITHUB_REF': 'refs/tags/v0.7.3'}),
            ('internal', {'GITHUB_REF': 'refs/heads/work'}),
            ('internal', {'GITHUB_RUN_NUMBER': '76'}),
            ('internal', {'GITHUB_RUN_ATTEMPT': '0'}),
            ('internal', {'IOS_INTERNAL_TAG': 'v0.7.1-internal.75'}),
            ('internal', {'IOS_INTERNAL_TAG': 'v0.7.2-internal.75-extra'}),
            ('preview', {}),
        ]
        for channel, changes in cases:
            with self.subTest(channel=channel, changes=changes), self.assertRaises(ValueError):
                ios.build_number('0.7.2', channel, {**self.env, **changes})

    def test_upload_requires_protected_credentials_and_explicit_enablement(self):
        for changes in ({}, {'GITHUB_EVENT_NAME': 'push'}, {'GITHUB_REPOSITORY': 'fork/puppyone'},
                        {'IOS_TESTFLIGHT_ENABLED': 'false'}):
            with patch.dict(os.environ, {**self.env, **changes}, clear=True), \
                    patch.object(ios.subprocess, 'run') as command, self.assertRaises(ValueError):
                ios.upload(Path('.'), '0.7.2', 'internal')
            command.assert_not_called()

    def test_archive_requires_matching_device_app_widget_cloud_and_privacy(self):
        with tempfile.TemporaryDirectory() as folder:
            archive = Path(folder)
            app = archive / 'Products/Applications/PuppyOne.app'
            widget = app / 'PlugIns/PuppyOneWidgets.appex'
            widget.mkdir(parents=True)
            for target, suffix in [(app, ''), (widget, '.widgets')]:
                info = {'CFBundleIdentifier': 'ai.puppyone.mobile' + suffix,
                        'CFBundleShortVersionString': '0.7.2', 'CFBundleVersion': '75.0.1',
                        'CFBundleSupportedPlatforms': ['iPhoneOS']}
                (target / 'Info.plist').write_bytes(plistlib.dumps(info))
            (app / 'desktop-cloud.json').write_text(json.dumps({
                'schemaVersion': 1, 'apiBase': 'https://qubits-api.puppyone.ai/api/v1',
                'webOrigin': 'https://qubits-try.puppyone.ai'}))
            (app / 'PrivacyInfo.xcprivacy').write_bytes(
                (ios.IOS / 'PuppyOne/Resources/PrivacyInfo.xcprivacy').read_bytes())
            ios.verify_archive(archive, '0.7.2', '75.0.1', 'internal')
            with self.assertRaisesRegex(ValueError, 'cloud endpoints'):
                ios.verify_archive(archive, '0.7.2', '75.0.1', 'stable')
            for key, value in [('CFBundleVersion', '1'), ('CFBundleShortVersionString', '1.0'),
                               ('CFBundleSupportedPlatforms', ['iPhoneSimulator'])]:
                (widget / 'Info.plist').write_bytes(plistlib.dumps({**info, key: value}))
                with self.assertRaisesRegex(ValueError, key):
                    ios.verify_archive(archive, '0.7.2', '75.0.1', 'internal')
            (widget / 'Info.plist').write_bytes(plistlib.dumps(info))
            manifest = app / 'PrivacyInfo.xcprivacy'
            manifest.write_bytes(manifest.read_bytes().replace(b'C617.1', b''))
            with self.assertRaisesRegex(ValueError, 'FileTimestamp'):
                ios.verify_archive(archive, '0.7.2', '75.0.1', 'internal')

    def test_unsigned_archive_never_exports(self):
        with patch.object(ios.subprocess, 'run') as run, patch.object(ios, 'verify_archive') as verify:
            ios.build_archive(Path('output'), '0.7.2', '1.0.1', 'internal')
        verify.assert_called_once()
        self.assertEqual(run.call_count, 2)
        args = run.call_args.args[0]
        self.assertIn('CODE_SIGNING_ALLOWED=NO', args)
        self.assertIn('generic/platform=iOS', args)
        self.assertNotIn('-allowProvisioningUpdates', args)
        self.assertNotIn('-exportArchive', args)

    def test_upload_preserves_version_and_restricts_staging_to_internal_testers(self):
        for channel in ('internal', 'stable'):
            ref = 'refs/heads/qubits' if channel == 'internal' else 'refs/tags/v0.7.2'
            env = dict(self.env, GITHUB_REF=ref, APPLE_TEAM_ID='TEAM', APPLE_API_ISSUER='issuer',
                       APPLE_API_KEY_ID='KEYID', APPLE_API_KEY_BASE64='dGVzdA==')
            def check_export(args, **kwargs):
                self.assertEqual(args[:2], ['xcodebuild', '-exportArchive'])
                self.assertNotIn('APPLE_API_KEY_BASE64', os.environ)
                key = Path(args[args.index('-authenticationKeyPath') + 1])
                self.assertEqual(key.read_bytes(), b'test')
                options = plistlib.loads(Path(args[args.index('-exportOptionsPlist') + 1]).read_bytes())
                self.assertEqual(options['method'], 'app-store-connect')
                self.assertEqual(options['destination'], 'upload')
                self.assertFalse(options['manageAppVersionAndBuildNumber'])
                self.assertEqual(options['testFlightInternalTestingOnly'], channel == 'internal')

            with patch.dict(os.environ, env, clear=True), patch.object(ios, 'build_archive', return_value=Path('a')), \
                    patch.object(ios.subprocess, 'run', side_effect=check_export) as run:
                ios.upload(Path('output'), '0.7.2', channel)
                args = run.call_args.args[0]
                self.assertFalse(Path(args[args.index('-authenticationKeyPath') + 1]).exists())

    def test_release_callers_depend_on_actual_publication(self):
        workflows = ios.ROOT / '.github/workflows'
        for name, dependency, channel in [('internal-build', '[build, promotion-ready]', 'internal'),
                                          ('stable-release', 'publish', 'stable')]:
            job = (workflows / f'desktop-{name}.yml').read_text().split('\n  testflight:\n')[1]
            self.assertIn(f'needs: {dependency}', job)
            self.assertIn("vars.IOS_TESTFLIGHT_ENABLED == 'true'", job)
            self.assertIn(f'channel: {channel}', job)
            self.assertIn('uses: ./.github/workflows/ios-testflight.yml', job)
            self.assertNotIn('secrets: inherit', job)
        workflow = (workflows / 'ios-testflight.yml').read_text()
        self.assertIn('environment: ios-testflight', workflow)
        self.assertIn('build_bridge_ios.sh --device-only --release', workflow)
        self.assertIn('workflow_dispatch:\n  workflow_call:', workflow)
        self.assertNotIn('contents: write', workflow)
