#!/usr/bin/env python3
"""Extract and verify Desktop/Mobile Rust Cloud API usage against backend OpenAPI.

Modes:
  --generate                Extract Cloud API usage from client/, shared/rust/, desktop/, mobile/bridge/
                            and write contracts/cloud-api-usage.json (or --output).
  --check-manifest          Fail if the committed manifest differs from what the source
                            code currently calls.
  --openapi URL_OR_PATH     Verify every HTTP endpoint in the manifest (or freshly
                            extracted with --from-source) exists in the target OpenAPI
                            document (method + path template).

Only Python standard library modules are used so this runs in fast-gate and release jobs
without extra dependencies.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path
from typing import Iterable

REPO_ROOT = Path(__file__).resolve().parents[1]
DEFAULT_MANIFEST = REPO_ROOT / "contracts" / "cloud-api-usage.json"
DEFAULT_SCAN_ROOTS = ("client", "shared/rust", "agent", "server", "desktop", "mobile/bridge")
HTTP_METHODS = frozenset({"GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"})
API_PREFIX = "/api/v1"

# Directories and filename patterns that only contain tests, fixtures, or dev mocks.
EXCLUDED_DIR_PARTS = frozenset({"tests", "dev", "fixtures", "target"})
EXCLUDED_FILE_SUFFIXES = ("_tests.rs", "_test.rs", "tests.rs", "test_support.rs", "fixtures.rs")
EXCLUDED_FILE_PREFIXES = ("fake_",)

# Recognized PuppyOne Cloud API top-level path segments (after optional /api/v1).
CLOUD_ROOT_SEGMENTS = frozenset(
    {
        "access",
        "activity",
        "agent-config",
        "agent-links",
        "agents",
        "ai",
        "auth",
        "billing",
        "chat-apps",
        "content",
        "hosts",
        "imports",
        "ingest",
        "mcp",
        "mcp-endpoints",
        "nodes",
        "oauth",
        "organizations",
        "projects",
        "publishes",
        "sandbox-endpoints",
        "synchronize",
        "templates",
        "tools",
        "upload",
    }
)


@dataclass(frozen=True)
class CallSite:
    method: str
    path: str
    file: str
    line: int
    transport: str = "http"  # "http" or "websocket"


@dataclass
class ContractCheckResult:
    missing: list[dict] = field(default_factory=list)
    matched: list[dict] = field(default_factory=list)

    @property
    def ok(self) -> bool:
        return not self.missing


def strip_rust_comments(source: str) -> str:
    """Replace comments with spaces/newlines while preserving line numbers and strings."""
    out: list[str] = []
    i = 0
    n = len(source)
    while i < n:
        ch = source[i]
        # Raw string literal: r#"..."# or r"..."
        if ch == "r" and (i == 0 or not (source[i - 1].isalnum() or source[i - 1] == "_")):
            j = i + 1
            while j < n and source[j] == "#":
                j += 1
            if j < n and source[j] == '"':
                hashes = j - (i + 1)
                closing = '"' + "#" * hashes
                end = source.find(closing, j + 1)
                if end == -1:
                    out.append(source[i:])
                    break
                out.append(source[i : end + len(closing)])
                i = end + len(closing)
                continue
        # Normal string literal
        if ch == '"':
            j = i + 1
            while j < n:
                if source[j] == "\\":
                    j += 2
                    continue
                if source[j] == '"':
                    j += 1
                    break
                j += 1
            out.append(source[i:j])
            i = j
            continue
        # Line comment
        if ch == "/" and i + 1 < n and source[i + 1] == "/":
            j = source.find("\n", i)
            if j == -1:
                break
            out.append(" " * (j - i))
            i = j
            continue
        # Nested block comment
        if ch == "/" and i + 1 < n and source[i + 1] == "*":
            depth = 1
            j = i + 2
            while j < n and depth > 0:
                if source[j : j + 2] == "/*":
                    depth += 1
                    j += 2
                elif source[j : j + 2] == "*/":
                    depth -= 1
                    j += 2
                else:
                    out.append("\n" if source[j] == "\n" else " ")
                    j += 1
            i = j
            continue
        out.append(ch)
        i += 1
    return "".join(out)


def strip_cfg_test_items(source: str) -> str:
    """Blank out #[cfg(test)] items while keeping line numbers intact."""
    if re.search(r"^\s*#!\[cfg\(test\)\]", source, re.MULTILINE):
        return ""
    pattern = re.compile(r"#\[cfg\([^\]]*\btest\b[^\]]*\)\]")
    chars = list(source)
    n = len(chars)
    pos = 0
    while True:
        match = pattern.search(source, pos)
        if not match:
            break
        start = match.start()
        i = match.end()
        # Skip subsequent attributes and whitespace until the item opens a block or ends with ';'.
        while i < n and chars[i] in " \t\r\n":
            i += 1
        while i < n and source[i : i + 2] == "#[":
            close_attr = source.find("]", i + 2)
            if close_attr == -1:
                break
            i = close_attr + 1
            while i < n and chars[i] in " \t\r\n":
                i += 1
        # A conditional struct field (or its initializer) is comma-delimited.
        # Looking for a block/semicolon here would consume the next impl and
        # silently drop production calls from the API manifest.
        if re.match(r"(?:pub(?:\([^)]*\))?\s+)?\w+\s*:(?!:)", source[i:]):
            pos = i
            continue
        # Find the first '{' or ';' belonging to this item.
        brace_start = -1
        semi_end = -1
        j = i
        while j < n:
            if source[j] == "{":
                brace_start = j
                break
            if source[j] == ";":
                semi_end = j + 1
                break
            j += 1
        if semi_end != -1:
            end = semi_end
        elif brace_start != -1:
            depth = 0
            k = brace_start
            in_str = False
            while k < n:
                c = source[k]
                if in_str:
                    if c == "\\":
                        k += 2
                        continue
                    if c == '"':
                        in_str = False
                else:
                    if c == '"':
                        in_str = True
                    elif c == "{":
                        depth += 1
                    elif c == "}":
                        depth -= 1
                        if depth == 0:
                            k += 1
                            break
                k += 1
            end = k
        else:
            end = n
        for idx in range(start, end):
            if chars[idx] != "\n":
                chars[idx] = " "
        pos = end
    return "".join(chars)


