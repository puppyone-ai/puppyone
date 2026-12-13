#!/usr/bin/env python3
"""Editor internal layering and vocabulary guard (TA-10, TA-15, TA-30, TA-41, TA-42, TA-60, TA-80, MA-03..MA-16).

Enforces Rules R1-R17 across `src/` (excluding `#[cfg(test)]` modules, `tests.rs`,
`*_tests.rs`, `tests/` directories and `bench.rs`) against the shrink-only
baseline in `tools/editor-architecture-baseline.json`:
  - Any new violation not in the baseline fails.
  - Any stale baseline entry that no longer violates fails (run `--prune`).

Usage:
  python3 tools/check-editor-architecture.py
  python3 tools/check-editor-architecture.py --prune
  python3 tools/check-editor-architecture.py --self-test
"""
import argparse
import json
from pathlib import Path
import re
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import rust_paths  # noqa: E402
import source_view  # noqa: E402

BASELINE_REL = "tools/editor-architecture-baseline.json"

# R3: format-specific actions and EditIntent variants forbidden in generic `src/editor/view/`.
FORBIDDEN_VIEW_ACTIONS = {
    "ToggleBold",
    "ToggleItalic",
    "ToggleStrike",
    "ToggleCode",
    "ToggleUnderline",
    "InsertLink",
    "Heading0",
    "Heading1",
    "Heading2",
    "Heading3",
    "Heading4",
    "Heading5",
    "Heading6",
    "ToggleBulletList",
    "ToggleOrderedList",
    "ToggleTaskList",
    "ToggleQuote",
}

FORBIDDEN_EDIT_INTENTS = {
    "Bold",
    "Italic",
    "Strike",
    "Code",
    "Underline",
    "Link",
    "Heading",
    "BulletList",
    "OrderedList",
    "TaskList",
    "Quote",
    "BlockUp",
    "BlockDown",
}

# R8: explicit core port prefixes an optional Markdown add-on (`markdown/addons/<name>/`)
# is permitted to import (Rust counterpart of `addonCorePorts` in
# `scripts/check-markdown-architecture.mjs`).
ADDON_CORE_PORTS = (
    ("commands", "block_move"),
    # The heading outline rail reads the outline model and rail geometry.
    ("interaction", "outline"),
    # The selection toolbar reads its model and runs its commands.
    ("interaction", "selection_toolbar"),
    # Link completion reads its suggestions and the edit accepting one makes.
    ("interaction", "link_completion"),
    # A file dropped into the text: where its link goes and what it says.
    ("interaction", "link_drop"),
    ("localization",),
    ("syntax", "block_boundaries"),
    ("syntax", "insert_boundaries"),
)

MARKDOWN_INTERNAL_SUBMODULES = {
    "core",
    "features",
    "composition",
    "shared",
    "style",
    "platform",
    "addons",
    "navigation",
}

# R11 (MA-15): maximum line count for non-test `.rs` files under `src/editor/markdown/`.
MAX_MARKDOWN_FILE_LINES = 600

# R14 (MA-13): allowed non-test files inside `src/editor/markdown/core/syntax/`.
CORE_SYNTAX_ALLOWED_FILES = {
    "mod.rs",
    "elements.rs",
    "incremental.rs",
    "lines.rs",
    "autolink.rs",
    "block_boundaries.rs",
    "insert_boundaries.rs",
    "list_structure.rs",
    "front_matter.rs",
}

# R12 (MA-03, MA-14): forbidden direct I/O patterns outside `platform/brokers/` and `platform/policy/`.
MARKDOWN_IO_PATTERNS = (
    ("std::fs", re.compile(r"\bstd\s*::\s*fs\b")),
    ("reqwest", re.compile(r"\breqwest\b")),
    ("std::process", re.compile(r"\bstd\s*::\s*process\b")),
)


def is_allowed_core_syntax_file(rel: str) -> bool:
    """R14 allowlist for non-test `.rs` files under `src/editor/markdown/core/syntax/`."""
    sub = Path(rel).relative_to("src/file_bench/viewers/markdown/core/syntax").parts
    if len(sub) == 1:
        name = sub[0]
        return name in CORE_SYNTAX_ALLOWED_FILES or (name.startswith("tree") and name.endswith(".rs"))
    if len(sub) == 2 and sub[0] == "incremental" and sub[1].endswith(".rs"):
        return True
    return False


class Violation:
    __slots__ = ("rule", "key", "message")

    def __init__(self, rule: str, key: str, message: str):
        self.rule = rule
        self.key = key
        self.message = message


def strip_all_test_mods(source: str) -> str:
    """Strip comments/strings via `rust_paths.strip`, plus `#[cfg(all(test, ...))] mod`."""
    cleaned = rust_paths.strip(source)
    out, i = [], 0
    pattern = re.compile(
        r"#\[cfg\([^\]]*\btest\b[^\]]*\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*([{;])"
    )
    while True:
        m = pattern.search(cleaned, i)
        if not m:
            out.append(cleaned[i:])
            break
        out.append(cleaned[i : m.start()])
        if m.group(1) == ";":
            i = m.end()
            continue
        i = rust_paths.matching(cleaned, m.end() - 1)
    return "".join(out)


