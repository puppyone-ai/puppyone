import importlib.util
from pathlib import Path
import plistlib
import subprocess
import unittest
from unittest.mock import Mock, call, patch

from test_runner import ROOT


spec = importlib.util.spec_from_file_location('case_volume', ROOT / 'tools/verify-filesystem-case-sensitivity.py')
volume = importlib.util.module_from_spec(spec)
spec.loader.exec_module(volume)


class CaseVolume(unittest.TestCase):
    image = Path('/tmp/this-fixture/case.dmg')
    mount = image.parent / 'volume'

    def test_resolves_only_the_current_fixture(self):
        images = [{'image-path': path, 'system-entities': [{'dev-entry': device}]}
                  for path, device in [('/tmp/another/case.dmg', '/dev/disk4'),
                                       (str(self.image.resolve()), '/dev/disk5')]]
        with patch.object(volume.subprocess, 'check_output', return_value=plistlib.dumps({'images': images})):
            self.assertEqual(volume.image_device(self.image), '/dev/disk5')
            self.assertIsNone(volume.image_device(Path('/tmp/unknown/case.dmg')))

    @patch.object(volume.time, 'sleep')
    def test_busy_eject_may_already_have_released_the_image(self, sleep):
        command = Mock(side_effect=subprocess.CalledProcessError(16, 'detach'))
        with patch.object(volume, 'image_device', side_effect=['/dev/disk5', None]):
            volume.detach(self.image, self.mount, command)
        command.assert_called_once_with(['/usr/bin/hdiutil', 'detach', '/dev/disk5'])
        sleep.assert_not_called()

    @patch.object(volume.time, 'sleep')
    def test_still_attached_image_must_fail_after_retries(self, sleep):
        command = Mock(side_effect=subprocess.CalledProcessError(16, 'detach'))
        with patch.object(volume, 'image_device', return_value='/dev/disk5'):
            with self.assertRaises(subprocess.CalledProcessError):
                volume.detach(self.image, self.mount, command)
        self.assertEqual(command.call_count, 6)
        self.assertEqual(command.call_args, call(['/usr/bin/hdiutil', 'detach', '-force', '/dev/disk5']))

    def test_do_not_detach_or_remove_a_different_mount(self):
        command = Mock()
        with patch.object(volume, 'image_device', return_value=None), patch.object(volume.os.path, 'ismount', return_value=True):
            with self.assertRaises(RuntimeError):
                volume.detach(self.image, self.mount, command)
        command.assert_not_called()
