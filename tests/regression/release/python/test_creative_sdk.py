import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import creative_sdk as sdk


class CreativeSdkTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.out = Path(temp.name)
        self.app = self.out / 'Resources'
        self.app.mkdir()
        self.sidecar = self.out / 'creative-sdk'
        self.data = b'abcdefghijklmno12'
        (self.app / sdk.ARCHIVE).write_bytes(self.data)
        (self.app / sdk.CHECKSUM).write_text(hashlib.sha256(self.data).hexdigest())
        (self.app / 'native-ui-rustc.txt').write_text('rustc test')

    def split(self):
        with patch.object(sdk, 'PART_BYTES', 8):
            sdk.detach(self.app, self.out)

    def test_sidecar_preserves_signed_bytes_and_leaves_only_pins(self):
        self.split()
        self.assertFalse((self.app / sdk.ARCHIVE).exists())
        self.assertEqual((self.app / sdk.PARTS).read_bytes(), (self.sidecar / sdk.PARTS).read_bytes())
        self.assertTrue((self.app / 'native-ui-rustc.txt').is_file())
        files = sdk.verify(self.sidecar)
        self.assertEqual(len(files), 3)
        self.assertEqual(b''.join(p.read_bytes() for p in files.values()), self.data)
        list(files.values())[1].write_bytes(b'corrupt!')
        with self.assertRaisesRegex(ValueError, 'Mismatched SDK part'):
            sdk.verify(self.sidecar)

    def test_bad_input_keeps_original_and_does_not_publish(self):
        (self.app / sdk.CHECKSUM).write_text('0' * 64)
        with self.assertRaisesRegex(ValueError, 'Mismatched'):
            self.split()
        self.assertTrue((self.app / sdk.ARCHIVE).exists())
        self.assertFalse(self.sidecar.exists())

    def test_channel_isolation_and_readback(self):
        self.split()
        for channel, (bucket, prefix) in sdk.CHANNELS.items():
            uploads = {}
            def run(cmd, **kwargs):
                if cmd[0] == 'curl':
                    self.assertEqual(channel, 'stable')
                    self.assertTrue(cmd[-1].startswith('https://downloads.puppyone.ai/' + prefix + '/'))
                    shutil.copyfile(uploads[cmd[-1].split('/')[-1]], cmd[cmd.index('--output') + 1])
                elif cmd[3].startswith('s3://'):
                    self.assertEqual(channel, 'internal')
                    shutil.copyfile(uploads[cmd[3].split('/')[-1]], cmd[4])
                else:
                    self.assertTrue(cmd[4].startswith(f's3://{bucket}/{prefix}/'))
                    uploads[cmd[4].split('/')[-1]] = Path(cmd[3])
                return subprocess.CompletedProcess(cmd, 0)
            with patch.dict(os.environ, R2_BUCKET=bucket, CLOUDFLARE_ACCOUNT_ID='a' * 32), \
                    patch.object(sdk.subprocess, 'run', run):
                sdk.publish(self.sidecar, channel)
                self.assertEqual(len(uploads), 3)
                with self.assertRaises(ValueError):
                    sdk.publish(self.sidecar, 'internal' if channel == 'stable' else 'stable')