def line_number_at(source: str, offset: int) -> int:
    return source.count("\n", 0, offset) + 1


def find_matching_delim(text: str, open_idx: int, open_ch: str, close_ch: str) -> int:
    """Return index of matching closing delimiter, or -1 if unmatched."""
    depth = 0
    i = open_idx
    n = len(text)
    in_str = False
    while i < n:
        c = text[i]
        if in_str:
            if c == "\\":
                i += 2
                continue
            if c == '"':
                in_str = False
        else:
            if c == '"':
                in_str = True
            elif c == open_ch:
                depth += 1
            elif c == close_ch:
                depth -= 1
                if depth == 0:
                    return i
        i += 1
    return -1


def split_top_level_args(arg_text: str) -> list[str]:
    """Split comma-separated Rust arguments respecting strings and nested delimiters."""
    args: list[str] = []
    start = 0
    depth_paren = 0
    depth_brace = 0
    depth_bracket = 0
    in_str = False
    i = 0
    n = len(arg_text)
    while i < n:
        c = arg_text[i]
        if in_str:
            if c == "\\":
                i += 2
                continue
            if c == '"':
                in_str = False
        else:
            if c == '"':
                in_str = True
            elif c == "(":
                depth_paren += 1
            elif c == ")":
                depth_paren -= 1
            elif c == "{":
                depth_brace += 1
            elif c == "}":
                depth_brace -= 1
            elif c == "[":
                depth_bracket += 1
            elif c == "]":
                depth_bracket -= 1
            elif c == "," and depth_paren == 0 and depth_brace == 0 and depth_bracket == 0:
                args.append(arg_text[start:i].strip())
                start = i + 1
        i += 1
    tail = arg_text[start:].strip()
    if tail:
        args.append(tail)
    return args


def normalize_api_path(raw: str) -> str | None:
    """Canonicalize an extracted Cloud API path to /api/v1/... with {param} placeholders."""
    path = raw.strip()
    if not path:
        return None
    # Strip query string if embedded in the path template.
    if "?" in path:
        path = path.split("?", 1)[0]
    # Remove any leading base variable interpolation like "{}/hosts/..." or "{base}/hosts/...".
    path = re.sub(r"^\{[^}]*\}(?=/)", "", path)
    if not path.startswith("/"):
        return None
    # Replace format placeholders ({}, {id}, {project_id:?}, etc.) with {param}.
    path = re.sub(r"\{[^}]*\}", "{param}", path)
    # Collapse accidental double slashes.
    path = re.sub(r"/{2,}", "/", path)
    # Strip /api/v1 prefix temporarily to verify root segment.
    without_prefix = path[len(API_PREFIX) :] if path.startswith(API_PREFIX + "/") or path == API_PREFIX else path
    if not without_prefix.startswith("/"):
        return None
    first_seg = without_prefix.lstrip("/").split("/", 1)[0]
    if first_seg not in CLOUD_ROOT_SEGMENTS:
        return None
    return API_PREFIX + without_prefix


def canonical_match_path(path: str) -> str:
    """Normalize parameter names to {} for path-template comparison with OpenAPI."""
    return re.sub(r"\{[^}]+\}", "{}", path)


def _extract_string_literals(expr: str) -> list[str]:
    """Extract literal string values from a simple Rust expression (or if/else of literals)."""
    expr = expr.strip()
    # Direct string literal (optionally followed by .into() / .to_owned() / .to_string())
    m = re.fullmatch(r'"([^"]*)"(?:\.(?:into|to_owned|to_string)\(\))?', expr)
    if m:
        return [m.group(1)]
    # Simple ternary: if cond { "a" } else { "b" }
    m = re.fullmatch(
        r'if\s+[^{]+\{\s*"([^"]*)"\s*\}\s*else\s*\{\s*"([^"]*)"\s*\}',
        expr,
        re.DOTALL,
    )
    if m:
        return [m.group(1), m.group(2)]
    return []


