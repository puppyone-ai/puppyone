"""Run the affected desktop crates on PRs. Unknown inputs widen to the entire workspace."""
import json
import os
import platform
import re
import subprocess
import sys

from ci_plan import ROOT
from flaky_tests import skip_args
from test_runner import CARGO, isolated_test_environment


def command(scope, packages):
    if not isinstance(packages, list) or not all(re.fullmatch(r'[a-z][a-z0-9-]+', p) for p in packages):
        raise ValueError('Invalid package selection')
    if scope == 'NAMED' and packages:
        selected = [arg for package in packages for arg in ('-p', package)]
    elif scope == 'FULL' and not packages:
        selected = ['--workspace']
    else:
        raise ValueError('Missing or inconsistent regression scope')
    return [CARGO, 'test', '--locked', '--offline', '--tests', '--no-fail-fast',
            *selected, '--', *skip_args()]


def main():
    args = command(os.environ['QUICK_SCOPE'], json.loads(os.environ['PR_PACKAGES']))
    with isolated_test_environment() as env:
        env['RUST_TEST_THREADS'] = '4'
        # Long-lived GPUI threads can exhaust the runner in a single libtest process.
        runner = f'python3 {ROOT}/.github/scripts/desktop-app-tests.py'
        if sys.platform.startswith('linux'):
            env['CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER'] = runner
        elif sys.platform == 'darwin':
            arch = 'AARCH64' if platform.machine() == 'arm64' else 'X86_64'
            env[f'CARGO_TARGET_{arch}_APPLE_DARWIN_RUNNER'] = runner
        print('Running', *args, flush=True)
        passed = 0
        with subprocess.Popen(args, cwd=ROOT, env=env, stdout=subprocess.PIPE,
                              text=True, encoding='utf-8', errors='replace') as child:
            for line in child.stdout:
                print(line, end='')
                result = re.match(r'^test result: ok\. (\d+) passed;', line)
                if result:
                    passed += int(result[1])
            if child.wait() or not passed:
                raise SystemExit('PR suite failed or discovered no passing tests')
        print(f'{passed} PR tests passed')


if __name__ == '__main__':
    main()
