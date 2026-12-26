#!/usr/bin/env python3
"""Provider-name guard (ADR-025: each Agent product is registered once).

Agent product names may appear in production Rust only where the product is
registered:

  - the Provider layer, `src/agent/runtimes/` (one folder per product);
  - the catalog that installs them, `src/agent/runtimes/catalog.rs` (in
    po-providers; the engine's registry names no product);
  - protocols two or more products share, `src/agent/protocols/acp/` and
    `src/agent/protocols/pi_rpc/` (Pi and the Built-in Agent);
  - the icon registry `src/assets.rs` (generated from `assets/`) and the
    translations `src/localization.rs`.

Everywhere else (platform, workspace, features, app, ui and the rest of the
agent layer) reads products from the registered `ProviderSpec`s. Tests and
`dev-capture` fixtures are exempt: they are not shipped.

A product name is a distinctive product word in code or in a string literal
(`codex`, `CODEX_`, `CodexStandby`, "Claude Code"), or, for the two products
named by everyday words, an exact literal (`"cursor"`, `"pi"`,
`"cursor-agent"`, "Cursor Agent", "Pi Agent").

Usage:
  python3 tools/check-provider-names.py
  python3 tools/check-provider-names.py --self-test
"""
import argparse
from pathlib import Path
import re
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import rust_paths  # noqa: E402
import source_view  # noqa: E402

ALLOWED_PREFIXES = (
    # The Provider layer (adapters + engine wiring) and its pure-data catalog.
    "src/agent/runtimes/",
    "src/provider_catalog/",
    # Protocols two or more products share (HANDOFF decision 4).
    "src/agent/protocols/acp/",
    "src/agent/protocols/pi_rpc/",
    # Illustrations that draw brand marks by icon id; no product behaviour.
    "src/ui/moments/",
)
ALLOWED_FILES = {
    # Icons: the generated asset index and the brand-mark registry (which
    # also lists the invite-only external brands that are not providers).
    "src/assets.rs",
    "src/ui/agent_brands.rs",
    # Translations.
    "src/localization.rs",
}
# Names that spell a product word without meaning the Agent product, by file
# (`(path, lowercase name)`). Each entry says why; keep the list short.
NOT_A_PRODUCT = {
    # Pagination: the page token is called `cursor` in these wire formats.
    ("src/agent/application/history/agent_history_queries.rs", "cursor"): "page token",
    ("src/agent/application/turn/agent_turn_coordinator.rs", "cursor"): "page token",
    ("src/agent/contract/dto/session.rs", "cursor"): "page token",
    ("src/agent/contract/schema.rs", "cursor"): "page token",
    ("src/agent/domain/agent_session_model.rs", "cursor"): "page token",
    ("src/agent/storage/agent_conversation_catalog.rs", "cursor"): "page token",
    ("src/cloud_access/history/mod.rs", "cursor"): "page token",
    # CSS `cursor` property and the TeX command `\\pi`.
    ("src/file_bench/viewers/markdown/platform/policy/presentation.rs", "cursor"): "CSS property",
    ("src/file_bench/viewers/markdown/features/math/tex.rs", "pi"): "TeX symbol",
    # Cursor the code editor, a source of recently opened folders.
    ("src/platform/app_folders.rs", "cursor"): "the Cursor editor",
    ("src/app/home/import_sources.rs", "cursor"): "the Cursor editor",
    ("src/features/project_import.rs", "cursor"): "the Cursor editor",
    # A GitHub account token every sandboxed launcher is denied.
    ("src/agent/transports/jsonl_rpc_connection.rs", "copilot"): "GitHub token variable",
    # Model-API key variables the Built-in Agent's SDK reads: the GitHub
    # Models token and the OpenCode Zen gateway key, not the Agent products.
    ("src/agent/security/sandbox_environment.rs", "copilot"): "GitHub Models token variable",
    ("src/agent/security/sandbox_environment.rs", "opencode"): "OpenCode Zen model key",
    # Sample document content a native probe writes.
    ("src/web_host/backend/windows_probe.rs", "codex"): "sample document",
}