def _parse_local_bindings(
    scope_text: str,
    helpers: dict[str, str],
) -> dict[str, list[str]]:
    """Collect simple `let name = ...;` string/path expressions in a function or block."""
    bindings: dict[str, list[str]] = {}
    # Match `let [mut] <ident> [: Type] = <expr>;`
    let_pat = re.compile(r"\blet\s+(?:mut\s+)?([a-zA-Z_][a-zA-Z0-9_]*)(?:\s*:\s*[^=]+)?\s*=")
    pos = 0
    while True:
        m = let_pat.search(scope_text, pos)
        if not m:
            break
        name = m.group(1)
        rhs_start = m.end()
        # Scan to terminating semicolon at depth 0.
        depth_p = depth_b = depth_k = 0
        in_str = False
        i = rhs_start
        n = len(scope_text)
        while i < n:
            c = scope_text[i]
            if in_str:
                if c == "\\":
                    i += 2
                    continue
                if c == '"':
                    in_str = False
            else:
                if c == '"':
                    in_str = True
                elif c == "(":
                    depth_p += 1
                elif c == ")":
                    depth_p -= 1
                elif c == "{":
                    depth_b += 1
                elif c == "}":
                    depth_b -= 1
                elif c == "[":
                    depth_k += 1
                elif c == "]":
                    depth_k -= 1
                elif c == ";" and depth_p == 0 and depth_b == 0 and depth_k == 0:
                    break
            i += 1
        rhs = scope_text[rhs_start:i].strip()
        pos = i + 1
        resolved = resolve_path_expr(rhs, bindings, helpers)
        if resolved:
            bindings[name] = resolved
        else:
            lits = _extract_string_literals(rhs)
            if lits:
                bindings[name] = lits
    return bindings


def _parse_file_helpers(source: str) -> dict[str, str]:
    """Detect file-local path helper functions like `fn base(...) -> Result<String> { Ok(format!(...)) }`."""
    helpers: dict[str, str] = {}
    fn_pat = re.compile(r"\bfn\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*\(([^)]*)\)[^{;]*\{")
    for m in fn_pat.finditer(source):
        name = m.group(1)
        params = m.group(2)
        open_brace = m.end() - 1
        close_brace = find_matching_delim(source, open_brace, "{", "}")
        if close_brace == -1:
            continue
        body = source[open_brace + 1 : close_brace]
        # Helper like `fn base(project: &str) -> Result<String> { Ok(format!("/projects/{}/chat-apps", ...)) }`
        if name == "base":
            fm = re.search(r'format!\s*\(\s*"(/[^"]+)"', body)
            if fm:
                helpers["Self::base"] = re.sub(r"\{[^}]*\}", "{param}", fm.group(1))
        # Helper like `fn path(org: &str, suffix: &str) -> Result<String> { Ok(format!("/billing/organizations/{}/{suffix}", ...)) }`
        if name == "path" and "suffix" in params:
            fm = re.search(r'format!\s*\(\s*"(/[^"]+\{suffix\}[^"]*)"', body)
            if fm:
                helpers["Self::path"] = fm.group(1)
        # Helper like `pub fn endpoint(&self, suffix: &str, ...) { ... path: format!("/projects/{}/workbench{suffix}", ...) }`
        if name == "endpoint" and "suffix" in params:
            fm = re.search(r'path:\s*format!\s*\(\s*"(/[^"]+\{suffix\}[^"]*)"', body)
            if fm:
                helpers["self.endpoint"] = fm.group(1)
    return helpers


def resolve_path_expr(
    expr: str,
    local_vars: dict[str, list[str]],
    helpers: dict[str, str],
) -> list[str]:
    """Resolve a Rust expression representing an API path into one or more raw path templates."""
    expr = expr.strip()
    if expr.startswith("&"):
        expr = expr[1:].strip()
    # Unwrap trailing `?`, `.into()`, `.to_owned()`, `.to_string()`
    expr = re.sub(r"(?:\?|\.(?:into|to_owned|to_string)\(\))+$", "", expr).strip()

    # 1. Exact string literal
    m = re.fullmatch(r'"([^"]+)"', expr)
    if m:
        return [m.group(1)]

    # 2. Local variable reference
    if re.fullmatch(r"[a-zA-Z_][a-zA-Z0-9_]*", expr):
        return list(local_vars.get(expr, []))

    # 3. Self::base(...)
    if expr.startswith("Self::base(") and "Self::base" in helpers:
        return [helpers["Self::base"]]

    # 4. Self::path(org, suffix_expr)
    if expr.startswith("Self::path(") and "Self::path" in helpers:
        open_p = expr.find("(")
        close_p = find_matching_delim(expr, open_p, "(", ")")
        if close_p != -1:
            args = split_top_level_args(expr[open_p + 1 : close_p])
            if len(args) >= 2:
                suffix_expr = args[1]
                suffixes = resolve_path_expr(suffix_expr, local_vars, helpers)
                if not suffixes:
                    suffixes = _extract_string_literals(suffix_expr)
                template = helpers["Self::path"]
                out = []
                for sfx in suffixes:
                    candidate = template.replace("{suffix}", sfx)
                    out.append(re.sub(r"\{[^}]*\}", "{param}", candidate))
                return out

    # 5. format!(...)
    if expr.startswith("format!("):
        open_p = expr.find("(")
        close_p = find_matching_delim(expr, open_p, "(", ")")
        if close_p != -1:
            args = split_top_level_args(expr[open_p + 1 : close_p])
            if args:
                fmt_m = re.fullmatch(r'"([^"]*)"', args[0].strip())
                if fmt_m:
                    fmt = fmt_m.group(1)
                    # Check if first placeholder is Self::base(...)
                    if fmt.startswith("{}/") and len(args) >= 2 and args[1].strip().startswith("Self::base(") and "Self::base" in helpers:
                        rest = fmt[len("{}") :]
                        return [helpers["Self::base"] + re.sub(r"\{[^}]*\}", "{param}", rest)]
                    # Check if format references a named local variable like {suffix} or {path}
                    named_vars = re.findall(r"\{([a-zA-Z_][a-zA-Z0-9_]*)\}", fmt)
                    expanded = [fmt]
                    for vname in named_vars:
                        if vname in local_vars and all(
                            not v.startswith("/") for v in local_vars[vname]
                        ):
                            next_expanded = []
                            for cur in expanded:
                                for val in local_vars[vname]:
                                    next_expanded.append(cur.replace("{" + vname + "}", val))
                            expanded = next_expanded
                    return [re.sub(r"\{[^}]*\}", "{param}", item) for item in expanded]

    return []