def test_only_Declarations(root: Path) -> set[Path]:
    """Files mounted only behind `#[cfg(...test...)] mod <name>;`."""
    skipped: set[Path] = set()
    cfg_mod = re.compile(
        r"#\[cfg\([^\]]*\btest\b[^\]]*\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;"
    )
    for mod_file in (root / "src").rglob("*.rs"):
        text = mod_file.read_text(encoding="utf-8")
        parent = mod_file.parent if mod_file.name in ("mod.rs", "main.rs") else mod_file.with_suffix("")
        for name in cfg_mod.findall(text):
            for candidate in (parent / f"{name}.rs", parent / name / "mod.rs"):
                if candidate.exists():
                    skipped.add(candidate)
    return skipped


def is_ignored_file(path: Path, cfg_test_files: set[Path]) -> bool:
    if path in cfg_test_files:
        return True
    if path.name in ("tests.rs", "bench.rs") or path.name.endswith("_tests.rs"):
        return True
    if "tests" in path.parts:
        return True
    return False


def expand_use_tree(tree: str) -> list[tuple[list[str], str | None]]:
    """Expand a `use` tree into `(path_segments, alias_or_local_name)` pairs."""
    compact = re.sub(r"\s+", " ", tree).strip()
    return _expand_node("", compact)


def _expand_node(prefix: str, node: str) -> list[tuple[list[str], str | None]]:
    node = node.strip()
    if not node:
        return []
    brace = node.find("{")
    if brace < 0:
        if " as " in node:
            raw_path, alias = node.split(" as ", 1)
            raw_path, alias = raw_path.strip(), alias.strip()
        else:
            raw_path, alias = node, None
        full = (prefix + raw_path) if raw_path != "self" else prefix.rstrip(":")
        segs = [s for s in full.split("::") if s]
        if not segs:
            return []
        local = alias if (alias and alias != "_") else (None if segs[-1] == "*" else segs[-1])
        return [(segs, local)]

    close = node.rfind("}")
    head = prefix + node[:brace].strip()
    inner = node[brace + 1 : close]
    parts, depth, start = [], 0, 0
    for idx, ch in enumerate(inner):
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
        elif ch == "," and depth == 0:
            parts.append(inner[start:idx])
            start = idx + 1
    parts.append(inner[start:])
    out: list[tuple[list[str], str | None]] = []
    for part in parts:
        if part.strip():
            out.extend(_expand_node(head, part))
    return out


def resolve_crate_segments(
    segments: list[str],
    here: list[str],
    child_mods: set[str],
) -> list[str] | None:
    if not segments:
        return None
    first = segments[0]
    if first in ("crate", "po_file_bench"):
        return ["crate", *segments[1:]]
    if first == "self":
        return [*here, *segments[1:]]
    if first == "super":
        base = list(here)
        rest = list(segments)
        while rest and rest[0] == "super":
            if len(base) > 1:
                base.pop()
            rest.pop(0)
        return [*base, *rest]
    if first in child_mods:
        return [*here, *segments]
    return None


def collect_file_references(root: Path, path: Path, cleaned: str) -> tuple[list[list[str]], bool]:
    """Return `(resolved_crate_paths, references_gpui)` for a single source file."""
    here = rust_paths.module_path(root, path)
    child_mods = set(
        re.findall(r"^\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*[;{]", cleaned, re.M)
    )
    resolved: list[list[str]] = []
    aliases: dict[str, list[str]] = {}
    uses_gpui = bool(re.search(r"\bextern\s+crate\s+gpui(?:_kit)?\b", cleaned))

    for m in re.finditer(r"\buse\s+([^;]+);", cleaned):
        for segs, local in expand_use_tree(m.group(1)):
            s0 = segs[0] if segs else ""
            if s0 in ("gpui", "gpui_kit"):
                uses_gpui = True
                continue
            target = resolve_crate_segments(segs, here, child_mods)
            if target is None and s0 in aliases:
                target = [*aliases[s0], *segs[1:]]
            if target is not None:
                resolved.append(target)
                if local and local not in child_mods:
                    aliases[local] = target

    non_use = re.sub(r"\buse\s+[^;]+;", " ", cleaned)
    if re.search(r"\bgpui(?:_kit)?\s*::", non_use):
        uses_gpui = True

    for m in re.finditer(r"(?<!::)\b([A-Za-z_]\w*(?:\s*::\s*[A-Za-z_]\w*)+)", non_use):
        segs = [s.strip() for s in m.group(1).split("::") if s.strip()]
        if not segs:
            continue
        if segs[0] in ("gpui", "gpui_kit"):
            uses_gpui = True
            continue
        target = resolve_crate_segments(segs, here, child_mods)
        if target is None and segs[0] in aliases:
            target = [*aliases[segs[0]], *segs[1:]]
        if target is not None:
            resolved.append(target)

    return resolved, uses_gpui


