"""Stable packaging must sign the executables inside the native SDK."""
import hashlib
import io
import json
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import native_ui
import sign


class SDKSigning(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.archive = self.root / native_ui.ARCHIVE
        self.checksum = self.root / 'native-ui-sdk.sha256'
        self.entries = ['libpuppyone_desktop.dylib', 'libderive.dylib', 'data.rmeta',
                        'libabc.rlib', 'externs.txt', 'rustc.txt']

    def bundle(self, names):
        with tarfile.open(self.archive, 'w:gz') as archive:
            for name in names:
                file = tarfile.TarInfo(name)
                file.size = 4
                archive.addfile(file, io.BytesIO(b'data'))
        self.checksum.write_text(hashlib.sha256(self.archive.read_bytes()).hexdigest())

    def test_staged_libraries_are_signed_before_the_final_digest(self):
        self.bundle(self.entries)
        seen = []

        def seal(path):
            seen.append(path.name)
            path.write_bytes(path.read_bytes() + b' signed')

        native_ui.sign_macos_sdk(self.root, seal)
        self.assertEqual(seen, self.entries[:2])
        with tarfile.open(self.archive) as archive:
            self.assertEqual(archive.getnames(), self.entries)
            for entry in self.entries:
                self.assertEqual(archive.extractfile(entry).read(),
                                 b'data signed' if entry.endswith('.dylib') else b'data')
        self.assertEqual(self.checksum.read_text(), hashlib.sha256(self.archive.read_bytes()).hexdigest())

    def test_bad_payload_or_failed_signature_never_replaces_the_sdk(self):
        self.bundle(self.entries)
        original = self.archive.read_bytes()
        with self.assertRaisesRegex(RuntimeError, 'failed'):
            def fail(_):
                raise RuntimeError('failed')
            native_ui.sign_macos_sdk(self.root, fail)
        self.assertEqual(self.archive.read_bytes(), original)
        self.checksum.write_text('0' * 64)
        with self.assertRaises(ValueError):
            native_ui.sign_macos_sdk(self.root, fail)
        for bad in (['../escape.dylib'], self.entries + ['libderive.dylib'], self.entries[1:]):
            self.bundle(bad)
            with self.assertRaises(ValueError):
                native_ui.sign_macos_sdk(self.root, lambda _: None)

    def test_timestamped_runtime_and_strict_verification(self):
        with patch.object(sign, '_run') as run:
            sign.sign(self.root / 'lib.dylib', 'Developer ID Application: Test', '/tmp/test.keychain')
        args, verify = [c.args[0] for c in run.call_args_list]
        self.assertIn('--timestamp', args)
        self.assertIn('runtime', args)
        self.assertIn('--keychain', args)
        self.assertIn('--verify', verify)
        self.assertIn('--strict', verify)

    def test_invalid_submission_reports_issues_and_never_staples(self):
        submission = '11111111-2222-3333-4444-555555555555'
        details = {'issues': [{'severity': 'error', 'path': 'kit/lib.dylib', 'message': 'Invalid signature'}],
                   'ticketContents': 'irrelevant'}
        with patch.object(sign, '_run', return_value=f'  id: {submission}\n  status: Invalid') as run, \
             patch.object(sign.subprocess, 'run', return_value=subprocess.CompletedProcess([], 0, json.dumps(details))) as log:
            with self.assertRaises(SystemExit) as failure:
                sign.notarize(self.root / 'app.dmg', 'notarytool keychain profile', {'APPLE_KEYCHAIN_PROFILE': 'test-profile'})
        self.assertEqual(log.call_args.args[0][:4], ['xcrun', 'notarytool', 'log', submission])
        self.assertEqual(run.call_count, 1)
        self.assertIn('kit/lib.dylib', str(failure.exception))
        self.assertNotIn('test-profile', str(failure.exception))
        self.assertNotIn('irrelevant', str(failure.exception))
