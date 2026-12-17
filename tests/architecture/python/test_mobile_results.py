from pathlib import Path
import tempfile
import unittest

from check_mobile_results import check_android, check_ios


class Discovery(unittest.TestCase):
    def test_android_ignores_skips_and_requires_each_class(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = Path(tmp) / 'device.xml'
            result.write_text('<testsuite><testcase classname="org.SmokeUiTest"><skipped/></testcase></testsuite>')
            with self.assertRaises(ValueError):
                check_android(Path(tmp), {'SmokeUiTest'})
            result.write_text('<testsuite><testcase classname="org.SmokeUiTest"/></testsuite>')
            check_android(Path(tmp), {'SmokeUiTest'})
            with self.assertRaises(ValueError):
                check_android(Path(tmp), {'SmokeUiTest', 'StoreTest'})

    def test_ios_requires_real_test_output_in_addition_to_compilation(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = Path(tmp) / 'tests.log'
            result.write_text('SwiftCompile SmokeTests.swift\n** TEST SUCCEEDED **')
            with self.assertRaises(ValueError):
                check_ios(result)
            result.write_text(''.join(f"Test Case '-[PuppyOne.{suite} testExample]' passed (0.2 seconds).\n"
                                      for suite in ('ArchitectureTests', 'CoreSyncTests', 'RefreshPipelineTests',
                                                    'SignInTests', 'SmokeTests', 'ChatUITests',
                                                    'ComputerPageNavigationUITests')))
            with self.assertRaisesRegex(ValueError, 'ComputerPageAndChatTests'):
                check_ios(result)
            result.write_text(result.read_text() + 'Suite ComputerPageAndChatTests passed after 0.1 seconds.\n')
            check_ios(result)