def check_r3_view_vocabulary(rel: str, cleaned: str) -> list[Violation]:
    """R3: inspect `actions!(...)` and `enum EditIntent { ... }` in `src/editor/view/`."""
    found: list[Violation] = []
    seen: set[str] = set()

    for m in re.finditer(r"\bactions!\s*\(", cleaned):
        end = rust_paths.matching(cleaned, m.end() - 1)
        body = cleaned[m.end() : end - 1]
        # Strip optional namespace before comma if `actions!(namespace, [ ... ])`.
        bracket = body.find("[")
        scan = body[bracket + 1 : body.rfind("]")] if bracket >= 0 else body
        for ident in re.findall(r"\b([A-Za-z_]\w*)\b", scan):
            if ident in FORBIDDEN_VIEW_ACTIONS:
                key = f"view-vocabulary {rel} {ident}"
                if key not in seen:
                    seen.add(key)
                    found.append(
                        Violation(
                            "R3",
                            key,
                            f"[R3] {rel}: generic view `actions!` defines format action `{ident}`",
                        )
                    )

    for m in re.finditer(r"\benum\s+EditIntent\s*\{", cleaned):
        end = rust_paths.matching(cleaned, m.end() - 1)
        body = cleaned[m.end() : end - 1]
        # Drop tuple/struct payloads `( ... )` and `{ ... }` inside the enum body so only variant names remain.
        stripped_variants = []
        i = 0
        while i < len(body):
            if body[i] in "({":
                i = rust_paths.matching(body, i)
                continue
            stripped_variants.append(body[i])
            i += 1
        variants_src = re.sub(r"#\[[^\]]*\]", " ", "".join(stripped_variants))
        for raw in variants_src.split(","):
            name_match = re.match(r"^\s*([A-Za-z_]\w*)", raw)
            if not name_match:
                continue
            ident = name_match.group(1)
            if ident in FORBIDDEN_EDIT_INTENTS:
                key = f"view-vocabulary {rel} EditIntent::{ident}"
                if key not in seen:
                    seen.add(key)
                    found.append(
                        Violation(
                            "R3",
                            key,
                            f"[R3] {rel}: generic view `EditIntent` defines format variant `{ident}`",
                        )
                    )

    return found


def addon_submodules(root: Path, addon: str) -> set[str]:
    """Private/nested submodule files or folders inside `src/editor/markdown/addons/<addon>/`."""
    addon_dir = root / "src/file_bench/viewers/markdown/addons" / addon
    if not addon_dir.is_dir():
        return set()
    subs: set[str] = set()
    for entry in addon_dir.iterdir():
        if entry.is_dir():
            subs.add(entry.name)
        elif entry.suffix == ".rs" and entry.stem != "mod":
            subs.add(entry.stem)
    return subs


def markdown_root_submodules(root: Path) -> set[str]:
    md_mod = root / "src/file_bench/viewers/markdown/mod.rs"
    extra: set[str] = set()
    if md_mod.exists():
        cleaned = strip_all_test_mods(md_mod.read_text(encoding="utf-8"))
        extra.update(
            re.findall(
                r"^\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*[;{]",
                cleaned,
                re.M,
            )
        )
    return MARKDOWN_INTERNAL_SUBMODULES | extra


