"""The packaged binaries must match the exact payload verified before installation."""
import importlib.util
from pathlib import Path
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[4]
SPEC = importlib.util.spec_from_file_location('check_install', ROOT / 'tests/smoke/installation/windows/check_install.py')
INSTALL = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(INSTALL)


class InstallationTests(unittest.TestCase):
    def test_installed_app_cli_and_pdfium_must_match(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            staged, installed = root / 'staged', root / 'installed'
            for directory in (staged, installed):
                directory.mkdir()
                for name in ('puppy-one-rust.exe', 'computer.exe', 'pdfium.dll'):
                    (directory / name).write_bytes(name.encode())
            INSTALL.verify(staged, installed)
            for file in installed.iterdir():
                original = file.read_bytes()
                file.write_bytes(b'wrong')
                with self.assertRaises(ValueError):
                    INSTALL.verify(staged, installed)
                file.unlink()
                with self.assertRaises(FileNotFoundError):
                    INSTALL.verify(staged, installed)
                file.write_bytes(original)