WORDS_LOWER = re.compile(r"(?<![a-z])(claude|codex|opencode|hermes|workbuddy|copilot)(?![a-z])")
WORDS_CAMEL = re.compile(r"(?<![A-Za-z])(Claude|Codex|OpenCode|Opencode|Hermes|WorkBuddy|Workbuddy|Copilot)(?![a-z])")
WORDS_UPPER = re.compile(r"(?<![A-Z])(CLAUDE|CODEX|OPENCODE|HERMES|WORKBUDDY|COPILOT)(?![A-Z])")
EXACT_LITERALS = {"cursor", "pi", "cursor-agent", "cursor-cli", "Cursor Agent", "Cursor", "Pi Agent", "Pi"}
LITERAL = re.compile(r'"((?:[^"\\\n]|\\.)*)"')
GATED_ITEM = re.compile(
    r'#\[cfg\((?:test|(?:all|any)\([^\]]*\btest\b[^\]]*\)|feature\s*=\s*"dev-capture")\)\]'
)
GATED_MOD_FILE = re.compile(
    r'#\[cfg\((?:test|(?:all|any)\([^\]]*\btest\b[^\]]*\)|feature\s*=\s*"dev-capture")\)\]\s*'
    r'(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;'
)
PATH_ATTR = re.compile(r'#\[path\s*=\s*"([^"]+)"\]')


def is_test_name(path: Path, root: Path) -> bool:
    if path.name in ("tests.rs", "bench.rs", "test_support.rs", "testing.rs", "fixture.rs"):
        return True
    if path.name.endswith(("_tests.rs", "_test.rs", "_test_fixtures.rs")):
        return True
    parts = path.relative_to(root).parts
    return "tests" in parts or "parity_tests" in parts or "dev" in parts


# A test module may be split over several files. Follow only its declared
# out-of-line children, never every Rust file under the same directory.
CHILD_MOD = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;", re.M)


def gated_files(root: Path) -> set[Path]:
    """Files compiled only for tests or `dev-capture` (their `mod` is gated)."""
    out: set[Path] = set()
    pending = []
    for mod_file in (root / "src").rglob("*.rs"):
        text = mod_file.read_text(encoding="utf-8")
        parent = mod_file.parent if mod_file.name in ("mod.rs", "main.rs", "lib.rs") else mod_file.with_suffix("")
        for m in GATED_MOD_FILE.finditer(text):
            name = m.group(1)
            path_attr = PATH_ATTR.search(m.group(0))
            candidates = [parent / f"{name}.rs", parent / name / "mod.rs"]
            if path_attr:
                candidates.insert(0, (mod_file.parent / path_attr.group(1)).resolve())
            for candidate in candidates:
                if candidate.exists():
                    pending.append(candidate)
                    break
    while pending:
        path = pending.pop()
        if path.resolve() in out:
            continue
        out.add(path.resolve())
        parent = path.parent if path.name == "mod.rs" else path.with_suffix("")
        for name in CHILD_MOD.findall(strip_comments(path.read_text(encoding="utf-8"))):
            for child in (parent / f"{name}.rs", parent / name / "mod.rs"):
                if child.is_file():
                    pending.append(child)
                    break
    return out


def strip_comments(source: str) -> str:
    """Drops `//` and `/* */` comments, keeping string literals intact."""
    out, i, n = [], 0, len(source)
    while i < n:
        if source.startswith("//", i):
            j = source.find("\n", i)
            i = n if j < 0 else j
            continue
        if source.startswith("/*", i):
            j = source.find("*/", i + 2)
            # Keep line numbers: replace the comment with its newlines.
            body = source[i : (n if j < 0 else j + 2)]
            out.append("\n" * body.count("\n"))
            i = n if j < 0 else j + 2
            continue
        if source[i] == '"':
            j = i + 1
            while j < n and source[j] != '"':
                j += 2 if source[j] == "\\" else 1
            out.append(source[i : j + 1])
            i = j + 1
            continue
        if source[i] == "'":
            m = re.match(r"'(?:\\(?:u\{[0-9a-fA-F]+\}|x[0-9a-fA-F]{2}|.)|[^\\'])'", source[i : i + 12])
            if m:
                out.append(m.group(0))
                i += len(m.group(0))
                continue
        out.append(source[i])
        i += 1
    return "".join(out)


