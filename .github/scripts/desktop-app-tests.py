"""Cargo runner for macOS PRs and Linux CI. Bound GPUI worker lifetime to one batch."""
import os
from pathlib import Path
import re
import subprocess
import sys


def main(binary, *args):
    # Cargo invokes its target runner for every executable. Only batch the
    # unfiltered desktop libtest binary. Preserve the other commands verbatim.
    if args or not re.fullmatch(r'puppy_one_rust-[0-9a-f]+', Path(binary).name):
        os.execv(binary, [binary, *args])

    listing = subprocess.check_output([binary, '--list', '--format', 'terse'], text=True)
    cases = listing.splitlines()
    if not cases or not all(line.endswith(': test') for line in cases):
        raise SystemExit('Unexpected or empty desktop libtest inventory')
    names = [line.removesuffix(': test') for line in cases]
    if len(set(names)) != len(names):
        raise SystemExit('Duplicate desktop test names')

    # GPUI test apps leave workers alive until process exit. Run every
    # discovered case once, and still finish other batches after a failure.
    batch_size = 40
    failed = False
    for offset in range(0, len(names), batch_size):
        batch = names[offset:offset + batch_size]
        print(f'Desktop tests {offset + 1}–{offset + len(batch)} of {len(names)}', flush=True)
        run = subprocess.run([binary, '--test-threads=4', '--exact', *batch], text=True, stdout=subprocess.PIPE)
        print(run.stdout, end='', flush=True)
        expected = f'test result: ok. {len(batch)} passed; 0 failed; 0 ignored;'
        if run.returncode or expected not in run.stdout:
            failed = True
    return int(failed)


if __name__ == '__main__':
    sys.exit(main(*sys.argv[1:]))
