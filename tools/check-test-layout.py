#!/usr/bin/env python3
"""Enforce PuppyOne Rust test layering, domain ownership, feature gates, and
AST dependency boundaries against tests/config/testing-contract.toml.

Rust counterpart of Electron's scripts/check-test-layout.mjs, backed by real
syn AST analysis from tools/source-index rather than fragile regexes.

Usage:
  python3 tools/check-test-layout.py
  python3 tools/check-test-layout.py --stats
  python3 tools/check-test-layout.py --index artifacts/coverage/source-index.json
  python3 tools/check-test-layout.py --write-baseline   # refresh ratchet baseline
"""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
CONTRACT_PATH = ROOT / "tests/config/testing-contract.toml"
BASELINE_PATH = ROOT / "tests/config/legacy-layout-baseline.json"
CARGO = shutil.which("cargo") or str(Path.home() / (".cargo/bin/cargo.exe" if os.name == "nt" else ".cargo/bin/cargo"))

# Crate root entry points that are never referenced by a parent `mod` item:
# each crate's src/main.rs or src/lib.rs (crates live under client/, shared/rust/, agent/, desktop/, server/,
# and mobile/; a bare src/ is the old one-tree layout).
CRATE_SOURCE = re.compile(r"^(?:(?:(?:desktop|shared/rust|agent|server(?:/modules)?|mobile)/[^/]+|server/modules/screen/stream|server/runtime/ports|client)/)?src/")
ROOT_ENTRY = re.compile(r"^(?:(?:(?:desktop|shared/rust|agent|server(?:/modules)?|mobile)/[^/]+|server/modules/screen/stream|server/runtime/ports|client)/)?src/(?:main|lib)\.rs$")


def load_contract(path: Path = CONTRACT_PATH) -> dict:
    with path.open("rb") as fh:
        return tomllib.load(fh)


def run_source_index(root: Path = ROOT) -> dict:
    cmd = [
        CARGO,
        "run",
        "--locked",
        "--offline",
        "--quiet",
        "--manifest-path",
        str(root / "tools/source-index/Cargo.toml"),
        "--",
        str(root),
    ]
    proc = subprocess.run(cmd, cwd=root, text=True, capture_output=True)
    if proc.returncode != 0:
        # Retry without --offline once in case cargo needs registry metadata cache
        cmd_online = [arg for arg in cmd if arg != "--offline"]
        proc = subprocess.run(cmd_online, cwd=root, text=True, capture_output=True)
        if proc.returncode != 0:
            raise RuntimeError(
                f"tools/source-index failed (exit {proc.returncode}):\n{proc.stderr}"
            )
    text = proc.stdout
    start = text.find("{")
    if start < 0:
        raise RuntimeError(f"tools/source-index produced no JSON output:\n{text}")
    return json.loads(text[start:])


def resolve_domain(rel_path: str, contract: dict) -> str | None:
    parts = rel_path.split("/")
    if parts[0] == "tests" and len(parts) >= 5 and parts[1] in ("regression", "performance", "smoke"):
        return parts[2] if parts[2] in contract["domains"]["canonical"] else None
    prefixes = contract["domains"]["path_prefixes"]
    canonical = set(contract["domains"]["canonical"])
    # Longest-prefix match wins.
    for prefix in sorted(prefixes, key=len, reverse=True):
        if rel_path == prefix or rel_path.startswith(prefix):
            domain = prefixes[prefix]
            return domain if domain in canonical else None
    return None


def build_module_graph(
    files: list[dict],
) -> tuple[dict[str, list[tuple[str, list[str], list[str]]]], set[str]]:
    """Map child file path -> list of (parent_path, mod_names, features)."""
    incoming: dict[str, list[tuple[str, list[str], list[str]]]] = defaultdict(list)
    reachable: set[str] = set()
    for f in files:
        parent = f["path"]
        for m in f.get("modules", []):
            child = m["path"]
            mod_names = m.get("modNames")
            if mod_names is None:
                single = m.get("modName", "")
                mod_names = [single] if single else []
            incoming[child].append((parent, list(mod_names), m.get("features", [])))
            reachable.add(child)
    return incoming, reachable


def inherited_context(
    rel_path: str,
    incoming: dict[str, list[tuple[str, list[str], list[str]]]],
) -> tuple[list[str], set[str]]:
    """Walk up parent `mod` edges to collect ancestor module names and cfg features."""
    mod_names: list[str] = []
    features: set[str] = set()
    visited: set[str] = {rel_path}
    frontier = [rel_path]
    while frontier:
        cur = frontier.pop()
        for parent, edge_mods, edge_feats in incoming.get(cur, []):
            mod_names.extend(m for m in edge_mods if m)
            features.update(edge_feats)
            if parent not in visited:
                visited.add(parent)
                frontier.append(parent)
    return mod_names, features