def parse_method_expr(expr: str) -> str | None:
    expr = expr.strip()
    m = re.search(r"\bMethod::(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS)\b", expr)
    if m:
        return m.group(1)
    m = re.fullmatch(r'"(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS)"', expr)
    if m:
        return m.group(1)
    return None


def _extract_functions(source: str) -> list[tuple[str, str, int, str]]:
    """Return list of (fn_name, params, body_offset, body_text) for each function in source."""
    fns: list[tuple[str, str, int, str]] = []
    fn_pat = re.compile(r"\bfn\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*(?:<[^>]*>)?\s*\(([^)]*)\)[^{;]*\{")
    for m in fn_pat.finditer(source):
        open_brace = m.end() - 1
        close_brace = find_matching_delim(source, open_brace, "{", "}")
        if close_brace == -1:
            continue
        fns.append((m.group(1), m.group(2), open_brace + 1, source[open_brace + 1 : close_brace]))
    return fns


# Fast prefilter: any Rust file that makes a Cloud API call contains at least one of these tokens.
RUST_FILE_HINTS = (
    "ApiRequest",
    "api_url",
    "Method::",
    ".public(",
    ".endpoint(",
    "RemoteChatRecords",
    ".deployment",
    ".api(",
    "person",
    "/api/v1/",
    "Self::base(",
    "Self::path(",
)


