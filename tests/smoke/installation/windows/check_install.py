"""Check the installed app, Computer CLI and native PDF engine against the staging tree."""
import hashlib
from pathlib import Path
import sys


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def verify(staged, installed):
    for name in ('puppy-one-rust.exe', 'computer.exe', 'pdfium.dll'):
        expected = digest(staged / name)
        if digest(installed / name) != expected:
            raise ValueError(f'Installed {name} differs from {staged / name}')
        print(name, expected)


if __name__ == '__main__':
    verify(Path(sys.argv[1]), Path(sys.argv[2]))