def cargo_targets(root: Path = ROOT, *, kind="test") -> dict[str, set[str]]:
    """Collect actual manifest entries. A binary root still needs a test module."""
    targets = {}
    for pattern in ("client/Cargo.toml", "server/runtime/ports/Cargo.toml", "server/modules/screen/stream/Cargo.toml", "agent/*/Cargo.toml", "shared/rust/*/Cargo.toml",
                    "desktop/*/Cargo.toml", "server/*/Cargo.toml", "server/modules/*/Cargo.toml", "mobile/*/Cargo.toml"):
        for manifest in root.glob(pattern):
            for target in tomllib.loads(manifest.read_text(encoding="utf-8")).get(kind, []):
                if "path" in target:
                    path = (manifest.parent / target["path"]).resolve().relative_to(root).as_posix()
                    targets[path] = set(target.get("required-features", []))
    return targets


def detect_layer(
    rel_path: str,
    test_entry: dict,
    ancestor_mods: list[str],
    contract: dict,
) -> tuple[str | None, list[str]]:
    """Return (matched_layer, all_matched_layers) for one test function."""
    layers_cfg = contract["layers"]
    seg_to_layer = {
        cfg["module_segment"]: layer_id
        for layer_id, cfg in layers_cfg.items()
        if cfg.get("module_segment")
    }
    prefix_to_layer = {
        cfg["target_prefix"]: layer_id
        for layer_id, cfg in layers_cfg.items()
        if cfg.get("target_prefix")
    }

    matched: list[str] = []
    # 1. Check Cargo integration test target files: <client|agent|desktop|server|crates>/*/tests/<prefix>*.rs or tests/<prefix>*.rs
    parts = rel_path.split("/")
    in_crate = len(parts) >= 4 and parts[0] in ("client", "agent", "shared", "desktop", "server", "mobile", "crates") and parts[2] == "tests"
    if in_crate or (parts[0] == "tests" and not ancestor_mods):
        stem = Path(parts[-1]).stem
        target_name = parts[3] if (in_crate and len(parts) > 4) else stem
        for prefix, layer_id in prefix_to_layer.items():
            if target_name.startswith(prefix) or stem.startswith(prefix):
                if layer_id not in matched:
                    matched.append(layer_id)

    # 2. Check AST module path inside the file AND ancestor module names from parent `mod` items
    all_segments = list(test_entry.get("modulePath", [])) + list(ancestor_mods)
    for seg in all_segments:
        layer_id = seg_to_layer.get(seg)
        if layer_id and layer_id not in matched:
            matched.append(layer_id)

    if len(matched) == 1:
        return matched[0], matched
    return None, matched


# Desktop ships the Server binary. Only the process entry points and its
# platform adapter compose that runtime. Business requests belong to Client.
SERVER_ENTRY_POINTS = {
    "desktop/app/src/main.rs": {"po_server_screen"},
    "desktop/app/src/startup.rs": {"po_server_runtime"},
    "desktop/app/src/features/computers/server_process.rs": {
        "puppyone_server", "po_server_runtime", "po_server_screen",
    },
}


def native_client_violations(file: dict):
    path = file["path"]
    if not path.startswith(("desktop/app/", "mobile/bridge/")) or file.get("verificationOnly"):
        return
    allowed = SERVER_ENTRY_POINTS.get(path, set())
    for usage in file.get("clientReferences", []):
        line, name = usage["line"], usage["name"]
        if name in allowed or any(span["start"] <= line <= span["end"] for span in file.get("excluded", [])):
            continue
        yield (f"client:{path}:{line}:{name}",
               f"{path}:{line}: use po-client Application or Access instead of {name} in the UI")