def scan_repository(root: Path) -> list[Violation]:
    src_dir = root / "src"
    if not src_dir.is_dir():
        return []

    cfg_test_files = test_only_Declarations(root)
    md_internals = markdown_root_submodules(root)
    violations: list[Violation] = []
    seen_keys: set[str] = set()

    def record(rule: str, key: str, message: str) -> None:
        if key not in seen_keys:
            seen_keys.add(key)
            violations.append(Violation(rule, key, message))

    for path in sorted(src_dir.rglob("*.rs")):
        if is_ignored_file(path, cfg_test_files):
            continue
        rel = path.relative_to(root).as_posix()
        raw_text = path.read_text(encoding="utf-8")
        cleaned = strip_all_test_mods(raw_text)
        refs, uses_gpui = collect_file_references(root, path, cleaned)

        in_engines = rel.startswith("src/file_bench/engines/")
        in_text = rel.startswith("src/file_bench/engines/text/")
        in_view = rel.startswith("src/file_bench/engines/view/")
        in_markdown = rel.startswith("src/file_bench/viewers/markdown/")
        in_md_core = rel.startswith("src/file_bench/viewers/markdown/core/")
        in_md_decorations = rel.startswith("src/file_bench/viewers/markdown/core/decorations/")
        in_md_core_widgets = rel.startswith("src/file_bench/viewers/markdown/core/widgets/")
        in_md_core_syntax = rel.startswith("src/file_bench/viewers/markdown/core/syntax/")
        in_md_features = rel.startswith("src/file_bench/viewers/markdown/features/")
        in_md_html_feature = rel.startswith("src/file_bench/viewers/markdown/features/html/")
        in_md_composition = rel.startswith("src/file_bench/viewers/markdown/composition/")
        in_md_shared = rel.startswith("src/file_bench/viewers/markdown/shared/")
        in_md_platform = rel.startswith("src/file_bench/viewers/markdown/platform/")
        in_md_io_allowed = rel.startswith("src/file_bench/viewers/markdown/platform/brokers/") or rel.startswith(
            "src/file_bench/viewers/markdown/platform/policy/"
        )
        in_md_addons = rel.startswith("src/file_bench/viewers/markdown/addons/")

        own_feature = None
        if in_md_features:
            rest = Path(rel).relative_to("src/file_bench/viewers/markdown/features").parts
            own_feature = Path(rest[0]).stem if rest else None

        own_addon = None
        if in_md_addons:
            rest = Path(rel).relative_to("src/file_bench/viewers/markdown/addons").parts
            own_addon = Path(rest[0]).stem if rest else None

        # R3: generic view vocabulary
        if in_view:
            for v in check_r3_view_vocabulary(rel, cleaned):
                record(v.rule, v.key, v.message)

        # R10 (MA-04): `src/editor/text/`, `markdown/core/` (outside `decorations/`
        # and `widgets/`), and feature `model.rs` / `plan.rs` must not reference `gpui`.
        is_pure_feature_logic = in_md_features and path.name in ("model.rs", "plan.rs")
        if (
            in_text
            or (in_md_core and not in_md_decorations and not in_md_core_widgets)
            or is_pure_feature_logic
        ) and uses_gpui:
            key = f"pure-gpui {rel} -> gpui"
            record("R10", key, f"[R10] {rel}: pure text/markdown-core/model/plan module references `gpui`")

        # R11 (MA-15): non-test `.rs` files under `src/editor/markdown/` <= 600 lines.
        if in_markdown:
            line_count = len(raw_text.splitlines())
            if line_count > MAX_MARKDOWN_FILE_LINES:
                key = f"file-size {rel}"
                record(
                    "R11",
                    key,
                    f"[R11] {rel}: non-test Markdown file has {line_count} lines (limit {MAX_MARKDOWN_FILE_LINES})",
                )

        # R12 (MA-03, MA-14): no direct fs/network/process I/O in Markdown outside `platform/{brokers,policy}/`.
        if in_markdown and not in_md_io_allowed:
            for kind, pat in MARKDOWN_IO_PATTERNS:
                if pat.search(cleaned):
                    key = f"markdown-io {rel} -> {kind}"
                    record(
                        "R12",
                        key,
                        f"[R12] {rel}: direct `{kind}` I/O forbidden outside `markdown/platform/{{brokers,policy}}/`",
                    )

        # R14 (MA-13): `core/syntax/` file allowlist (feature syntax belongs in `features/`).
        if in_md_core_syntax and not is_allowed_core_syntax_file(rel):
            key = f"core-syntax-allowlist {rel}"
            record(
                "R14",
                key,
                f"[R14] {rel}: unlisted file in `markdown/core/syntax/`; feature syntax must live in `features/`",
            )

        # R15 (MA-14): DNS/proxy network checks only in `platform/policy/network.rs`;
        # workspace SVG rasterization only via `platform/policy/svg.rs`.
        if in_markdown:
            if rel != "src/file_bench/viewers/markdown/platform/policy/network.rs":
                has_dns = bool(re.search(r"\bto_socket_addrs\b", cleaned))
                has_proxy = any(
                    len(s) >= 3 and s[0] == "crate" and s[1] == "platform" and s[2] == "proxy"
                    for s in refs
                ) or bool(re.search(r"\bpo_platform\s*::\s*proxy\b", cleaned))
                if has_dns or has_proxy:
                    key = f"security-policy {rel} -> network"
                    record(
                        "R15",
                        key,
                        f"[R15] {rel}: DNS/proxy checks are only allowed in `markdown/platform/policy/network.rs`",
                    )
            if rel != "src/file_bench/viewers/markdown/platform/policy/svg.rs":
                has_raw_svg = any(
                    len(s) >= 3 and s[0] == "crate" and s[1] == "platform" and s[2] == "svg"
                    for s in refs
                ) or bool(re.search(r"\bpo_platform\s*::\s*svg\b", cleaned))
                if has_raw_svg:
                    key = f"security-policy {rel} -> svg"
                    record(
                        "R15",
                        key,
                        f"[R15] {rel}: SVG rasterization must route through `markdown/platform/policy/svg.rs`",
                    )

        # R16 (TA-15): GPUI-native synchronous layout — forbid post-prepaint
        # height-measurement feedback loops (`on_children_prepainted`) in
        # Markdown widgets and forbid no-op `window.refresh()` inside
        # `on_children_prepainted` anywhere under `src/editor/`.
        if in_markdown and re.search(r"\.on_children_prepainted\s*\(", cleaned):
            key = f"prepaint-measure-loop {rel}"
            record(
                "R16",
                key,
                f"[R16] {rel}: `on_children_prepainted` forbidden in Markdown; return `BlockLayout::Auto` for synchronous `layout_as_root` sizing",
            )
        elif rel.startswith("src/file_bench/") and ".on_children_prepainted(" in cleaned:
            for match in re.finditer(r"\.on_children_prepainted\s*\(", cleaned):
                end = rust_paths.matching(cleaned, match.end() - 1)
                if re.search(r"\.\s*refresh\s*\(\s*\)", cleaned[match.end() : end]):
                    key = f"prepaint-refresh-noop {rel}"
                    record(
                        "R16",
                        key,
                        f"[R16] {rel}: `window.refresh()` inside `on_children_prepainted` is a silent GPUI no-op",
                    )
                    break

        for segs in refs:
            if len(segs) < 3 or segs[0] != "crate" or segs[1] != "file_bench":
                continue
            area = segs[2]

            # R1: `src/file_bench/engines/text/` -> no `engines::view` or `viewers/*`
            if in_text:
                if area == "engines" and len(segs) >= 4 and segs[3] == "view":
                    key = f"text-import {rel} -> engines/view"
                    record("R1", key, f"[R1] {rel}: text kernel imports `engines::view`")
                elif area == "viewers":
                    target = segs[3] if len(segs) >= 4 else "viewers"
                    key = f"text-import {rel} -> viewers/{target}"
                    record("R1", key, f"[R1] {rel}: text kernel imports `viewers::{target}`")

            # R2: `src/file_bench/engines/view/` -> no `viewers/{markdown, csv, code}`
            if in_view and area == "viewers" and len(segs) >= 4 and segs[3] in ("markdown", "csv", "code"):
                key = f"view-import {rel} -> viewers/{segs[3]}"
                record("R2", key, f"[R2] {rel}: generic view imports format `viewers::{segs[3]}`")

            # R17 (FileBench layer discipline): `src/file_bench/engines/` must not
            # depend upward on `file_bench::viewers` or outer host modules
            # (`workbench`, `host`, `registry`). (`engines/view/editor` may use
            # `document_session::models::ModelHandle` as its document-history port.)
            if in_engines:
                if area == "viewers":
                    target = segs[3] if len(segs) >= 4 else "viewers"
                    if not (in_view and target in ("markdown", "csv", "code")) and not in_text:
                        key = f"engine-inversion {rel} -> viewers/{target}"
                        record("R17", key, f"[R17] {rel}: engine layer imports `file_bench::viewers::{target}`")
                elif area in ("workbench", "host", "registry"):
                    key = f"engine-inversion {rel} -> {area}"
                    record("R17", key, f"[R17] {rel}: engine layer imports FileBench host `file_bench::{area}`")

            if not (area == "viewers" and len(segs) >= 4 and segs[3] == "markdown"):
                continue

            md_sub = segs[4] if len(segs) >= 5 else None

            # R13 (MA-07, MA-12): `features::html::render` only imported by `features/html/` and `composition/`.
            if (
                in_markdown
                and not in_md_html_feature
                and not in_md_composition
                and len(segs) >= 7
                and segs[4] == "features"
                and segs[5] == "html"
                and segs[6] == "render"
            ):
                key = f"html-render-boundary {rel} -> features/html/render"
                record(
                    "R13",
                    key,
                    f"[R13] {rel}: `features::html::render` may only be imported by `features/html/` and `composition/` (use `shared::preview`)",
                )

            # R9: outside `src/file_bench/viewers/markdown/`, only root `viewers::markdown` exports may be used.
            if not in_markdown and md_sub in md_internals:
                detail = (
                    f"markdown/{md_sub}/{segs[5]}"
                    if len(segs) >= 6 and md_sub in ("core", "features", "addons")
                    else f"markdown/{md_sub}"
                )
                key = f"markdown-internal {rel} -> {detail}"
                record(
                    "R9",
                    key,
                    f"[R9] {rel}: external module reaches into `viewers::markdown::{md_sub}`; use `viewers::markdown` root exports",
                )

            # R8 (host install): outside `markdown/addons/`, only the Markdown extension
            # host (`mod.rs` / `extension.rs`) may reference `markdown::addons`, and only
            # through each add-on's root module.
            if not in_md_addons and md_sub == "addons":
                addon_name = segs[5] if len(segs) >= 6 else "*"
                sub_name = segs[6] if len(segs) >= 7 else None
                if rel not in (
                    "src/file_bench/viewers/markdown/mod.rs",
                    "src/file_bench/viewers/markdown/extension.rs",
                ):
                    key = f"addon-boundary {rel} -> addons/{addon_name}"
                    record(
                        "R8",
                        key,
                        f"[R8] {rel}: only `src/file_bench/viewers/markdown/{{mod,extension}}.rs` may install `markdown::addons::{addon_name}`",
                    )
                elif addon_name != "*" and sub_name and sub_name in addon_submodules(root, addon_name):
                    key = f"addon-boundary {rel} -> addons/{addon_name}/{sub_name}"
                    record(
                        "R8",
                        key,
                        f"[R8] {rel}: host reaches into `addons::{addon_name}::{sub_name}`; install through the add-on root module",
                    )

            # R4: `markdown/core/` -> no `features` or `composition`
            if in_md_core and md_sub in ("features", "composition"):
                target = (
                    f"features/{segs[5]}"
                    if md_sub == "features" and len(segs) >= 6
                    else md_sub
                )
                key = f"core-import {rel} -> {target}"
                record("R4", key, f"[R4] {rel}: markdown core imports `{target}`")

            # R5: `markdown/features/<a>/` -> no `features/<b>` (`b != a`) and no `composition`
            if in_md_features:
                if md_sub == "composition":
                    key = f"feature-import {rel} -> composition"
                    record("R5", key, f"[R5] {rel}: feature `{own_feature}` imports `composition`")
                elif md_sub == "features" and len(segs) >= 6 and segs[5] != own_feature:
                    target = f"features/{segs[5]}"
                    key = f"feature-import {rel} -> {target}"
                    record(
                        "R5",
                        key,
                        f"[R5] {rel}: feature `{own_feature}` imports sibling `{target}`",
                    )

            # R6: `markdown/shared/` -> no `markdown/{core, features, composition, platform, addons}`
            if in_md_shared and md_sub in ("core", "features", "composition", "platform", "addons"):
                target = (
                    f"features/{segs[5]}"
                    if md_sub == "features" and len(segs) >= 6
                    else md_sub
                )
                key = f"shared-import {rel} -> {target}"
                record("R6", key, f"[R6] {rel}: `markdown/shared/` imports `{target}`")

            # R7: `markdown/platform/` -> no `markdown/{features, composition}`
            if in_md_platform and md_sub in ("features", "composition"):
                target = (
                    f"features/{segs[5]}"
                    if md_sub == "features" and len(segs) >= 6
                    else md_sub
                )
                key = f"platform-import {rel} -> {target}"
                record("R7", key, f"[R7] {rel}: `markdown/platform/` imports `{target}`")

            # R8 (inside `markdown/addons/<a>/`):
            if in_md_addons:
                if md_sub in ("features", "composition", "platform", "shared"):
                    target = (
                        f"features/{segs[5]}"
                        if md_sub == "features" and len(segs) >= 6
                        else md_sub
                    )
                    key = f"addon-boundary {rel} -> {target}"
                    record("R8", key, f"[R8] {rel}: add-on `{own_addon}` imports `{target}`")
                elif md_sub == "addons" and len(segs) >= 6 and segs[5] != own_addon:
                    target = f"addons/{segs[5]}"
                    key = f"addon-boundary {rel} -> {target}"
                    record(
                        "R8",
                        key,
                        f"[R8] {rel}: add-on `{own_addon}` imports sibling `{target}`",
                    )
                elif md_sub == "core":
                    tail = tuple(segs[5:])
                    allowed = bool(tail) and any(
                        tail[: len(port)] == port for port in ADDON_CORE_PORTS
                    )
                    if not allowed:
                        sub_desc = "/".join(segs[5:7]) if len(segs) >= 6 else "root"
                        key = f"addon-boundary {rel} -> core/{sub_desc}"
                        record(
                            "R8",
                            key,
                            f"[R8] {rel}: add-on `{own_addon}` accesses unlisted core module `core::{sub_desc.replace('/', '::')}`",
                        )

    return violations


