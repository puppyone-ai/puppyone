from pathlib import Path
import tempfile
import unittest

from check_mobile_results import (
    ANDROID_DEVICE, ANDROID_UNIT, IOS_SWIFT_TESTING, IOS_XCTEST, check_android, check_ios,
)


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

    def test_missing_or_skipped_mobile_boundary_suites_fail_discovery(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = Path(tmp) / 'tests.xml'
            for suites, missing in ((ANDROID_UNIT, 'LiveChatsTest'), (ANDROID_DEVICE, 'DirectoryBridgeTest')):
                passing = ''.join(f'<testcase classname="app.{name}"/>' for name in suites - {missing})
                result.write_text(f'<testsuite>{passing}<testcase classname="app.{missing}"><skipped/></testcase></testsuite>')
                with self.assertRaisesRegex(ValueError, missing):
                    check_android(Path(tmp), suites)

    def test_ios_requires_real_test_output_in_addition_to_compilation(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = Path(tmp) / 'tests.log'
            result.write_text('SwiftCompile SmokeTests.swift\n** TEST SUCCEEDED **')
            with self.assertRaises(ValueError):
                check_ios(result)
            result.write_text(''.join(f"Test Case '-[PuppyOne.{suite} testExample]' passed (0.2 seconds).\n"
                                      for suite in IOS_XCTEST))
            with self.assertRaisesRegex(ValueError, 'ComputerPageAndChatTests'):
                check_ios(result)
            xctest = result.read_text()
            suites = ''.join(f'Suite {name} passed after 0.1 seconds.\n' for name in IOS_SWIFT_TESTING)
            result.write_text(xctest + suites.replace('Suite MobileSessionContractTests passed',
                                                     'Suite MobileSessionContractTests started'))
            with self.assertRaisesRegex(ValueError, 'MobileSessionContractTests'):
                check_ios(result)
            result.write_text(xctest + suites)
            check_ios(result)
