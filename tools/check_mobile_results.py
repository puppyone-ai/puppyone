"""Reject successful mobile build steps that silently discovered no tests."""
import argparse
from pathlib import Path
import re
import xml.etree.ElementTree as ET


ANDROID_UNIT = {
    'ModelsTest', 'StoreTest', 'OrganizationSelectionTest', 'Yuv420Test',
    'ChatDirectoryTest', 'ChatProjectionTest', 'ComputerCreationTest', 'DeviceAccessTest',
    'PageReadTest', 'ServerPickerTest', 'CloudAgentsTest', 'ScreenInputTest',
    'LiveChatsTest', 'PushDeliveryTest',
}
ANDROID_DEVICE = {'SmokeUiTest', 'VideoDecoderTest', 'DirectoryBridgeTest'}
IOS_XCTEST = (
    'ArchitectureTests', 'CoreSyncTests', 'RefreshPipelineTests', 'SignInTests',
    'DeviceAccessTests', 'ChatModelPickerTests', 'PageReadTests', 'ScreenPointerTests',
    'FileSessionTests', 'FileAutosaveTests', 'OrganizationSelectionTests', 'ServerHistoryTests',
    'SmokeTests', 'ChatUITests', 'ComputerPageNavigationUITests',
)
IOS_SWIFT_TESTING = (
    'ComputerPageAndChatTests', 'MobileSessionContractTests', 'ComputerContinuityTests',
)


def check_android(path, suites):
    completed = set()
    for file in path.rglob('*.xml'):
        for case in ET.parse(file).iter('testcase'):
            if not any(case.find(tag) is not None for tag in ('skipped', 'error', 'failure')):
                completed.add(case.get('classname', '').split('.')[-1])
    missing = suites - completed
    if missing:
        raise ValueError(f'Missing passing Android test suites in {path}: {sorted(missing)}')


def check_ios(path):
    log = path.read_text(encoding='utf-8', errors='replace')
    for suite in IOS_XCTEST:
        if not re.search(rf'Test [Cc]ase [^\n]*\b{suite}\b[^\n]* passed', log):
            raise ValueError(f'No passing XCTest case found for {suite}')
    # Swift Testing emits a suite result separately from libXCTest.
    for suite in IOS_SWIFT_TESTING:
        if not re.search(rf'\bSuite "?{suite}"? passed\b', log):
            raise ValueError(f'Missing Swift Testing result for {suite}')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('kind', choices=('ios', 'android-unit', 'android-ui'))
    parser.add_argument('path', type=Path)
    args = parser.parse_args()
    if args.kind == 'ios':
        check_ios(args.path)
    else:
        check_android(args.path, ANDROID_UNIT if args.kind == 'android-unit' else ANDROID_DEVICE)
