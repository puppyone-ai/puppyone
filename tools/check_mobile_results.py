"""Reject successful mobile build steps that silently discovered no tests."""
import argparse
from pathlib import Path
import re
import xml.etree.ElementTree as ET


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
    for suite in ('ArchitectureTests', 'CoreSyncTests', 'RefreshPipelineTests', 'SignInTests',
                  'SmokeTests', 'ChatUITests', 'ComputerPageNavigationUITests'):
        if not re.search(rf'Test [Cc]ase [^\n]*\b{suite}\b[^\n]* passed', log):
            raise ValueError(f'No passing XCTest case found for {suite}')
    # Swift Testing emits a suite result separately from libXCTest.
    if not re.search(r'\bSuite ComputerPageAndChatTests passed\b', log):
        raise ValueError('Missing Swift Testing result for ComputerPageAndChatTests')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('kind', choices=('ios', 'android-unit', 'android-ui'))
    parser.add_argument('path', type=Path)
    args = parser.parse_args()
    if args.kind == 'ios':
        check_ios(args.path)
    else:
        check_android(args.path, {'ModelsTest', 'StoreTest', 'Yuv420Test'} if args.kind == 'android-unit' else {'SmokeUiTest', 'VideoDecoderTest'})