def strip_gated_items(source: str) -> str:
    """Blanks items behind `#[cfg(test)]` / `#[cfg(feature = "dev-capture")]`
    (keeping newlines so line numbers survive)."""
    out, i = [], 0
    while True:
        m = GATED_ITEM.search(source, i)
        if not m:
            out.append(source[i:])
            break
        out.append(source[i : m.start()])
        # The item ends at its first top-level `;` or its matching `}`.
        j, depth = m.end(), 0
        while j < len(source):
            c = source[j]
            if c == '"':
                k = j + 1
                while k < len(source) and source[k] != '"':
                    k += 2 if source[k] == "\\" else 1
                j = k + 1
                continue
            if c == "{":
                depth += 1
            elif c == "}":
                depth -= 1
                if depth == 0:
                    j += 1
                    break
            elif c == ";" and depth == 0:
                j += 1
                break
            j += 1
        out.append("\n" * source[m.start() : j].count("\n"))
        i = j
    return "".join(out)


def allowed(rel: str) -> bool:
    return rel in ALLOWED_FILES or rel.startswith(ALLOWED_PREFIXES)


def findings(rel: str, source: str) -> list[tuple[int, str]]:
    code = strip_gated_items(strip_comments(source))
    found = []
    for number, line in enumerate(code.split("\n"), 1):
        for lit in LITERAL.findall(line):
            if lit in EXACT_LITERALS and (rel, lit.split()[0].lower()) not in NOT_A_PRODUCT:
                found.append((number, f'"{lit}"'))
        for pattern in (WORDS_LOWER, WORDS_CAMEL, WORDS_UPPER):
            for m in pattern.finditer(line):
                if (rel, m.group(1).lower()) not in NOT_A_PRODUCT:
                    found.append((number, m.group(1)))
    return found


def scan(root: Path) -> list[str]:
    gated = gated_files(root)
    out = []
    for path in sorted((root / "src").rglob("*.rs")):
        rel = path.relative_to(root).as_posix()
        if allowed(rel) or path.resolve() in gated or is_test_name(path, root):
            continue
        source = path.read_text(encoding="utf-8")
        if re.match(r"\s*#!\[cfg\(test\)\]", source):
            continue
        for number, name in findings(rel, source):
            out.append(f"{rel}:{number}: {name}")
    return out


def self_test() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "src/agent/runtimes/codex").mkdir(parents=True)
        (root / "src/features").mkdir(parents=True)
        (root / "src/agent/runtimes/codex/spec.rs").write_text('pub const ID: &str = "codex";\n')
        (root / "src/features/mod.rs").write_text(
            "#[cfg(test)]\nmod tests;\n"
            '#[cfg(feature = "dev-capture")]\nmod lab;\n'
            "pub fn ok() -> &'static str { \"provider\" } // codex in a comment\n"
            'pub fn bad() -> &\'static str { "codex" }\n'
            "pub fn worse(r: Runtime) { CodexStandby::new(); let _ = \"Cursor Agent\"; }\n"
            "pub fn fine() { let cursor = 1; let pi = 3.14; }\n"
            '#[cfg(test)]\nfn helper() { let _ = "claude"; }\n'
        )
        (root / "src/features/tests.rs").write_text('const A: &str = "claude";\n')
        (root / "src/features/lab.rs").write_text('const A: &str = "hermes";\n')
        result = scan(root)
        assert result == [
            'src/features/mod.rs:6: codex',
            'src/features/mod.rs:7: "Cursor Agent"',
            "src/features/mod.rs:7: Codex",
        ], result
    print("check-provider-names: self-test passed")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return
    # Allow-lists name files in the one logical src/ tree (source_view.py).
    real_root = Path(__file__).resolve().parents[1]
    root = source_view.view(real_root)
    violations = scan(root)
    if violations:
        print("Agent product names outside the Provider layer (ADR-025):")
        for line in violations:
            print(f"  {source_view.physical(line, real_root)}")
        print(f"{len(violations)} finding(s). Read the product from its registered ProviderSpec instead.")
        sys.exit(1)
    print("check-provider-names: no product names outside the Provider layer")


if __name__ == "__main__":
    main()