def extract_from_rust_file(file_path: Path, rel_path: str) -> list[CallSite]:
    """Extract Cloud API HTTP and WebSocket call sites from a single Rust source file."""
    raw = file_path.read_text(encoding="utf-8", errors="ignore")
    if not any(hint in raw for hint in RUST_FILE_HINTS):
        return []
    clean = strip_cfg_test_items(strip_rust_comments(raw))
    if not clean.strip():
        return []

    helpers = _parse_file_helpers(clean)
    calls: list[CallSite] = []

    # Detect local wrapper methods in this file:
    # - `fn get(&self, path: String)` wrapping `self.send(Method::GET, path, ...)`
    has_get_wrapper = bool(
        re.search(r"\bfn\s+get\s*\(&self,\s*path\b[^{]*\{[^}]*Method::GET", clean, re.DOTALL)
    )
    # - `fn request(..., method: Method, ...)` wrapping `ApiRequest { method, path: format!(...) }`
    #   (used in client/src/cloud_access/workbench/opening.rs)
    param_method_wrappers: dict[str, list[str]] = {}
    for fn_name, params, _, body in _extract_functions(clean):
        if re.search(r"\bmethod\s*:\s*(?:reqwest::)?Method\b", params):
            m_req = re.search(r"\bApiRequest\s*\{", body)
            if m_req:
                end_b = find_matching_delim(body, m_req.end() - 1, "{", "}")
                if end_b != -1:
                    struct_body = body[m_req.end() : end_b]
                    pm = re.search(r"\bpath\s*:\s*([^,\n]+(?:\([^)]*\))?)", struct_body)
                    if pm:
                        paths = resolve_path_expr(pm.group(1), {}, helpers)
                        if paths:
                            param_method_wrappers[fn_name] = paths

    # Check if this file is RemoteChatRecords (uses `self.call(reqwest::Method::X, vec![...], ...)`
    # against a base URL `.../hosts/devices/<device>/chat-records`).
    is_remote_chat_records = "struct RemoteChatRecords" in clean and "chat-records" in raw

    def add(method: str, raw_path: str, offset: int, transport: str = "http") -> None:
        norm = normalize_api_path(raw_path)
        if not norm:
            return
        calls.append(
            CallSite(
                method=method.upper(),
                path=norm,
                file=rel_path,
                line=line_number_at(clean, offset),
                transport=transport,
            )
        )

    for fn_name, _params, body_offset, body in _extract_functions(clean):
        local_vars = _parse_local_bindings(body, helpers)

        # The Host publishes via the person bridge, not the Client's ApiRequest.
        for m in re.finditer(r'\bself\.api\(\s*"([A-Z]+)"\s*,\s*"(/hosts/[^"\n]+)"', body):
            if m.group(1) in HTTP_METHODS:
                add(m.group(1), m.group(2), body_offset + m.start())

        # Pattern 1: ApiRequest { ... } (supports Rust field shorthand like `path,`)
        for m in re.finditer(r"\bApiRequest\s*\{", body):
            end_b = find_matching_delim(body, m.end() - 1, "{", "}")
            if end_b == -1:
                continue
            fields = split_top_level_args(body[m.end() : end_b])
            method_val: str | None = None
            path_expr: str | None = None
            for fld in fields:
                fld = fld.strip()
                if not fld or fld.startswith(".."):
                    continue
                if ":" in fld:
                    k, v = fld.split(":", 1)
                    k = k.strip()
                    v = v.strip()
                else:
                    k = fld
                    v = fld
                if k == "method":
                    method_val = parse_method_expr(v)
                elif k == "path":
                    path_expr = v
            if method_val and path_expr:
                for p in resolve_path_expr(path_expr, local_vars, helpers):
                    add(method_val, p, body_offset + m.start())

        # Pattern 2: self.send(Method::X, path, ...), self.call(Method::X, path, ...),
        #            request(reqwest::Method::X, path, ...), gateway.request(binding, Method::X, path, ...),
        #            person.api("METHOD", path, ...) — supporting multiline `.` chains.
        call_pat = re.compile(
            r"(?:self\s*\.\s*(?:send|call)|(?:\b\w+\s*\.\s*)?request|\bperson\s*\.\s*api)\s*\("
        )
        for m in call_pat.finditer(body):
            open_p = m.end() - 1
            close_p = find_matching_delim(body, open_p, "(", ")")
            if close_p == -1:
                continue
            args = split_top_level_args(body[open_p + 1 : close_p])
            if not args:
                continue
            # Special case: RemoteChatRecords::call(Method::X, vec!["sessions".into(), ...], ...)
            if is_remote_chat_records and re.match(r"self\s*\.\s*call\b", m.group(0)) and len(args) >= 2:
                method_val = parse_method_expr(args[0])
                vec_m = re.match(r"vec!\s*\[(.*)\]$", args[1].strip(), re.DOTALL)
                if method_val and vec_m:
                    elems = split_top_level_args(vec_m.group(1))
                    segs: list[str] = []
                    for el in elems:
                        lit = _extract_string_literals(el)
                        segs.append(lit[0] if lit else "{param}")
                    if segs:
                        raw_p = "/hosts/devices/{param}/chat-records/" + "/".join(segs)
                        add(method_val, raw_p, body_offset + m.start())
                    continue

            # Find method arg at index 0 or index 1 (for gateway.request(binding, Method::X, path, ...))
            method_idx = None
            method_val = None
            for idx in (0, 1):
                if idx < len(args):
                    mv = parse_method_expr(args[idx])
                    if mv:
                        method_idx = idx
                        method_val = mv
                        break
            if method_val is not None and method_idx is not None and method_idx + 1 < len(args):
                for p in resolve_path_expr(args[method_idx + 1], local_vars, helpers):
                    add(method_val, p, body_offset + m.start())

        # Pattern 3: self.get(path) when file defines fn get(&self, path) -> self.send(Method::GET, ...)
        if has_get_wrapper:
            for m in re.finditer(r"\bself\.get\s*\(", body):
                open_p = m.end() - 1
                close_p = find_matching_delim(body, open_p, "(", ")")
                if close_p == -1:
                    continue
                args = split_top_level_args(body[open_p + 1 : close_p])
                if args:
                    for p in resolve_path_expr(args[0], local_vars, helpers):
                        add("GET", p, body_offset + m.start())

        # Pattern 4: .endpoint(suffix, ..., Method::X, ...)
        if "self.endpoint" in helpers or ".endpoint(" in body:
            tmpl = helpers.get("self.endpoint", "/projects/{param}/workbench{suffix}")
            for m in re.finditer(r"\.endpoint\s*\(", body):
                open_p = m.end() - 1
                close_p = find_matching_delim(body, open_p, "(", ")")
                if close_p == -1:
                    continue
                args = split_top_level_args(body[open_p + 1 : close_p])
                if len(args) >= 3:
                    sfxs = _extract_string_literals(args[0])
                    mv = parse_method_expr(args[2])
                    if sfxs and mv:
                        for sfx in sfxs:
                            add(mv, tmpl.replace("{suffix}", sfx), body_offset + m.start())

        # Pattern 5: .public("/ai/catalog")
        for m in re.finditer(r"\.public\s*\(", body):
            open_p = m.end() - 1
            close_p = find_matching_delim(body, open_p, "(", ")")
            if close_p == -1:
                continue
            args = split_top_level_args(body[open_p + 1 : close_p])
            if args:
                for p in resolve_path_expr(args[0], local_vars, helpers):
                    add("GET", p, body_offset + m.start())

        # Pattern 6: calls to file-local method-parameterized wrapper (e.g. opening.rs `request(..., Method::GET, ...)`)
        for wrapper_name, wrapper_paths in param_method_wrappers.items():
            if fn_name == wrapper_name:
                continue
            for m in re.finditer(rf"\b{re.escape(wrapper_name)}\s*\(", body):
                open_p = m.end() - 1
                close_p = find_matching_delim(body, open_p, "(", ")")
                if close_p == -1:
                    continue
                for arg in split_top_level_args(body[open_p + 1 : close_p]):
                    mv = parse_method_expr(arg)
                    if mv:
                        for wp in wrapper_paths:
                            add(mv, wp, body_offset + m.start())

        # Pattern 7: env.api_url(path, ...) / binding.environment.api_url(path, ...)
        for m in re.finditer(r"\.api_url\s*\(", body):
            open_p = m.end() - 1
            close_p = find_matching_delim(body, open_p, "(", ")")
            if close_p == -1:
                continue
            args = split_top_level_args(body[open_p + 1 : close_p])
            if not args:
                continue
            paths = resolve_path_expr(args[0], local_vars, helpers)
            if not paths:
                continue
            # Inspect following snippet in the same function to determine HTTP method vs WebSocket.
            after = body[close_p : close_p + 300]
            if (
                "websocket" in after.lower()
                or "wss" in after.lower()
                or "screen_stream" in fn_name
                or "screen_signal" in fn_name
                or "ws" in fn_name
                or any(p.endswith(("/screen/stream", "/screen/signal", "/tunnel", "/connect")) for p in paths)
            ):
                for p in paths:
                    add("WS", p, body_offset + m.start(), transport="websocket")
                continue
            http_m = re.search(r"\.(get|post|put|patch|delete)\s*\(", after)
            if http_m:
                for p in paths:
                    add(http_m.group(1).upper(), p, body_offset + m.start())

        # Pattern 8: Direct reqwest client `.get(url_expr)` / `.post(url_expr)` against PuppyOne API base
        for m in re.finditer(r"\.(get|post|put|patch|delete)\s*\(", body):
            http_method = m.group(1).upper()
            open_p = m.end() - 1
            close_p = find_matching_delim(body, open_p, "(", ")")
            if close_p == -1:
                continue
            args = split_top_level_args(body[open_p + 1 : close_p])
            if not args:
                continue
            url_arg = args[0].strip()
            # Only treat as PuppyOne Cloud API if URL is built from deployment/api/environment (not local LM Studio/Ollama)
            raw_candidates: list[str] = []
            if "format!(" in url_arg and any(k in url_arg for k in ("self.deployment", ".api()", "api_base")):
                raw_candidates = resolve_path_expr(url_arg, local_vars, helpers)
            elif url_arg.lstrip("&") in local_vars:
                # Check that the binding itself came from `.api()` or `deployment`
                vname = url_arg.lstrip("&")
                if re.search(rf"\blet\s+{re.escape(vname)}\s*=[^;]*(?:\.api\(\)|deployment)", body):
                    raw_candidates = local_vars[vname]
            for p in raw_candidates:
                add(http_method, p, body_offset + m.start())

        # Pattern 9: WebSocket URLs constructed with /api/v1/hosts/.../connect, .../screen or .../tunnel
        for m in re.finditer(r'"((?:/api/v1|\{[^}]*\})/hosts/(?:devices/[^"]+/(?:connect|screen|tunnel)|folders/[^"]+/tunnel))"', body):
            add("WS", m.group(1), body_offset + m.start(), transport="websocket")

    return calls


