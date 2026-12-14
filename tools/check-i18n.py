#!/usr/bin/env python3
"""CI gate preventing localization regressions across puppy-one-rust.

Checks:
1. Single native catalog source: `assets/native-locales/{locale}.json` exists
   for every `productionReady` locale in `assets/locales.json`, with no stray
   locale files (e.g. `zh-CN.json`) and no legacy monolithic `assets/native-locales.json`.
2. Strict 8-locale parity: every native catalog has the exact same key set as
   `en.json`, non-empty values, balanced ICU `{...}` braces, and identical ICU
   placeholder variable names.
3. CJK untranslated-English guard: multi-word strings in `zh-Hans`, `ja`, `ko`
   must not remain identical to English (outside an explicit proper-noun allowlist).
4. Zero inline catalog walls: `src/localization.rs` must not re-introduce
   `const *_MESSAGES` embedded JSON blocks.
5. Hardcoded English UI guard: production Rust UI code must not pass bare
   English literals to `MenuItem::new` / `MenuItem::action` / `MenuItem::os_action` /
   `Dialog::title` / `.label(...)` / `.placeholder(...)`.
"""
from __future__ import annotations

import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
# The Rust sources as one logical src/ tree (see source_view.py).
import source_view  # noqa: E402
SOURCES = source_view.view(ROOT)
LOCALES_MANIFEST = ROOT / "assets/locales.json"
NATIVE_DIR = ROOT / "assets/native-locales"
LEGACY_MONOLITH = ROOT / "assets/native-locales.json"
LOCALIZATION_RS = SOURCES / "src/localization.rs"

CJK_LOCALES = {"zh-Hans", "ja", "ko"}
CJK_PROPER_NOUN_ALLOWLIST = {
    "Cloud Computer",
    "PuppyOne",
}

UI_HARDCODED_PAT = re.compile(
    r'(?:MenuItem::new|MenuItem::action|MenuItem::os_action|Dialog::new\([^)]*\)\.title|\.title|\.label|\.placeholder)\(\s*"([A-Z][A-Za-z0-9 /\-\.\u2026]{2,})"\s*\)'
)
EXCLUDED_UI_PARTS = ("/tests/", "tests.rs", "test_support.rs", "/lab/", "src/lab", "src/ui/gallery.rs")


def extract_icu_vars(pattern: str) -> set[str]:
    vars_found: set[str] = set()
    i = 0
    n = len(pattern)
    while i < n:
        ch = pattern[i]
        if ch == "{":
            depth = 1
            j = i + 1
            while j < n and depth > 0:
                if pattern[j] == "{":
                    depth += 1
                elif pattern[j] == "}":
                    depth -= 1
                j += 1
            if depth != 0:
                raise ValueError(f"unclosed '{{' in {pattern!r}")
            inner = pattern[i + 1 : j - 1]
            parts = inner.split(",", 2)
            name = parts[0].strip()
            if not name:
                raise ValueError(f"empty placeholder in {pattern!r}")
            vars_found.add(name)
            if len(parts) == 3:
                body = parts[2]
                k = 0
                while k < len(body):
                    if body[k] == "{":
                        d2 = 1
                        m = k + 1
                        while m < len(body) and d2 > 0:
                            if body[m] == "{":
                                d2 += 1
                            elif body[m] == "}":
                                d2 -= 1
                            m += 1
                        if d2 != 0:
                            raise ValueError(f"unclosed nested '{{' in {pattern!r}")
                        vars_found |= extract_icu_vars(body[k + 1 : m - 1])
                        k = m
                    else:
                        k += 1
            i = j
        elif ch == "}":
            raise ValueError(f"stray '}}' in {pattern!r}")
        else:
            i += 1
    return vars_found


