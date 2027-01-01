"""Exercise dev app refresh without a signing identity or live permissions."""
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


@unittest.skipUnless(sys.platform == "darwin", "macOS bundle replacement")
class DevSigningTest(unittest.TestCase):
    def setUp(self):
        script = Path(__file__).resolve().parents[4] / 'tools/sign-macos-dev.py'
        spec = importlib.util.spec_from_file_location('macos_sign', script)
        self.signer = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.signer)
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.dev = self.root / 'target/debug'
        self.app = self.dev / 'PuppyOne Rust Dev [Qubits].app'
        self.contents = self.app / 'Contents'
        self.mac = self.contents / 'MacOS'
        self.resources = self.contents / 'Resources'
        self.mac.mkdir(parents=True)
        self.resources.mkdir()
        self.exe = 'puppy-one-rust'
        self.info = self.contents / 'Info.plist'
        self.info.write_bytes(plistlib.dumps({
            'CFBundleIdentifier': 'local.puppyone.gpui.puppyone-rust-dev--qubits',
            'CFBundleName': self.app.stem,
            'CFBundleExecutable': self.exe,
            'LSEnvironment': {'PUPPYONE_RUST_DATA_DIR': '/dev/test-profile'},
        }))
        for name in (self.exe, 'puppyone', 'desktop-cloud.json'):
            (self.dev / name).write_text('cargo')
        os.link(self.dev / self.exe, self.mac / self.exe)
        (self.mac / 'puppyone').symlink_to(self.dev / 'puppyone')
        (self.resources / 'desktop-cloud.json').symlink_to(self.dev / 'desktop-cloud.json')
        (self.resources / 'native-ui-sdk.tar.gz').write_bytes(b'preserve-sdk')
        self.dev_icon = self.root / 'puppy-app-image-gpui-dev.png'
        self.dev_icon.write_bytes(b'dev icon')

    def refresh(self, failure=None):
        def build_icon(channel, staged):
            self.assertEqual(channel, 'dev')
            (staged / 'Contents/Resources/icon.icns').write_bytes(self.dev_icon.read_bytes())

        def run(args, check):
            self.assertTrue(check)
            if '--sign' in args:
                self.assertIn('Apple Development', args)
                self.assertNotIn('-', args)
                if failure == 'sign':
                    raise subprocess.CalledProcessError(1, args)
            if '--verify' in args and args[-1] == self.app and failure == 'installed':
                raise subprocess.CalledProcessError(1, args)

        with patch.object(self.signer, 'signed_requirement', return_value='previous'), \
             patch.object(self.signer.icon, 'source_for', return_value=self.dev_icon), \
             patch.object(self.signer.icon, 'build_for', side_effect=build_icon), \
             patch.object(subprocess, 'check_output', side_effect=[
                 json.dumps(dict(channel='dev', runtime='gpui', version='1')).encode(), 'commit']), \
             patch.object(subprocess, 'run', side_effect=run) as calls:
            self.signer.refresh(self.root, self.dev, self.app, True)
            for call in calls.call_args_list:
                if '--verify' in call.args[0]:
                    self.assertIn('=previous', call.args[0])
            return len(calls.call_args_list)

    def test_preserves_resources_detaches_links_and_only_refreshes_changed_outputs(self):
        self.assertEqual(self.refresh(), 4)
        info = plistlib.loads(self.info.read_bytes())
        self.assertEqual(info['LSEnvironment']['PUPPYONE_RUST_DATA_DIR'], '/dev/test-profile')
        self.assertEqual((self.resources / 'native-ui-sdk.tar.gz').read_bytes(), b'preserve-sdk')
        for destination in (self.mac / self.exe, self.mac / 'puppyone',
                            self.resources / 'desktop-cloud.json'):
            self.assertFalse(destination.samefile(self.dev / destination.name))
        self.assertEqual(self.refresh(), 1)
        (self.dev / self.exe).write_text('new binary')
        self.assertEqual(self.refresh(), 4)
        self.assertEqual((self.mac / self.exe).read_text(), 'new binary')

    def test_refreshes_dev_icon_without_writing_through_an_old_link(self):
        original = self.root / 'old.icns'
        original.write_bytes(b'original')
        icon = self.resources / 'icon.icns'
        icon.symlink_to(original)
        self.assertEqual(self.refresh(), 4)
        self.assertEqual(plistlib.loads(self.info.read_bytes())['CFBundleIconFile'], icon.name)
        self.assertEqual(original.read_bytes(), b'original')
        self.assertEqual(icon.read_bytes(), b'dev icon')
        self.dev_icon.write_bytes(b'new dev icon')
        self.assertEqual(self.refresh(), 4)
        self.assertEqual(icon.read_bytes(), b'new dev icon')

    def test_signing_or_postinstall_failure_preserves_original(self):
        before = self.info.read_bytes()
        for failure in ('sign', 'installed'):
            with self.assertRaises(subprocess.CalledProcessError):
                self.refresh(failure)
            self.assertEqual(self.info.read_bytes(), before)
            self.assertTrue((self.mac / self.exe).samefile(self.dev / self.exe))
            self.assertTrue((self.mac / 'puppyone').is_symlink())


if __name__ == '__main__':
    unittest.main()