def run_self_tests() -> None:
    """Prove every rule R1-R15 catches a constructed violation and spares valid code."""
    cases = [
        (
            "R1",
            {
                "src/file_bench/engines/text/bad.rs": "use crate::file_bench::engines::view::EditorView;\n",
                "src/file_bench/engines/text/bad_fmt.rs": "fn f() { let _ = crate::file_bench::viewers::csv::Model; }\n",
            },
            {"R1"},
        ),
        (
            "R2",
            {
                "src/file_bench/engines/view/bad.rs": "use super::super::super::viewers::markdown::MarkdownExtension;\n",
            },
            {"R2"},
        ),
        (
            "R3",
            {
                # Font style words outside `actions!` / `EditIntent` must NOT trigger R3.
                "src/file_bench/engines/view/style.rs": "pub struct S { pub Italic: bool, pub Underline: bool }\n",
                "src/file_bench/engines/view/mod.rs": "actions!(puppy_editor, [MoveLeft, ToggleBold]);\n",
                "src/file_bench/engines/view/extension.rs": "pub enum EditIntent { Enter, Heading(u8), Quote }\n",
            },
            {"R3"},
        ),
        (
            "R4",
            {
                "src/file_bench/viewers/markdown/core/plans.rs": "use crate::file_bench::viewers::markdown::features::math::tex;\n",
            },
            {"R4"},
        ),
        (
            "R5",
            {
                "src/file_bench/viewers/markdown/features/callout/mod.rs": "use super::table::TableFeature;\n",
                "src/file_bench/viewers/markdown/features/callout/widget.rs": "use super::super::composition::FEATURES;\n",
            },
            {"R5"},
        ),
        (
            "R6",
            {
                "src/file_bench/viewers/markdown/shared/helper.rs": "use crate::file_bench::viewers::markdown::core::plans::Plan;\n",
            },
            {"R6"},
        ),
        (
            "R7",
            {
                "src/file_bench/viewers/markdown/platform/broker.rs": "use crate::file_bench::viewers::markdown::features::image::cache;\n",
            },
            {"R7"},
        ),
        (
            "R8-inside-addon",
            {
                "src/file_bench/viewers/markdown/addons/block_drag/mod.rs": (
                    "use crate::file_bench::viewers::markdown::core::commands::block_move;\n"
                    "use crate::file_bench::viewers::markdown::core::plans::Plan;\n"
                ),
            },
            {"R8"},
        ),
        (
            "R8-cross-addon-and-host",
            {
                "src/file_bench/viewers/markdown/mod.rs": (
                    "pub mod addons;\n"
                    "mod extension;\n"
                ),
                "src/file_bench/viewers/markdown/extension.rs": (
                    "use super::addons::block_drag::BlockDragAddon;\n"
                    "use super::addons::block_drag::internal::State;\n"
                ),
                "src/file_bench/viewers/markdown/addons/block_drag/mod.rs": "pub mod internal;\npub struct BlockDragAddon;\n",
                "src/file_bench/viewers/markdown/addons/block_drag/internal.rs": "pub struct State;\n",
                "src/file_bench/viewers/markdown/addons/other/mod.rs": "use super::block_drag::State;\n",
            },
            {"R8"},
        ),
        (
            "R9",
            {
                "src/file_bench/viewers/markdown/mod.rs": "pub mod core;\npub struct MarkdownExtension;\n",
                "src/app/caller.rs": (
                    "use crate::file_bench::viewers::markdown::MarkdownExtension;\n"
                    "use crate::file_bench::viewers::markdown::core::links::find_links;\n"
                ),
            },
            {"R9"},
        ),
        (
            "R10",
            {
                # `decorations/` and `core/widgets/` may reference `gpui`; `core/plans.rs`, `text/`,
                # and feature `model.rs` / `plan.rs` may not.
                "src/file_bench/viewers/markdown/core/decorations/mod.rs": "use gpui::*;\n",
                "src/file_bench/viewers/markdown/core/widgets/mod.rs": "use gpui::px;\n",
                "src/file_bench/viewers/markdown/core/plans.rs": "use gpui::px;\n",
                "src/file_bench/viewers/markdown/features/math/model.rs": "use gpui::Rgba;\n",
                "src/file_bench/viewers/markdown/features/math/plan.rs": "fn f() { let _ = gpui::px(1.); }\n",
                "src/file_bench/engines/text/rope.rs": "fn f() { let _ = gpui::px(1.0); }\n",
            },
            {"R10"},
        ),
        (
            "R11",
            {
                "src/file_bench/viewers/markdown/ok.rs": "// ok\n" * MAX_MARKDOWN_FILE_LINES,
                "src/file_bench/viewers/markdown/too_big.rs": "// big\n" * (MAX_MARKDOWN_FILE_LINES + 1),
                "src/file_bench/viewers/markdown/tests/big_test.rs": "// test\n" * (MAX_MARKDOWN_FILE_LINES + 50),
            },
            {"R11"},
        ),
        (
            "R12",
            {
                "src/file_bench/viewers/markdown/platform/brokers/assets/fetch.rs": "fn f() { let _ = reqwest::Client::new(); }\n",
                "src/file_bench/viewers/markdown/platform/policy/asset.rs": "fn f() { let _ = std::fs::metadata(\"a\"); }\n",
                "src/file_bench/viewers/markdown/features/html/mod.rs": (
                    "fn f() { let _ = std::fs::read(\"a\"); let _ = reqwest::Client::new(); let _ = std::process::Command::new(\"ls\"); }\n"
                ),
            },
            {"R12"},
        ),
        (
            "R13",
            {
                "src/file_bench/viewers/markdown/features/html/block/widget.rs": "use crate::file_bench::viewers::markdown::features::html::render::Surface;\n",
                "src/file_bench/viewers/markdown/composition/preview/mod.rs": "use crate::file_bench::viewers::markdown::features::html::render::Surface;\n",
                "src/file_bench/viewers/markdown/extension.rs": "use crate::file_bench::viewers::markdown::features::html::render::Surface;\n",
            },
            {"R13"},
        ),
        (
            "R14",
            {
                "src/file_bench/viewers/markdown/core/syntax/tree_inline.rs": "pub fn f() {}\n",
                "src/file_bench/viewers/markdown/core/syntax/incremental/patch.rs": "pub fn f() {}\n",
                "src/file_bench/viewers/markdown/core/syntax/footnotes.rs": "pub fn f() {}\n",
            },
            {"R14"},
        ),
        (
            "R15",
            {
                "src/file_bench/viewers/markdown/platform/policy/network.rs": (
                    "use std::net::ToSocketAddrs;\n"
                    "fn f() { let _ = (\"a\", 443).to_socket_addrs(); let _ = crate::platform::proxy::system; }\n"
                ),
                "src/file_bench/viewers/markdown/platform/policy/svg.rs": "fn f() { let _ = crate::platform::svg::rasterize_svg; }\n",
                "src/file_bench/viewers/markdown/platform/brokers/assets/decode.rs": (
                    "fn f() { let _ = crate::platform::svg::rasterize_svg; }\n"
                ),
                "src/file_bench/viewers/markdown/platform/brokers/assets/fetch.rs": (
                    "fn f() { let _ = (\"a\", 443).to_socket_addrs(); let _ = crate::platform::proxy::system; }\n"
                ),
            },
            {"R15"},
        ),
        (
            "R17",
            {
                "src/file_bench/engines/table/bad_host.rs": "use crate::file_bench::workbench::Pane;\n",
                "src/file_bench/engines/view/bad_viewer.rs": "use crate::file_bench::viewers::pdf::PdfSurface;\n",
                "src/file_bench/engines/view/ok_model.rs": "use crate::file_bench::document_session::models::ModelHandle;\n",
            },
            {"R17"},
        ),
        (
            "R16",
            {
                "src/file_bench/viewers/markdown/features/html/ok.rs": "fn f() { let _ = BlockLayout::auto(el); }\n",
                "src/file_bench/viewers/markdown/features/html/bad.rs": (
                    "fn f() { div().on_children_prepainted(|_, _, _| {}); }\n"
                ),
                "src/file_bench/engines/view/bad_prepaint.rs": (
                    "fn f() { div().on_children_prepainted(|_, window, _| { window.refresh(); }); }\n"
                ),
            },
            {"R16"},
        ),
    ]

    for label, files, expected_rules in cases:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            for rel_path, content in files.items():
                full = tmp_root / rel_path
                full.parent.mkdir(parents=True, exist_ok=True)
                full.write_text(content, encoding="utf-8")
            found = scan_repository(tmp_root)
            got_rules = {v.rule for v in found}
            if got_rules != expected_rules:
                raise AssertionError(
                    f"Self-test {label} expected rules {expected_rules}, got {got_rules}: "
                    f"{[v.key for v in found]}"
                )
            # Ensure valid files were spared.
            if label == "R3" and any("style.rs" in v.key for v in found):
                raise AssertionError(f"Self-test R3 falsely flagged font style file: {[v.key for v in found]}")
            if label == "R10":
                flagged_files = {v.key.split()[1] for v in found}
                expected_r10 = {
                    "src/file_bench/viewers/markdown/core/plans.rs",
                    "src/file_bench/viewers/markdown/features/math/model.rs",
                    "src/file_bench/viewers/markdown/features/math/plan.rs",
                    "src/file_bench/engines/text/rope.rs",
                }
                if flagged_files != expected_r10:
                    raise AssertionError(f"Self-test R10 unexpected files: {flagged_files}")
            if label == "R11":
                flagged_files = {v.key.split()[1] for v in found}
                if flagged_files != {"src/file_bench/viewers/markdown/too_big.rs"}:
                    raise AssertionError(f"Self-test R11 unexpected files: {flagged_files}")
            if label == "R12":
                flagged_files = {v.key.split()[1] for v in found}
                if flagged_files != {"src/file_bench/viewers/markdown/features/html/mod.rs"}:
                    raise AssertionError(f"Self-test R12 unexpected files: {flagged_files}")
            if label == "R13":
                flagged_files = {v.key.split()[1] for v in found}
                if flagged_files != {"src/file_bench/viewers/markdown/extension.rs"}:
                    raise AssertionError(f"Self-test R13 unexpected files: {flagged_files}")
            if label == "R14":
                flagged_files = {v.key.split()[1] for v in found}
                if flagged_files != {"src/file_bench/viewers/markdown/core/syntax/footnotes.rs"}:
                    raise AssertionError(f"Self-test R14 unexpected files: {flagged_files}")
            if label == "R15":
                flagged_files = {v.key.split()[1] for v in found}
                if flagged_files != {
                    "src/file_bench/viewers/markdown/platform/brokers/assets/decode.rs",
                    "src/file_bench/viewers/markdown/platform/brokers/assets/fetch.rs",
                }:
                    raise AssertionError(f"Self-test R15 unexpected files: {flagged_files}")
            if label == "R17":
                flagged_files = {v.key.split()[1] for v in found}
                if flagged_files != {
                    "src/file_bench/engines/table/bad_host.rs",
                    "src/file_bench/engines/view/bad_viewer.rs",
                }:
                    raise AssertionError(f"Self-test R17 unexpected files: {flagged_files}")
            if label == "R16":
                flagged_files = {v.key.split()[1] for v in found}
                if flagged_files != {
                    "src/file_bench/viewers/markdown/features/html/bad.rs",
                    "src/file_bench/engines/view/bad_prepaint.rs",
                }:
                    raise AssertionError(f"Self-test R16 unexpected files: {flagged_files}")

    # Also verify shrink-only baseline comparison (added fails, stale fails, prune shrinks).
    sample_v = Violation("R4", "core-import a.rs -> features/math", "[R4] a.rs")
    other_v = Violation("R5", "feature-import b.rs -> features/image", "[R5] b.rs")
    added, stale = diff_baseline(["core-import a.rs -> features/math"], [sample_v, other_v])
    assert [v.key for v in added] == ["feature-import b.rs -> features/image"] and not stale
    added, stale = diff_baseline(
        ["core-import a.rs -> features/math", "feature-import b.rs -> features/image"],
        [sample_v],
    )
    assert not added and stale == ["feature-import b.rs -> features/image"]

    print(f"Editor architecture self-tests passed ({len(cases)} scenarios covering R1-R17 + shrink-only baseline).")