def iter_rust_source_files(repo_root: Path, scan_roots: Iterable[str] = DEFAULT_SCAN_ROOTS) -> list[Path]:
    files: list[Path] = []
    for root_rel in scan_roots:
        root_dir = repo_root / root_rel
        if not root_dir.exists():
            continue
        for path in sorted(root_dir.rglob("*.rs")):
            rel_parts = path.relative_to(repo_root).parts
            if any(part in EXCLUDED_DIR_PARTS for part in rel_parts):
                continue
            name = path.name
            if name.endswith(EXCLUDED_FILE_SUFFIXES) or name.startswith(EXCLUDED_FILE_PREFIXES):
                continue
            files.append(path)
    return files


def extract_usage_manifest(
    repo_root: Path = REPO_ROOT,
    *,
    scan_roots: Iterable[str] = DEFAULT_SCAN_ROOTS,
    client_version: str | None = None,
    commit_sha: str | None = None,
) -> dict:
    """Scan Rust source directories and build a deterministic Cloud API usage manifest."""
    all_calls: list[CallSite] = []
    for file_path in iter_rust_source_files(repo_root, scan_roots):
        rel = file_path.relative_to(repo_root).as_posix()
        all_calls.extend(extract_from_rust_file(file_path, rel))

    http_grouped: dict[tuple[str, str], list[str]] = {}
    ws_grouped: dict[str, list[str]] = {}
    for call in all_calls:
        source_ref = f"{call.file}:{call.line}"
        if call.transport == "websocket":
            ws_grouped.setdefault(call.path, []).append(source_ref)
        else:
            http_grouped.setdefault((call.method, call.path), []).append(source_ref)

    endpoints = []
    optional_endpoints = []
    for (method, path), sources in sorted(http_grouped.items(), key=lambda item: (item[0][1], item[0][0])):
        entry = {"method": method, "path": path, "sources": sorted(set(sources))}
        # This client falls back to local members on 404/405. A new caller
        # without that fallback makes the same operation required again.
        optional_presence = (
            method in ("GET", "POST")
            and path == "/api/v1/projects/{param}/workbench/presence"
            and all(ref.rsplit(":", 1)[0] == "client/src/cloud_access/presence.rs"
                    for ref in sources)
        )
        optional_push = method == "PUT" and path == "/api/v1/hosts/mobile-push"
        (optional_endpoints if optional_presence or optional_push else endpoints).append(entry)
    websockets = [
        {
            "path": path,
            "sources": sorted(set(sources)),
        }
        for path, sources in sorted(ws_grouped.items())
    ]

    manifest: dict = {
        "schema_version": 1,
        "client": "puppyone-desktop-and-mobile-rust",
        "scan_roots": list(scan_roots),
    }
    if client_version:
        manifest["version"] = client_version
    if commit_sha:
        manifest["commit"] = commit_sha
    manifest["endpoints"] = endpoints
    manifest["optional_endpoints"] = optional_endpoints
    manifest["websockets"] = websockets
    return manifest