def main() -> int:
    errors: list[str] = []

    if LEGACY_MONOLITH.exists():
        errors.append(
            "legacy assets/native-locales.json still exists; use assets/native-locales/{locale}.json only"
        )

    manifest = json.loads(LOCALES_MANIFEST.read_text(encoding="utf-8"))
    prod_locales = [
        entry["locale"]
        for entry in manifest["locales"]
        if entry.get("productionReady") is True
    ]
    prod_set = set(prod_locales)

    if not NATIVE_DIR.is_dir():
        errors.append(f"missing directory: {NATIVE_DIR}")
        prod_files: set[str] = set()
    else:
        prod_files = {p.stem for p in NATIVE_DIR.glob("*.json")}
        for stray in sorted(prod_files - prod_set):
            errors.append(
                f"stray native locale file assets/native-locales/{stray}.json (allowed: {prod_locales})"
            )
        for missing in sorted(prod_set - prod_files):
            errors.append(f"missing native locale file assets/native-locales/{missing}.json")

    catalogs: dict[str, dict[str, str]] = {}
    for code in prod_locales:
        path = NATIVE_DIR / f"{code}.json"
        if not path.exists():
            continue
        data = json.loads(path.read_text(encoding="utf-8"))
        if not isinstance(data, dict):
            errors.append(f"{path.name}: expected flat JSON object")
            continue
        catalogs[code] = data

    if "en" in catalogs:
        en_cat = catalogs["en"]
        en_keys = set(en_cat.keys())
        en_vars: dict[str, set[str]] = {}
        for k, v in en_cat.items():
            if not isinstance(v, str) or not v.strip():
                errors.append(f"en.json::{k}: empty or non-string value")
                continue
            try:
                en_vars[k] = extract_icu_vars(v)
            except ValueError as exc:
                errors.append(f"en.json::{k}: {exc}")

        for code in prod_locales:
            if code == "en" or code not in catalogs:
                continue
            cat = catalogs[code]
            keys = set(cat.keys())
            for k in sorted(en_keys - keys):
                errors.append(f"{code}.json missing key: {k}")
            for k in sorted(keys - en_keys):
                errors.append(f"{code}.json extra unknown key: {k}")
            for k in sorted(en_keys & keys):
                v = cat[k]
                if not isinstance(v, str) or not v.strip():
                    errors.append(f"{code}.json::{k}: empty or non-string value")
                    continue
                try:
                    vs = extract_icu_vars(v)
                except ValueError as exc:
                    errors.append(f"{code}.json::{k}: {exc}")
                    continue
                if k in en_vars and vs != en_vars[k]:
                    errors.append(
                        f"{code}.json::{k}: ICU vars {sorted(vs)} != en {sorted(en_vars[k])}"
                    )
                if (
                    code in CJK_LOCALES
                    and v == en_cat[k]
                    and " " in v
                    and len(v) > 6
                    and v not in CJK_PROPER_NOUN_ALLOWLIST
                ):
                    errors.append(
                        f"{code}.json::{k}: multi-word string appears untranslated English: {v!r}"
                    )

    loc_src = LOCALIZATION_RS.read_text(encoding="utf-8")
    inline_blocks = re.findall(r"const (\w+_MESSAGES)\s*:", loc_src)
    for block in inline_blocks:
        errors.append(
            f"src/localization.rs defines inline catalog `{block}`; place native copy in assets/native-locales/{{locale}}.json"
        )

    for rs in sorted((SOURCES / "src").rglob("*.rs")):
        rel = str(rs.relative_to(ROOT)).replace("\\", "/")
        if any(part in rel for part in EXCLUDED_UI_PARTS):
            continue
        text = rs.read_text(encoding="utf-8", errors="ignore")
        cut = text.find("#[cfg(test)]")
        prod_text = text[:cut] if cut != -1 else text
        for match in UI_HARDCODED_PAT.finditer(prod_text):
            literal = match.group(1)
            if "." in literal or "_" in literal:
                continue
            line_no = prod_text.count("\n", 0, match.start()) + 1
            errors.append(
                f"{rel}:{line_no}: hardcoded English UI literal {literal!r}; use localization::t/tf/t_key"
            )

    if errors:
        print(f"i18n check FAILED ({len(errors)} issue(s)):", file=sys.stderr)
        for err in errors[:50]:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(
        f"i18n check passed: {len(prod_locales)} locales x {len(catalogs.get('en', {}))} native keys, 0 inline blocks, 0 hardcoded UI literals"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
