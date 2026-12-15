#!/usr/bin/env python3
"""Structural guardrails for the PuppyOne iOS Swift codebase.

Checks:
1. No Swift file outside Generated/ exceeds 400 lines.
2. No isSample, `core == nil`, or `core != nil` outside Backend/ (and Generated/).
3. No `.shared` singleton references (TypeName.shared) outside App/ (and Generated/).
4. No empty function bodies inside extensions of Backend service protocols.
5. `live.info()` may only run inside a non-@MainActor `actor`.
6. No semicolons (`;`) separating multiple statements on one line outside strings/comments.
7. Views never reach into the backend: no `.backend` in Features/ or DesignSystem/ (they call
   `AppStore` actions, gated by `capabilities`).
8. DesignSystem/ is pure drawing: it never names `AppStore`.

Exits silently with status 0 when clean; prints every violation and exits 1 otherwise.
"""

from pathlib import Path
import re
import sys

MAX_LINES = 400
APP_ROOT = Path(__file__).resolve().parent.parent / "ios" / "PuppyOne"
IOS_ROOT = Path(__file__).resolve().parent.parent / "ios"

BACKEND_ACCESS_RE = re.compile(r"\.backend\b")
APP_STORE_RE = re.compile(r"\bAppStore\b")
SAMPLE_OR_CORE_RE = re.compile(r"\bisSample\b|\bcore\s*[=!]=\s*nil\b")
SINGLETON_SHARED_RE = re.compile(r"\b[A-Z][A-Za-z0-9_]*\.shared\b")
BACKEND_PROTOCOL_EXT_RE = re.compile(
    r"^\s*extension\s+(Backend|AccountService|ComputerDirectory|ChatService|"
    r"FileBrowser|ScreenService|PersonalAgents|ComputerAdmin|ComputerProvisioning|ChatEditing|"
    r"TerminalService|LocalContent)\b"
)
EMPTY_FUNC_RE = re.compile(r"\bfunc\b[^{}]*\{\s*\}")
LIVE_INFO_RE = re.compile(r"\blive\.(?:info|readUpdate)\(")
ACTOR_DECL_RE = re.compile(r"^\s*(?:private\s+|internal\s+|public\s+)?actor\s+\w+")
TYPE_DECL_RE = re.compile(r"^\s*(?:(?:private|internal|public|final)\s+)*(?:class|struct|enum|actor)\s+\w+")


def is_generated(path: Path) -> bool:
    return "Generated" in path.parts


def strip_comments(line: str) -> str:
    idx = line.find("//")
    return line if idx == -1 else line[:idx]


def strip_strings_and_comments(src: str) -> str:
    """Replace comments and string literals with spaces while preserving line numbers."""
    out: list[str] = []
    i = 0
    n = len(src)
    while i < n:
        c = src[i]
        # Line comment
        if c == "/" and i + 1 < n and src[i + 1] == "/":
            while i < n and src[i] != "\n":
                out.append(" ")
                i += 1
            continue
        # Block comment (supports Swift nesting)
        if c == "/" and i + 1 < n and src[i + 1] == "*":
            depth = 1
            out.append("  ")
            i += 2
            while i < n and depth > 0:
                if src[i] == "/" and i + 1 < n and src[i + 1] == "*":
                    depth += 1
                    out.append("  ")
                    i += 2
                elif src[i] == "*" and i + 1 < n and src[i + 1] == "/":
                    depth -= 1
                    out.append("  ")
                    i += 2
                else:
                    out.append("\n" if src[i] == "\n" else " ")
                    i += 1
            continue
        # String literal (standard, multiline, and extended `#` delimiters)
        if c == "#" or c == '"':
            hashes = 0
            j = i
            while j < n and src[j] == "#":
                hashes += 1
                j += 1
            if j < n and src[j] == '"':
                is_multi = j + 2 < n and src[j : j + 3] == '"""'
                delim = ('"""' if is_multi else '"') + ("#" * hashes)
                step = 3 if is_multi else 1
                out.append(" " * (hashes + step))
                i = j + step
                esc = "\\" + ("#" * hashes)
                while i < n:
                    if src.startswith(esc, i) and i + len(esc) < n:
                        nxt = src[i + len(esc)]
                        if nxt == "(":
                            out.append(" " * (len(esc) + 1))
                            i += len(esc) + 1
                            pdepth = 1
                            while i < n and pdepth > 0:
                                ch = src[i]
                                if ch == "(":
                                    pdepth += 1
                                elif ch == ")":
                                    pdepth -= 1
                                out.append("\n" if ch == "\n" else " ")
                                i += 1
                            continue
                        out.append(" " * (len(esc) + 1))
                        i += len(esc) + 1
                        continue
                    if src.startswith(delim, i):
                        out.append(" " * len(delim))
                        i += len(delim)
                        break
                    out.append("\n" if src[i] == "\n" else " ")
                    i += 1
                continue
        out.append(c)
        i += 1
    return "".join(out)