def diff_baseline(
    baseline_keys: list[str],
    violations: list[Violation],
) -> tuple[list[Violation], list[str]]:
    by_key = {v.key: v for v in violations}
    current_keys = sorted(by_key)
    baseline_set = set(baseline_keys)
    current_set = set(current_keys)
    added = [by_key[k] for k in current_keys if k not in baseline_set]
    stale = [k for k in baseline_keys if k not in current_set]
    return added, stale


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prune", action="store_true", help=f"remove resolved entries from {BASELINE_REL}")
    parser.add_argument("--self-test", action="store_true", help="run built-in synthetic tests for R1-R17")
    args = parser.parse_args()

    if args.self_test:
        run_self_tests()
        return

    # Rules and baseline keys name files in the one logical src/ tree (source_view.py).
    real_root = Path(__file__).resolve().parents[1]
    root = source_view.view(real_root)
    baseline_file = real_root / BASELINE_REL
    violations = scan_repository(root)

    if not baseline_file.exists():
        sys.exit(f"Missing baseline {BASELINE_REL}")

    baseline_data = json.loads(baseline_file.read_text(encoding="utf-8"))
    baseline_keys = list(baseline_data.get("violations", []))
    added, stale = diff_baseline(baseline_keys, violations)
    current_set = {v.key for v in violations}

    if args.prune:
        if added:
            sys.exit(
                "Cannot --prune while new editor architecture violations exist:\n  "
                + "\n  ".join(v.message for v in added)
            )
        pruned_list = [k for k in baseline_keys if k in current_set]
        baseline_file.write_text(
            json.dumps({**baseline_data, "violations": pruned_list}, indent=2) + "\n",
            encoding="utf-8",
        )
        print(f"Pruned {len(stale)} resolved exemption(s) from {BASELINE_REL} ({len(pruned_list)} remaining).")
        return

    errors: list[str] = []
    if added:
        errors.append(
            "Editor architecture layering violation(s) introduced:\n  "
            + "\n  ".join(v.message for v in added)
        )
    if stale:
        errors.append(
            f"{BASELINE_REL} contains {len(stale)} stale exemption(s) that no longer violate "
            f"(run `python3 tools/check-editor-architecture.py --prune`):\n  "
            + "\n  ".join(stale)
        )
    if errors:
        sys.exit(source_view.physical("\n".join(errors), real_root))

    print(
        f"Editor architecture verified: R1-R17 checked, {len(current_set)} baseline exemption(s)"
    )


if __name__ == "__main__":
    main()
