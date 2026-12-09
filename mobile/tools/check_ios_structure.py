#!/usr/bin/env python3
"""Structural guardrails for the PuppyOne iOS Swift codebase.

Checks:
1. No Swift file outside Generated/ exceeds 400 lines.
2. No isSample, `core == nil`, or `core != nil` outside Backend/ (and Generated/).
3. No `.shared` singleton references (TypeName.shared) outside App/ (and Generated/).

Exits silently with status 0 when clean; prints every violation and exits 1 otherwise.
"""

from pathlib import Path
import re
import sys

MAX_LINES = 400
APP_ROOT = Path(__file__).resolve().parent.parent / "ios" / "PuppyOne"
IOS_ROOT = Path(__file__).resolve().parent.parent / "ios"

SAMPLE_OR_CORE_RE = re.compile(r"\bisSample\b|\bcore\s*[=!]=\s*nil\b")
SINGLETON_SHARED_RE = re.compile(r"\b[A-Z][A-Za-z0-9_]*\.shared\b")


def is_generated(path: Path) -> bool:
    return "Generated" in path.parts


def strip_comments(line: str) -> str:
    idx = line.find("//")
    return line if idx == -1 else line[:idx]


def check_repo() -> list[str]:
    violations: list[str] = []

    # 1. Line-count check across all iOS Swift sources outside Generated/ and build/.
    for base in (IOS_ROOT / "PuppyOne", IOS_ROOT / "Shared", IOS_ROOT / "Widgets", IOS_ROOT / "PuppyOneTests"):
        if not base.exists():
            continue
        for swift_file in sorted(base.rglob("*.swift")):
            if is_generated(swift_file):
                continue
            rel = swift_file.relative_to(IOS_ROOT)
            lines = swift_file.read_text(encoding="utf-8").splitlines()
            if len(lines) > MAX_LINES:
                violations.append(f"{rel}: {len(lines)} lines (limit {MAX_LINES})")

    # 2 & 3. Boundary checks inside PuppyOne/ outside Generated/.
    for swift_file in sorted(APP_ROOT.rglob("*.swift")):
        if is_generated(swift_file):
            continue
        rel_app = swift_file.relative_to(APP_ROOT)
        rel_ios = swift_file.relative_to(IOS_ROOT)
        in_backend = rel_app.parts and rel_app.parts[0] == "Backend"
        in_app = rel_app.parts and rel_app.parts[0] == "App"

        for lineno, raw in enumerate(swift_file.read_text(encoding="utf-8").splitlines(), start=1):
            code = strip_comments(raw)
            if not in_backend and SAMPLE_OR_CORE_RE.search(code):
                violations.append(f"{rel_ios}:{lineno}: sample/core branch outside Backend/: {raw.strip()}")
            if not in_app and SINGLETON_SHARED_RE.search(code):
                violations.append(f"{rel_ios}:{lineno}: .shared singleton reference outside App/: {raw.strip()}")

    return violations


def main() -> int:
    violations = check_repo()
    if violations:
        for v in violations:
            print(v, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