def load_openapi(target: str, timeout: float = 20.0) -> dict:
    """Load an OpenAPI JSON document from an HTTP(S) URL or a local file path."""
    if target.startswith(("http://", "https://")):
        request = urllib.request.Request(
            target,
            headers={"Accept": "application/json", "User-Agent": "puppyone-cloud-api-contract/1"},
        )
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return json.loads(response.read().decode("utf-8"))
    return json.loads(Path(target).read_text(encoding="utf-8"))


def _extract_param_enum(param: dict, components: dict) -> list[str] | None:
    """Return string enum values for a path parameter schema, or None."""
    schema = param.get("schema")
    if not isinstance(schema, dict):
        return None
    if "$ref" in schema and isinstance(schema["$ref"], str):
        ref_name = schema["$ref"].rsplit("/", 1)[-1]
        schema = (components.get("schemas") or {}).get(ref_name, {})
    enum_vals = schema.get("enum")
    if isinstance(enum_vals, list) and enum_vals and all(isinstance(v, str) for v in enum_vals):
        return enum_vals
    return None


def _expand_enum_path_variants(path: str, path_item: dict, operation: dict, components: dict) -> list[str]:
    """Expand OpenAPI path templates whose path params declare string enums.

    For example, `/api/v1/projects/{project_id}/access/{collection}` where `collection`
    has enum `["invitations", "requests", "grants", "sessions"]` matches both the
    generic template `/api/v1/projects/{}/access/{}` and the concrete literal variants
    such as `/api/v1/projects/{}/access/sessions`.
    """
    params: dict[str, list[str]] = {}
    for source in (path_item.get("parameters") or [], operation.get("parameters") or []):
        if not isinstance(source, list):
            continue
        for param in source:
            if not isinstance(param, dict) or param.get("in") != "path":
                continue
            name = param.get("name")
            if not isinstance(name, str):
                continue
            enum_vals = _extract_param_enum(param, components)
            if enum_vals:
                params[name] = enum_vals

    variants = [canonical_match_path(path)]
    if not params:
        return variants

    segments = path.split("/")
    expanded_lists: list[list[str]] = [[]]
    for seg in segments:
        m = re.fullmatch(r"\{([^}]+)\}", seg)
        if m and m.group(1) in params:
            choices = ["{}"] + params[m.group(1)]
            expanded_lists = [prefix + [choice] for prefix in expanded_lists for choice in choices]
        elif m:
            expanded_lists = [prefix + ["{}"] for prefix in expanded_lists]
        else:
            expanded_lists = [prefix + [seg] for prefix in expanded_lists]
    for seg_list in expanded_lists:
        candidate = "/".join(seg_list)
        if candidate not in variants:
            variants.append(candidate)
    return variants


def index_openapi_operations(openapi: dict) -> dict[tuple[str, str], str]:
    """Return mapping of (METHOD, canonical_path) -> original OpenAPI path template."""
    ops: dict[tuple[str, str], str] = {}
    components = openapi.get("components") or {}
    for path, path_item in (openapi.get("paths") or {}).items():
        if not isinstance(path_item, dict):
            continue
        for method_name, operation in path_item.items():
            upper = method_name.upper()
            if upper not in HTTP_METHODS or not isinstance(operation, dict):
                continue
            for variant in _expand_enum_path_variants(path, path_item, operation, components):
                ops.setdefault((upper, variant), path)
    return ops


def check_manifest_against_openapi(manifest: dict, openapi: dict) -> ContractCheckResult:
    """Verify every HTTP endpoint in the usage manifest exists in the OpenAPI spec."""
    ops = index_openapi_operations(openapi)
    result = ContractCheckResult()
    for entry in manifest.get("endpoints") or []:
        method = str(entry["method"]).upper()
        path = str(entry["path"])
        canon = canonical_match_path(path)
        if (method, canon) in ops:
            result.matched.append(
                {"method": method, "path": path, "openapi_path": ops[(method, canon)]}
            )
        else:
            result.missing.append(
                {
                    "method": method,
                    "path": path,
                    "sources": entry.get("sources", []),
                }
            )
    return result


def serialize_manifest(manifest: dict) -> str:
    return json.dumps(manifest, indent=2, sort_keys=False) + "\n"


def _package_version(repo_root: Path) -> str | None:
    pkg = repo_root / "package.json"
    if not pkg.is_file():
        return None
    try:
        data = json.loads(pkg.read_text(encoding="utf-8"))
        return str(data["version"]) if data.get("version") else None
    except (OSError, ValueError, KeyError):
        return None