def check_semicolons(swift_file: Path, rel_ios: Path) -> list[str]:
    """Forbid `;` outside string literals and comments (no multi-statement lines)."""
    violations: list[str] = []
    raw_text = swift_file.read_text(encoding="utf-8")
    cleaned = strip_strings_and_comments(raw_text)
    for lineno, (clean_line, raw_line) in enumerate(
        zip(cleaned.splitlines(), raw_text.splitlines()), start=1
    ):
        if ";" in clean_line:
            violations.append(
                f"{rel_ios}:{lineno}: semicolon separating statements on one line: {raw_line.strip()}"
            )
    return violations


def check_live_info_off_main(swift_file: Path, rel_ios: Path) -> list[str]:
    """Ensure `live.info()` is only invoked inside a non-@MainActor `actor`."""
    violations: list[str] = []
    lines = swift_file.read_text(encoding="utf-8").splitlines()
    in_non_main_actor = False
    actor_depth = 0
    saw_main_actor_attr = False

    for lineno, raw in enumerate(lines, start=1):
        code = strip_comments(raw)
        if "@MainActor" in code and not in_non_main_actor:
            saw_main_actor_attr = True
        if not in_non_main_actor and ACTOR_DECL_RE.match(code):
            if not saw_main_actor_attr:
                in_non_main_actor = True
                actor_depth = code.count("{") - code.count("}")
            saw_main_actor_attr = False
        elif not in_non_main_actor and TYPE_DECL_RE.match(code):
            saw_main_actor_attr = False
        elif in_non_main_actor:
            actor_depth += code.count("{") - code.count("}")
            if actor_depth <= 0:
                in_non_main_actor = False

        if LIVE_INFO_RE.search(code) and not in_non_main_actor:
            violations.append(
                f"{rel_ios}:{lineno}: live.info() must run inside a non-@MainActor actor: {raw.strip()}"
            )
    return violations


def check_backend_protocol_extensions(swift_file: Path, rel_ios: Path) -> list[str]:
    violations: list[str] = []
    lines = swift_file.read_text(encoding="utf-8").splitlines()
    i = 0
    while i < len(lines):
        if BACKEND_PROTOCOL_EXT_RE.match(strip_comments(lines[i])):
            start_line = i + 1
            depth = 0
            block_lines: list[tuple[int, str]] = []
            while i < len(lines):
                code = strip_comments(lines[i])
                block_lines.append((i + 1, code))
                depth += code.count("{") - code.count("}")
                i += 1
                if depth <= 0 and "{" in "".join(c for _, c in block_lines):
                    break
            joined = "\n".join(c for _, c in block_lines)
            for match in EMPTY_FUNC_RE.finditer(joined):
                offset = joined[: match.start()].count("\n")
                lineno = start_line + offset
                snippet = match.group(0).splitlines()[0].strip()
                violations.append(
                    f"{rel_ios}:{lineno}: empty default implementation in Backend protocol extension: {snippet}"
                )
        else:
            i += 1
    return violations


def check_repo() -> list[str]:
    violations: list[str] = []

    # 1 & 6. Line-count and semicolon checks across all iOS Swift sources outside Generated/.
    for base in (IOS_ROOT / "PuppyOne", IOS_ROOT / "Shared", IOS_ROOT / "Widgets", IOS_ROOT.parents[1] / "tests/regression/workbench/unit/ios"):
        if not base.exists():
            continue
        for swift_file in sorted(base.rglob("*.swift")):
            if is_generated(swift_file):
                continue
            rel = swift_file.relative_to(IOS_ROOT.parents[1])
            lines = swift_file.read_text(encoding="utf-8").splitlines()
            if len(lines) > MAX_LINES:
                violations.append(f"{rel}: {len(lines)} lines (limit {MAX_LINES})")
            violations.extend(check_semicolons(swift_file, rel))

    # 2, 3, 4, 5, 7, 8. Boundary, protocol extension, and off-main checks inside PuppyOne/ outside Generated/.
    for swift_file in sorted(APP_ROOT.rglob("*.swift")):
        if is_generated(swift_file):
            continue
        rel_app = swift_file.relative_to(APP_ROOT)
        rel_ios = swift_file.relative_to(IOS_ROOT)
        in_backend = rel_app.parts and rel_app.parts[0] == "Backend"
        in_app = rel_app.parts and rel_app.parts[0] == "App"
        in_views = rel_app.parts and rel_app.parts[0] in ("Features", "DesignSystem")
        in_design = rel_app.parts and rel_app.parts[0] == "DesignSystem"

        for lineno, raw in enumerate(swift_file.read_text(encoding="utf-8").splitlines(), start=1):
            code = strip_comments(raw)
            if not in_backend and SAMPLE_OR_CORE_RE.search(code):
                violations.append(f"{rel_ios}:{lineno}: sample/core branch outside Backend/: {raw.strip()}")
            if not in_app and SINGLETON_SHARED_RE.search(code):
                violations.append(f"{rel_ios}:{lineno}: .shared singleton reference outside App/: {raw.strip()}")
            if in_views and BACKEND_ACCESS_RE.search(code):
                violations.append(f"{rel_ios}:{lineno}: view reaches into the backend (use an AppStore action): {raw.strip()}")
            if in_design and APP_STORE_RE.search(code):
                violations.append(f"{rel_ios}:{lineno}: DesignSystem/ must not know AppStore: {raw.strip()}")

        violations.extend(check_backend_protocol_extensions(swift_file, rel_ios))
        violations.extend(check_live_info_off_main(swift_file, rel_ios))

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
