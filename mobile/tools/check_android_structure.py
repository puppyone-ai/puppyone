#!/usr/bin/env python3
"""Check dependencies between Android UI code, app controllers and the bridge."""
from pathlib import Path
import re
import sys

from bridge_boundaries import MOBILE, check_view, source_code

APP = MOBILE / 'android/app/src'
PACKAGE = Path('java/ai/puppyone/mobile')


def check_file(text: str, path: Path) -> list[str]:
    code = source_code(text, 'kt')
    if 'ui' in path.parts or path.name == 'MainActivity.kt':
        return check_view(code, path)
    issues = []
    for number, line in enumerate(code.splitlines(), 1):
        if re.search(r'\bai\.puppyone\.mobile\.ui\b', line):
            issues.append(f'{path}:{number}: controllers cannot depend on views')
        if re.search(r'\b(?:val|var)\s+\w+\s*:\s*(?:uniffi\.po_mobile\.)?Mobile(?:Agents)?(?:Interface)?\b', line):
            if path.name == 'Store.kt' and 'private' not in line.split():
                issues.append(f'{path}:{number}: keep native clients private')
    return issues


def check_repo() -> list[str]:
    issues = []
    for variant in ('main', 'push', 'noPush'):
        root = APP / variant / PACKAGE
        if variant == 'main' and not (root / 'ui').is_dir():
            issues.append(f'{root}: missing Android UI source directory')
        for file in sorted(root.rglob('*.kt')):
            issues.extend(check_file(file.read_text(encoding='utf-8'), file.relative_to(APP)))
    return issues


if __name__ == '__main__':
    problems = check_repo()
    for problem in problems:
        print(problem, file=sys.stderr)
    sys.exit(int(bool(problems)))
