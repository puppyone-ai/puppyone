"""Run one repository Python suite with its production modules on the import path."""
import argparse
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
SUITES = {
    "architecture": ("tests/architecture/python", "tools"),
    "release": ("tests/regression/release/python", "tools/release"),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("suite", choices=SUITES)
    directory, imports = SUITES[parser.parse_args().suite]
    sys.path.insert(0, str(ROOT / imports))
    suite = unittest.defaultTestLoader.discover(str(ROOT / directory))
    if not suite.countTestCases():
        raise SystemExit(f"No tests discovered in {directory}")
    result = unittest.TextTestRunner().run(suite)
    return 0 if result.wasSuccessful() else 1


if __name__ == "__main__":
    sys.exit(main())