def _git_head_sha(repo_root: Path) -> str | None:
    try:
        return (
            subprocess.check_output(
                ["git", "-C", str(repo_root), "rev-parse", "HEAD"],
                stderr=subprocess.DEVNULL,
                text=True,
            ).strip()
            or None
        )
    except (OSError, subprocess.CalledProcessError):
        return None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=REPO_ROOT,
        help="Repository root containing client/, shared/rust/, desktop/, mobile/bridge/",
    )
    parser.add_argument(
        "--manifest",
        type=Path,
        default=None,
        help="Path to cloud-api-usage.json (default: <repo-root>/contracts/cloud-api-usage.json)",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=None,
        help="Output path when using --generate (default: --manifest)",
    )
    parser.add_argument(
        "--generate",
        action="store_true",
        help="Extract Cloud API usage from source and write the manifest file",
    )
    parser.add_argument(
        "--release-metadata",
        action="store_true",
        help="Include package version and git HEAD commit in generated manifest (for release artifacts)",
    )
    parser.add_argument(
        "--version",
        default=None,
        help="Explicit client version to stamp into the generated manifest",
    )
    parser.add_argument(
        "--commit",
        default=None,
        help="Explicit git commit SHA to stamp into the generated manifest",
    )
    parser.add_argument(
        "--check-manifest",
        action="store_true",
        help="Verify the committed manifest matches freshly extracted usage",
    )
    parser.add_argument(
        "--openapi",
        default=None,
        help="OpenAPI JSON URL or local file path to verify endpoints against",
    )
    parser.add_argument(
        "--from-source",
        action="store_true",
        help="When checking against --openapi, scan source directly instead of reading --manifest",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=20.0,
        help="HTTP timeout in seconds when fetching --openapi URL",
    )
    args = parser.parse_args(argv)

    repo_root = args.repo_root.resolve()
    manifest_path = (args.manifest or (repo_root / "contracts" / "cloud-api-usage.json")).resolve()

    if not args.generate and not args.check_manifest and not args.openapi:
        parser.error("Specify at least one of --generate, --check-manifest, or --openapi")

    need_extract = args.generate or args.check_manifest or args.from_source
    extracted: dict | None = None
    if need_extract:
        version = args.version or (_package_version(repo_root) if args.release_metadata else None)
        commit = args.commit or (_git_head_sha(repo_root) if args.release_metadata else None)
        extracted = extract_usage_manifest(
            repo_root,
            client_version=version,
            commit_sha=commit,
        )

        # A regenerated manifest must never bless UI code that owns a route.
        misplaced = sorted({
            source
            for group in ("endpoints", "optional_endpoints", "websockets")
            for entry in extracted[group]
            for source in entry["sources"]
            if source.startswith(("desktop/", "mobile/bridge/"))
        })
        if misplaced:
            print("Move Cloud routes from native UI to po-client:\n" + "\n".join(misplaced), file=sys.stderr)
            return 1

    if args.generate:
        assert extracted is not None
        out_path = (args.output or manifest_path).resolve()
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(serialize_manifest(extracted), encoding="utf-8")
        print(
            f"Wrote {len(extracted['endpoints'])} required HTTP endpoints, {len(extracted['optional_endpoints'])} optional endpoints and "
            f"{len(extracted['websockets'])} WebSocket routes to {out_path}"
        )

    if args.check_manifest:
        assert extracted is not None
        if not manifest_path.is_file():
            print(
                f"ERROR: Cloud API usage manifest is missing: {manifest_path}\n"
                "Run: python3 tools/check-cloud-api-contract.py --generate",
                file=sys.stderr,
            )
            return 1
        committed = json.loads(manifest_path.read_text(encoding="utf-8"))
        # Ignore optional release metadata fields (version, commit) during sync check.
        comparable_keys = ("schema_version", "client", "scan_roots", "endpoints", "optional_endpoints", "websockets")
        committed_core = {k: committed.get(k) for k in comparable_keys}
        extracted_core = {k: extracted.get(k) for k in comparable_keys}
        if committed_core != extracted_core:
            committed_set = {(e["method"], e["path"]) for e in committed.get("endpoints", [])}
            extracted_set = {(e["method"], e["path"]) for e in extracted.get("endpoints", [])}
            added = sorted(extracted_set - committed_set)
            removed = sorted(committed_set - extracted_set)
            print(
                f"ERROR: {manifest_path.relative_to(repo_root)} is out of sync with source code.",
                file=sys.stderr,
            )
            if added:
                print("  Added in source but missing from manifest:", file=sys.stderr)
                for m, p in added:
                    print(f"    + {m} {p}", file=sys.stderr)
            if removed:
                print("  Present in manifest but no longer called in source:", file=sys.stderr)
                for m, p in removed:
                    print(f"    - {m} {p}", file=sys.stderr)
            if not added and not removed:
                print("  Source file/line references or WebSocket entries changed.", file=sys.stderr)
            print(
                "Regenerate with: python3 tools/check-cloud-api-contract.py --generate",
                file=sys.stderr,
            )
            return 1
        print(
            f"Manifest OK: {len(extracted['endpoints'])} required HTTP endpoints, {len(extracted['optional_endpoints'])} optional endpoints and "
            f"{len(extracted['websockets'])} WebSocket routes match source."
        )

    if args.openapi:
        manifest_to_check = (
            extracted
            if extracted is not None and (args.from_source or args.generate)
            else json.loads(manifest_path.read_text(encoding="utf-8"))
        )
        try:
            openapi = load_openapi(args.openapi, timeout=args.timeout)
        except (OSError, urllib.error.URLError, ValueError) as exc:
            print(f"ERROR: Failed to load OpenAPI from {args.openapi}: {exc}", file=sys.stderr)
            return 2
        result = check_manifest_against_openapi(manifest_to_check, openapi)
        if not result.ok:
            print(
                f"ERROR: {len(result.missing)} Desktop/Mobile API endpoint(s) are missing "
                f"from {args.openapi}:",
                file=sys.stderr,
            )
            for item in result.missing:
                srcs = ", ".join(item["sources"])
                print(f"  MISSING {item['method']:6s} {item['path']}  ({srcs})", file=sys.stderr)
            return 1
        print(
            f"OpenAPI contract OK ({args.openapi}): all {len(result.matched)} "
            "Desktop/Mobile HTTP endpoints exist."
        )

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