def validate_layout(
    index_data: dict,
    contract: dict,
    *,
    baseline_violations: set[str] | None = None,
) -> dict:
    files = index_data.get("files", [])
    incoming, reachable = build_module_graph(files)
    targets = cargo_targets()
    indexed = {f["path"] for f in files}
    roots = {p for p in indexed if ROOT_ENTRY.match(p)} | set(cargo_targets(kind="bin"))
    mounted = roots | set(targets)
    # Walk from real crate roots. A disconnected pair of mod files is not a mounted suite.
    children = {f["path"]: [m["path"] for m in f.get("modules", [])] for f in files}
    pending = list(mounted)
    while pending:
        for child in children.get(pending.pop(), []):
            if child not in mounted:
                mounted.add(child)
                pending.append(child)
    policy = contract.get("policy", {})
    layers_cfg = contract["layers"]

    violations: dict[str, str] = {}
    stats = {
        "total_files": len(files),
        "test_files": 0,
        "total_tests": 0,
        "by_layer": Counter(),
        "by_domain": Counter(),
        "bare_ignored": 0,
    }

    def record(key: str, message: str) -> None:
        violations[key] = message

    for f in files:
        rel_path = f["path"]
        parts = rel_path.split("/")
        tests = f.get("tests", [])

        for key, message in native_client_violations(f):
            record(key, message)
        central = parts[0] == "tests" and len(parts) >= 5
        if central and policy.get("require_reachable_test_files", True) and rel_path not in mounted:
            record(f"orphan:{rel_path}", f"{rel_path}: no path from a crate root or Cargo test target")
        # Check reachability of dedicated test files in src/ (must be mounted via `mod`)
        if (
            policy.get("require_reachable_test_files", True)
            and CRATE_SOURCE.match(rel_path)
            and rel_path not in roots
            and f.get("verificationOnly", False)
            and rel_path not in reachable
        ):
            record(
                f"orphan:{rel_path}",
                f"{rel_path}: dedicated test file is not mounted by any `mod` declaration",
            )

        if not tests:
            continue

        stats["test_files"] += 1
        domain = resolve_domain(rel_path, contract)
        if policy.get("require_known_domain", True) and domain is None:
            record(
                f"domain:{rel_path}",
                f"{rel_path}: does not map to any canonical domain in testing-contract.toml",
            )

        ancestor_mods, inherited_feats = inherited_context(rel_path, incoming)
        file_signals = set(f.get("fileSignals", []))

        for t in tests:
            stats["total_tests"] += 1
            if domain:
                stats["by_domain"][domain] += 1

            t_name = t["name"]
            mod_prefix = "::".join(t.get("modulePath", []))
            qual = f"{rel_path}::{mod_prefix}::{t_name}" if mod_prefix else f"{rel_path}::{t_name}"

            # 1. Bare #[ignore] check
            if t.get("ignored", False):
                stats["bare_ignored"] += 1
                if policy.get("forbid_bare_ignore", True):
                    record(
                        f"ignore:{qual}",
                        f"{qual}: bare #[ignore] is forbidden; use a feature-gated layer module "
                        f"(e2e_native_tests / e2e_live_tests / perf_bench_tests)",
                    )

            # 2. Canonical layer membership check
            layer, all_matched = detect_layer(rel_path, t, ancestor_mods, contract)
            if len(all_matched) > 1:
                record(
                    f"ambiguous_layer:{qual}",
                    f"{qual}: belongs to multiple layers {all_matched}; nest under exactly one layer",
                )
                continue
            if layer is None:
                stats["by_layer"]["unlayered"] += 1
                if policy.get("require_canonical_layer", True):
                    record(
                        f"layer:{qual}",
                        f"{qual}: missing canonical layer module "
                        f"(expected one of unit_tests, component_tests, integration_tests, "
                        f"e2e_native_tests, e2e_live_tests, perf_bench_tests, perf_fuzz_tests)",
                    )
                continue

            stats["by_layer"][layer] += 1
            if central:
                group = "performance" if layer.startswith("perf_") else "regression"
                folder = layer.removeprefix("perf_").removeprefix("e2e_")
                if parts[1] != group or parts[3] != folder:
                    record(f"location:{qual}", f"{qual}: expected tests/{group}/<domain>/{folder}/")
            lcfg = layers_cfg[layer]

            # 3. Required Cargo feature gate check (for Cargo integration targets, check Cargo.toml externally or module cfg)
            req_feat = lcfg.get("required_feature", "")
            active_feats = set(t.get("features", [])) | inherited_feats
            is_cargo_test_target = (
                (len(parts) >= 4 and parts[0] in ("client", "agent", "shared", "desktop", "server", "mobile", "crates") and parts[2] == "tests")
                or (len(parts) >= 2 and parts[0] == "tests")
            )
            if central:
                active_feats.update(targets.get(rel_path, ()))
            if req_feat and (central or not is_cargo_test_target) and req_feat not in active_feats:
                record(
                    f"feature:{qual}",
                    f"{qual}: layer `{layer}` requires #[cfg(feature = \"{req_feat}\")]",
                )

            # 4. Forbidden AST signal check
            forbidden = set(lcfg.get("forbidden_signals", []))
            # For inline tests in production files, t["signals"] is scoped to the test fn + its test mod uses.
            # For dedicated test files (e.g. *_tests.rs), also check fileSignals when the file itself belongs to that single layer.
            test_signals = set(t.get("signals", []))
            if f.get("verificationOnly", False):
                # Only union fileSignals if all tests in this file share the same layer (otherwise helpers for integration_tests would taint sibling unit_tests in the same file)
                test_signals |= file_signals if len(all_matched) == 1 and not t.get("modulePath") else set()
            bad_signals = sorted(test_signals & forbidden)
            if bad_signals:
                record(
                    f"boundary:{qual}",
                    f"{qual}: layer `{layer}` forbids {bad_signals} (move to a higher layer)",
                )

    baseline = baseline_violations if baseline_violations is not None else set()
    new_keys = sorted(set(violations) - baseline)
    stale_keys = sorted(baseline - set(violations))
    return {
        "passed": not new_keys and not stale_keys,
        "total_violations": len(violations),
        "new_violations": [(k, violations[k]) for k in new_keys],
        "stale_baseline": stale_keys,
        "all_violation_keys": sorted(violations),
        "stats": {
            **stats,
            "by_layer": dict(sorted(stats["by_layer"].items())),
            "by_domain": dict(sorted(stats["by_domain"].items())),
        },
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--contract", type=Path, default=CONTRACT_PATH)
    parser.add_argument("--baseline", type=Path, default=BASELINE_PATH)
    parser.add_argument("--index", type=Path, help="Precomputed tools/source-index JSON")
    parser.add_argument("--stats", action="store_true", help="Print test counts by layer and domain")
    parser.add_argument("--write-baseline", action="store_true", help="Write current violations to baseline file")
    args = parser.parse_args()

    contract = load_contract(args.contract)
    index_data = json.loads(args.index.read_text(encoding="utf-8")) if args.index else run_source_index(ROOT)

    # Validate a complete discovery before considering any legacy exemptions.
    indexed = {f["path"] for f in index_data["files"]}
    outside = [f["path"] for f in index_data["files"] if f["tests"] and not
               f["path"].startswith(("tests/regression/", "tests/performance/"))]
    missing = sorted(set(cargo_targets()) - indexed)
    if outside or missing or not any(f["tests"] for f in index_data["files"]):
        print(f"Invalid Rust discovery: outside tests/={outside}, missing targets={missing}, "
              f"indexed files={len(indexed)}", file=sys.stderr)
        return 1

    if args.write_baseline:
        res = validate_layout(index_data, contract, baseline_violations=set())
        args.baseline.parent.mkdir(parents=True, exist_ok=True)
        args.baseline.write_text(
            json.dumps(
                {
                    "schemaVersion": 1,
                    "policy": "Shrink-only legacy test layout baseline. Never add entries; delete this file once empty.",
                    "violations": res["all_violation_keys"],
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
        print(f"Wrote {len(res['all_violation_keys'])} baseline entries to {args.baseline}")
        return 0

    baseline_set: set[str] = set()
    if args.baseline.exists():
        baseline_set = set(json.loads(args.baseline.read_text(encoding="utf-8")).get("violations", []))

    res = validate_layout(index_data, contract, baseline_violations=baseline_set)
    st = res["stats"]
    if args.stats or res["passed"]:
        print(
            f"Test layout checked: {st['total_tests']} tests across {st['test_files']} files | "
            f"layers={st['by_layer']} | bare_ignored={st['bare_ignored']} | "
            f"baseline={len(baseline_set)}"
        )
        if args.stats:
            print("By domain:", json.dumps(st["by_domain"], indent=2))

    if res["new_violations"]:
        print(f"\nFAIL: {len(res['new_violations'])} test layout violation(s):", file=sys.stderr)
        for _, msg in res["new_violations"][:60]:
            print(f"  - {msg}", file=sys.stderr)
        if len(res["new_violations"]) > 60:
            print(f"  ... (+{len(res['new_violations']) - 60} more)", file=sys.stderr)
    if res["stale_baseline"]:
        print(
            f"\nFAIL: {len(res['stale_baseline'])} stale entries in {args.baseline} (remove fixed entries):",
            file=sys.stderr,
        )
        for key in res["stale_baseline"][:30]:
            print(f"  - {key}", file=sys.stderr)

    return 0 if res["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
