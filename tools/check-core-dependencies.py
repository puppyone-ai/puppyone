#!/usr/bin/env python3
"""Keeps the shared Rust core free of the desktop.

The phone apps link core/ through mobile/bridge, so no crate under core/ or
mobile/ may depend on:
  - GPUI: any package named `gpui` or `gpui-*`, under any key or rename;
  - a desktop crate: any crate under desktop/;
  - anything else outside its own layer by path. A core crate may reach only
    core/ and vendor/; a mobile crate may also reach mobile/.

Reads every core/*/Cargo.toml and mobile/*/Cargo.toml (all dependency tables,
target-specific ones too, and the root [workspace.dependencies] they inherit),
so it needs no network and runs in the fast gate. A third-party crate that
pulled GPUI in would pass here; CI's phone-targets job reads the resolved
tree (`cargo tree -p po-mobile --target …`) for that, and builds the core and
the bridge for Android and the iOS simulator.

Usage:
  python3 tools/check-core-dependencies.py
"""
from __future__ import annotations

from pathlib import Path
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
# The layers each guarded tree may reach by path.
REACH = {"core": ("core", "vendor"), "mobile": ("core", "mobile", "vendor")}


def load(path: Path) -> dict:
    with path.open("rb") as fh:
        return tomllib.load(fh)


def package_name(manifest: Path) -> str | None:
    if not manifest.is_file():
        return None
    return load(manifest).get("package", {}).get("name")


def desktop_crates(root: Path) -> set[str]:
    names = {package_name(m) for m in sorted(root.glob("desktop/*/Cargo.toml"))}
    return {name for name in names if name}


def dependencies(manifest: dict):
    """(table, key, spec) for every dependency, target-specific ones too."""
    for table in TABLES:
        for key, spec in manifest.get(table, {}).items():
            yield table, key, spec
    for target, tables in manifest.get("target", {}).items():
        for table in TABLES:
            for key, spec in tables.get(table, {}).items():
                yield f"target.{target}.{table}", key, spec


def layer_of(root: Path, path: Path) -> str | None:
    try:
        return path.resolve().relative_to(root.resolve()).parts[0]
    except (ValueError, IndexError):
        return None


def scan(root: Path = ROOT) -> list[str]:
    root_manifest = load(root / "Cargo.toml") if (root / "Cargo.toml").is_file() else {}
    inherited = root_manifest.get("workspace", {}).get("dependencies", {})
    desktop = desktop_crates(root)
    problems = []
    for layer, reach in REACH.items():
        for manifest_path in sorted(root.glob(f"{layer}/*/Cargo.toml")):
            rel = manifest_path.relative_to(root).as_posix()
            crate_dir = manifest_path.parent
            for table, key, spec in dependencies(load(manifest_path)):
                base = crate_dir
                if isinstance(spec, dict) and spec.get("workspace"):
                    shared = inherited.get(key, {})
                    if isinstance(shared, str):
                        shared = {"version": shared}
                    spec = {**shared, **{k: v for k, v in spec.items() if k != "workspace"}}
                    base = root
                if isinstance(spec, str):
                    spec = {"version": spec}
                package = spec.get("package", key)
                where = f"{rel} [{table}] {key}"
                if "path" in spec:
                    target = base / spec["path"]
                    package = package_name(target / "Cargo.toml") or package
                    reached = layer_of(root, target)
                    if reached not in reach:
                        problems.append(f"{where}: path {spec['path']} leaves {'/'.join(reach)}")
                if package == "gpui" or package.startswith("gpui-"):
                    problems.append(f"{where}: GPUI crate {package}")
                elif package in desktop:
                    problems.append(f"{where}: desktop crate {package}")
    return problems


def main() -> int:
    problems = scan(ROOT)
    if problems:
        print("core / mobile must not depend on GPUI or the desktop:")
        for problem in problems:
            print(f"  {problem}")
        return 1
    count = len(list(ROOT.glob("core/*/Cargo.toml"))) + len(list(ROOT.glob("mobile/*/Cargo.toml")))
    print(f"core dependencies: {count} crates, none on GPUI or the desktop")
    return 0


if __name__ == "__main__":
    sys.exit(main())
