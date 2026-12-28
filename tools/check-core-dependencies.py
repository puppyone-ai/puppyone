#!/usr/bin/env python3
"""Check native package boundaries in every dependency table and target.

UI crates may depend on client, never the reverse. The Server composes
capabilities and can use a client fixture in tests. Shared crates cannot
depend on either application. CI separately verifies resolved mobile trees.

It also keeps the client off the Agent engine. The client crate (po-client)
speaks to the Agent engine through the Server protocol; its tests still stand an
engine up, and those references are baselined in
tools/client-engine-baseline.json. A file may only lose engine references:
a new file that reaches the engine, or more references in a baselined one,
fails. `crate::agent::contract` is the shared contract, not the engine.

It also keeps the products out of the Agent engine. Every Agent product
(its Provider: runtime, adapter, installation, setup) lives in po-providers
(agent/providers), which builds on po-agent; po-agent (agent/engine) may not
depend on po-providers, hold a `src/agent/runtimes/` folder, or name a
product module (`crate::agent::runtimes`) in its sources.

Usage:
  python3 tools/check-core-dependencies.py
  python3 tools/check-core-dependencies.py --write-baseline   # after removing references
"""
from __future__ import annotations

from collections import Counter
import json
from pathlib import Path
import re
import sys
import tomllib

sys.path.insert(0, str(Path(__file__).resolve().parent))
import rust_paths  # noqa: E402

ROOT = Path(__file__).resolve().parents[1]
TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
# The layers each guarded tree may reach by path.
REACH = {
    "shared": ("shared", "vendor"),
    "agent": ("shared", "agent", "vendor"),
    "client": ("shared", "client", "agent", "vendor"),
    "server": ("shared", "agent", "server", "vendor"),
    "mobile": ("shared", "client", "agent", "mobile", "vendor"),
}
CRATES = {
    "shared": ("shared/rust/*/Cargo.toml",),
    "agent": ("agent/*/Cargo.toml",),
    "client": ("client/Cargo.toml",),
    "server": ("server/*/Cargo.toml", "server/runtime/ports/Cargo.toml", "server/modules/*/Cargo.toml", "server/modules/screen/stream/Cargo.toml"),
    "mobile": ("mobile/*/Cargo.toml",),
}

# The client crate. The Server application serves clients and never links one;
# only its tests drive it through the real client.
CLIENT_PACKAGES = {"po-client"}
# The phone bridge crate: like the client, it never links the Agent engine or
# the products crate directly or transitively.
MOBILE_PACKAGES = {"po-mobile"}
NO_ENGINE_PACKAGES = CLIENT_PACKAGES | MOBILE_PACKAGES
# The Agent engine and the crate that adds the products to it: a client
# reaches them only through the Server protocol (its tests may link them to
# start a Server).
ENGINE_PACKAGES = {"po-agent", "po-providers"}
# Features that only test and capture builds turn on: they may bring the
# engine in (as an optional dependency) for fixtures that stand one up.
TEST_TOOLING_FEATURES = {"test-support", "dev-capture"}


def features_enabling(manifest: dict, key: str) -> list[str]:
    """The features that turn the optional dependency `key` on: `dep:key`,
    `key/feature`, `key?/feature`, or a bare `key`."""
    names = []
    for feature, entries in (manifest.get("features") or {}).items():
        for entry in entries:
            target = entry[4:] if entry.startswith("dep:") else entry.split("/", 1)[0].rstrip("?")
            if target == key and not (entry.split("/", 1)[0].endswith("?")):
                names.append(feature)
                break
    return names
# The client crate's sources.
CLIENT_SOURCES = ("client/src",)
ENGINE_BASELINE = Path("tools/client-engine-baseline.json")
# `crate::agent::<module>` (the engine's tree, aliased in the client's
# lib.rs), a grouped `crate::agent::{…}` import, or `po_agent::` /
# `po_providers::` (the engine with the products) itself.
ENGINE_REFERENCE = re.compile(
    r"\bcrate::agent::(\{|[A-Za-z_][A-Za-z0-9_]*)|\bpo_(?:agent|providers)::"
)
# The client crate's root re-exports the engine's module tree under `agent`
# (po-providers' tree is po-agent's with the products added).
ENGINE_ALIASES = {"pub(crate) use po_agent::agent;", "pub(crate) use po_providers::agent;"}
# `crate::agent::<these>` are the Agent contract (po-contracts), which the
# client's `agent` names in every build.
CONTRACT_MODULES = {"contract", "agent_error"}


# The engine crate and the crate that holds the products.
ENGINE_DIR = Path("agent/engine")
PROVIDERS_PACKAGE = "po-providers"
PRODUCT_MODULE = re.compile(r"\bcrate::agent::runtimes\b")

# Desktop UI boundary (Step 19): only the desktop composition root / bootstrap
# and Server-mode entry points may touch po-agent / po-providers / puppyone-server.
DESKTOP_UI_DIR = Path("desktop/app/src")
DESKTOP_ENGINE_ALLOWLIST = {
    "desktop/app/src/main.rs",
    "desktop/app/src/features/computers/bootstrap.rs",
    "desktop/app/src/features/computers/server_process.rs",
    "desktop/app/src/features/session_ports/test_engine.rs",
}
DESKTOP_UI_FORBIDDEN_PATTERNS: tuple[tuple[str, re.Pattern[str]], ...] = (
    ("crate::agent::connections", re.compile(r"\bcrate::agent::connections\b")),
    ("crate::agent::bootstrap", re.compile(r"\bcrate::agent::bootstrap\b")),
    ("crate::agent::model_connections", re.compile(r"\bcrate::agent::model_connections\b")),
    ("po_providers::install()", re.compile(r"\bpo_providers::install\s*\(")),
)
DESKTOP_UI_PROD_ONLY_FORBIDDEN: tuple[tuple[str, re.Pattern[str]], ...] = (
    ("po_providers::", re.compile(r"\bpo_providers::")),
    ("po_agent::", re.compile(r"\bpo_agent::")),
    ("puppyone_server::", re.compile(r"\bpuppyone_server::")),
)

# Retired Cloud BYO (Step 14g) and Cloud Hosted (Step 15d) compatibility layer
# names: must not reappear anywhere in the repository (outside target/ and the
# guard + its own unit tests).
RETIRED_NAME_PATTERNS: tuple[tuple[str, re.Pattern[str]], ...] = (
    ("cloud_byo", re.compile(r"\bcloud_byo\b")),
    ("RemoteByoDriver", re.compile(r"\bRemoteByoDriver\b")),
    ("remote_byo", re.compile(r"\bremote_byo\b")),
    ("CliAgentId", re.compile(r"\bCliAgentId\b")),
    ("ByoSessionSummary", re.compile(r"\bByoSessionSummary\b")),
    ("CloudByoSessionPort", re.compile(r"\bCloudByoSessionPort\b")),
    ("agent_exec_stream", re.compile(r"\bagent_exec_stream\b")),
    ("remote_process_spawner", re.compile(r"\bremote_process_spawner\b")),
    ("cloud_hosted", re.compile(r"\bcloud_hosted\b")),
    ("CloudHostedSessionPort", re.compile(r"\bCloudHostedSessionPort\b")),
    ("CloudAgentSessionPort", re.compile(r"\bCloudAgentSessionPort\b")),
    ("HostedHistory", re.compile(r"\bHostedHistory\b")),
    ("HubPool", re.compile(r"\bHubPool\b")),
    ("HostedChats", re.compile(r"\bHostedChats\b")),
)
RETIRED_NAME_SKIP_DIRS = {
    ".git",
    "target",
    "node_modules",
    "artifacts",
    "__pycache__",
    ".build",
    "DerivedData",
}
RETIRED_NAME_SKIP_FILES = {
    "tools/check-core-dependencies.py",
    "tests/architecture/python/test_check_core_dependencies.py",
}
RETIRED_NAME_TEXT_SUFFIXES = {
    ".rs",
    ".py",
    ".md",
    ".toml",
    ".json",
    ".sh",
    ".swift",
    ".kt",
    ".kts",
    ".mjs",
    ".js",
    ".ts",
    ".tsx",
    ".yml",
    ".yaml",
}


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


# The UI composes the local Server and can request OS permissions. It has
# no reason to link a transport or HTTP client for direct business traffic.
UI_TRANSPORTS = frozenset({
    "po-transport", "reqwest", "zed-reqwest", "ureq", "hyper",
    "tokio-tungstenite", "tungstenite", "webrtc", "russh",
})


def native_client_dependencies(root: Path, inherited: dict) -> list[str]:
    problems = []
    for rel in ("desktop/app/Cargo.toml", "mobile/bridge/Cargo.toml"):
        if not (root / rel).is_file():
            continue
        for table, key, spec in dependencies(load(root / rel)):
            if table.endswith("dev-dependencies"):
                continue  # Integration tests own the local TURN and HTTP fixtures.
            if isinstance(spec, dict) and spec.get("workspace"):
                spec = inherited.get(key, spec)
            package = spec.get("package", key) if isinstance(spec, dict) else key
            if package in UI_TRANSPORTS:
                problems.append(f"{rel} [{table}] {key}: move {package} transport into po-client")
    return problems


# Access adapters implement these ports and use their DTOs and pure
# conversions. A new dependency on an Application workflow needs inversion,
# including an alias, a glob import, or a call via a parent module.
ACCESS_CONTRACTS = frozenset("""
    chat::ConversationHistorySource chat::ConversationHistoryState
    chat::domain::runtime_inventory::runtime_inventory
    computers::Availability computers::Device computers::Operation
    computers::RelayRoute computers::valid_id computers::parse_catalog
    computers::ConnectionTarget computers::ConnectionTarget::Local
    computers::ConnectionTarget::remote computers::ConnectionTarget::cloud
    computers::WorkspaceTarget computers::WorkspaceTarget::Cloud computers::WorkspaceTarget::Remote
    screen::CloudScreenPlan screen::DisplayInfo screen::PreviewGroup
    screen::ScreenCapabilities screen::ScreenFailure screen::SelectionError
    workspace::Workspace workspace::local::ImportFile workspace::local::ImportSource
    workspace::local::Workspace::read_import_source workspace::local::Workspace::keep_both_name
    workspace::local::decode_text_bytes workspace::local::encode_with_roundtrip_guard
""".split())


# The compiler prevents native views and bridges from invoking these raw
# operations, including through renamed imports. Keep the API crate-private.
INTERNAL_CLOUD_OPERATIONS = {
    "catalog/native.rs": ("read_projects", "last_activity"),
    "projects/mod.rs": (
        "list_root_entries", "create_project", "create_project_with_appearance",
        "update_project_sandbox",
        "update_project", "delete_project", "project_members",
        "add_project_member", "remove_project_member",
    ),
    "projects/publication/git.rs": ("reviewed_remotes", "detach"),
    "computers/mod.rs": ("server_chat_page", "list_server_chat_sessions", "mobile_push"),
    "computers/sandbox.rs": ("fetch_project_sandbox", "update_project_sandbox", "fetch"),
    "devices/clients.rs": ("list", "revoke"),
    "history/native.rs": ("read_page", "read_detail"),
    "organizations/mod.rs": (
        "create_space", "rename_space", "members", "invite",
        "set_member_role", "remove_member", "transfer_ownership",
    ),
    "billing/mod.rs": (
        "access", "summary", "usage", "change_add_on", "operations", "operation",
        "quote_plan", "quote_seats",
        "checkout", "apply", "stop_renewal", "resume_renewal", "portal",
    ),
    "presence.rs": ("heartbeat",),
    "repository.rs": ("authorize",),
    "workbench/opening.rs": ("prepare",),
    "workspace_agents.rs": ("links", "sessions"),
}


INTERNAL_SERVER_OPERATIONS = {
    "agent/channel/client.rs": ("projects", "projects_for_grant", "sync_local_directory"),
}


def exposed_operations(root: Path) -> list[str]:
    problems = []
    modules = {
        "cloud_access": INTERNAL_CLOUD_OPERATIONS,
        "server_access": INTERNAL_SERVER_OPERATIONS,
    }
    for file, names in (
        (root / "client/src" / module / rel, names)
        for module, operations in modules.items()
        for rel, names in operations.items()
    ):
        if not file.is_file():
            continue
        source = rust_paths.strip(file.read_text(encoding="utf-8"))
        for name in names:
            if re.search(rf"\bpub\s+(?:async\s+)?fn\s+{name}\b", source):
                problems.append(
                    f"{file.relative_to(root)}: {name} must stay crate-private. Expose a use case in Application."
                )
    return problems


def client_access_problems(root: Path) -> list[str]:
    """Application composes capabilities. Neither native access module imports the other."""
    client = root / "client"
    problems = exposed_operations(root)
    for layer, other in (("cloud_access", "server_access"), ("server_access", "cloud_access")):
        for path in sorted((client / "src" / layer).rglob("*.rs")):
            issues = set()
            for ref in rust_paths.paths(client, path):
                if ref[:2] == ["crate", other]:
                    issues.add(
                        f"{layer} imports {'::'.join(ref)}. "
                        "Compose both operations in application or share their transport contract."
                    )
                if ref[:2] == ["crate", "application"]:
                    contract = "::".join(ref[2:])
                    if contract not in ACCESS_CONTRACTS and not contract.startswith(
                        ("workspace::contracts::", "workspace::ports::")
                    ):
                        issues.add(
                            f"{layer} imports Application workflow {'::'.join(ref)}. "
                            "Inject a port and keep coordination in Application."
                        )
            if issues:
                problems.append(f"{path.relative_to(root)}: " + " ".join(sorted(issues)))
    return problems


def scan(root: Path = ROOT) -> list[str]:
    root_manifest = load(root / "Cargo.toml") if (root / "Cargo.toml").is_file() else {}
    inherited = root_manifest.get("workspace", {}).get("dependencies", {})
    desktop = desktop_crates(root)
    problems = native_client_dependencies(root, inherited)
    problems.extend(client_access_problems(root))
    for layer, reach in REACH.items():
        manifests = [path for pattern in CRATES[layer] for path in root.glob(pattern)]
        for manifest_path in sorted(manifests):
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
                if layer == "server" and not table.endswith("dev-dependencies") and package in CLIENT_PACKAGES:
                    problems.append(
                        f"{where}: the Server application may not depend on the client (only its tests may)"
                    )
                if (
                    package_name(manifest_path) in NO_ENGINE_PACKAGES
                    and not table.endswith("dev-dependencies")
                    and package in ENGINE_PACKAGES
                ):
                    enablers = features_enabling(load(manifest_path), key)
                    optional = isinstance(spec, dict) and spec.get("optional") is True
                    others = sorted(set(enablers) - TEST_TOOLING_FEATURES)
                    who = "the phone bridge" if package_name(manifest_path) in MOBILE_PACKAGES else "the client"
                    if not optional:
                        problems.append(
                            f"{where}: {who} may not link the Agent engine (only its tests may)"
                        )
                    elif others:
                        problems.append(
                            f"{where}: {who} may not link the Agent engine (only its tests may;"
                            f" feature {', '.join(others)} turns it on)"
                        )
                if "path" in spec:
                    target = base / spec["path"]
                    package = package_name(target / "Cargo.toml") or package
                    reached = layer_of(root, target)
                    # Bilateral protocol tests start a real runtime on loopback.
                    # A dev dependency never enters a release or capture binary.
                    fixture = (
                        table.endswith("dev-dependencies")
                        and package_name(manifest_path) in NO_ENGINE_PACKAGES
                        and reached == "server"
                        and package in {"po-server-runtime", "po-server-files"}
                    )
                    if reached not in reach and not fixture and not (
                        layer == "server" and reached == "client"
                        and (table.endswith("dev-dependencies") or package in CLIENT_PACKAGES)
                    ):
                        problems.append(f"{where}: path {spec['path']} leaves {'/'.join(reach)}")
                if package == "gpui" or package.startswith("gpui-"):
                    problems.append(f"{where}: GPUI crate {package}")
                elif package in desktop:
                    problems.append(f"{where}: desktop crate {package}")
    problems.extend(engine_startup_problems(root))
    return problems


def engine_startup_problems(root: Path) -> list[str]:
    """A Server owns one production engine. Every channel borrows its handle."""
    entry = "server/modules/agent-runtime/src/runtime/serve.rs"
    fixture = "desktop/app/src/features/session_ports/test_engine.rs"
    problems: list[str] = []
    for base in ("server/modules/agent-runtime/src", "server/runtime/src", "server/app/src", "desktop/app/src"):
        for source in sorted((root / base).rglob("*.rs")):
            rel = source.relative_to(root).as_posix()
            if rel in {entry, fixture}:
                continue
            for number, line in enumerate(source.read_text(encoding="utf-8").splitlines(), 1):
                if re.search(r"\bstart_production_engine\b", line.split("//", 1)[0]):
                    problems.append(f"{rel}:{number}: use the Server's existing Agent engine")
    return problems


def engine_references(root: Path = ROOT) -> dict[str, int]:
    """Per client source file, how many times it reaches the Agent engine."""
    counts: Counter[str] = Counter()
    for source in CLIENT_SOURCES:
        base = root / source
        if not base.is_dir():
            continue
        for path in sorted(base.rglob("*.rs")):
            rel = path.relative_to(root).as_posix()
            for line in path.read_text(encoding="utf-8").splitlines():
                if line.strip() in ENGINE_ALIASES:
                    continue
                for match in ENGINE_REFERENCE.finditer(line):
                    if match.group(1) not in CONTRACT_MODULES:
                        counts[rel] += 1
    return dict(sorted(counts.items()))


def engine_product_problems(root: Path = ROOT) -> list[str]:
    """The Agent engine crate holds, names or depends on no product."""
    problems = []
    manifest = root / ENGINE_DIR / "Cargo.toml"
    if manifest.is_file():
        rel = manifest.relative_to(root).as_posix()
        for table, key, spec in dependencies(load(manifest)):
            package = spec.get("package", key) if isinstance(spec, dict) else key
            if package == PROVIDERS_PACKAGE:
                problems.append(
                    f"{rel} [{table}] {key}: the Agent engine may not depend on the products"
                )
    source = root / ENGINE_DIR / "src"
    if source.is_dir():
        for path in sorted(source.rglob("*.rs")):
            rel = path.relative_to(root).as_posix()
            for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
                code = line.split("//", 1)[0]
                if PRODUCT_MODULE.search(code):
                    problems.append(f"{rel}:{number}: names a product module (crate::agent::runtimes)")
    products = source / "agent" / "runtimes"
    if products.is_dir():
        problems.append(
            f"{products.relative_to(root).as_posix()}: product code inside the Agent engine"
            " (move it to agent/providers)"
        )
    return problems


def load_engine_baseline(root: Path = ROOT) -> dict[str, int]:
    path = root / ENGINE_BASELINE
    if not path.is_file():
        return {}
    return json.loads(path.read_text(encoding="utf-8"))


def engine_problems(root: Path = ROOT) -> list[str]:
    baseline = load_engine_baseline(root)
    problems = []
    for rel, count in engine_references(root).items():
        allowed = baseline.get(rel, 0)
        if count > allowed:
            problems.append(
                f"{rel}: {count} Agent engine reference(s), baseline {allowed}"
                " (reach the Agent engine through the Server protocol)"
            )
    return problems


def retired_name_problems(root: Path = ROOT) -> list[str]:
    """Retired compatibility layer names must not reappear anywhere in the repo."""
    problems = []
    for path in sorted(root.rglob("*")):
        rel_parts = path.relative_to(root).parts
        if any(part in RETIRED_NAME_SKIP_DIRS for part in rel_parts):
            continue
        if not path.is_file() or path.suffix not in RETIRED_NAME_TEXT_SUFFIXES:
            continue
        rel = path.relative_to(root).as_posix()
        if rel in RETIRED_NAME_SKIP_FILES:
            continue
        text = path.read_text(encoding="utf-8", errors="ignore")
        for label, pattern in RETIRED_NAME_PATTERNS:
            for number, line in enumerate(text.splitlines(), 1):
                if pattern.search(line):
                    problems.append(f"{rel}:{number}: retired name {label}")
                    break
    return problems


def transitive_engine_dependency_problems(root: Path = ROOT) -> list[str]:
    """Neither `po-mobile` nor non-test `po-client` may reach `po-agent` or
    `po-providers` directly or transitively through workspace dependencies."""
    root_manifest = load(root / "Cargo.toml") if (root / "Cargo.toml").is_file() else {}
    inherited = root_manifest.get("workspace", {}).get("dependencies", {})
    graph: dict[str, list[str]] = {}
    patterns = [pattern for group in CRATES.values() for pattern in group]
    for pattern in [*patterns, "desktop/*/Cargo.toml"]:
        for manifest_path in sorted(root.glob(pattern)):
            manifest = load(manifest_path)
            name = manifest.get("package", {}).get("name")
            if not name:
                continue
            edges: list[str] = []
            for table, key, spec in dependencies(manifest):
                if table.endswith("dev-dependencies"):
                    continue
                if isinstance(spec, dict) and spec.get("workspace"):
                    shared = inherited.get(key, {})
                    if isinstance(shared, str):
                        shared = {"version": shared}
                    spec = {**shared, **{k: v for k, v in spec.items() if k != "workspace"}}
                if isinstance(spec, str):
                    spec = {"version": spec}
                if isinstance(spec, dict) and spec.get("optional") is True:
                    enablers = set(features_enabling(manifest, key))
                    if enablers and enablers.issubset(TEST_TOOLING_FEATURES):
                        continue
                package = spec.get("package", key)
                if "path" in spec:
                    base = root if (isinstance(manifest.get(table, {}).get(key), dict) and manifest.get(table, {}).get(key).get("workspace")) else manifest_path.parent
                    resolved = package_name(base / spec["path"] / "Cargo.toml")
                    if resolved:
                        package = resolved
                if package not in edges:
                    edges.append(package)
            graph[name] = edges

    problems: list[str] = []
    for start in sorted(NO_ENGINE_PACKAGES):
        if start not in graph:
            continue
        queue: list[list[str]] = [[start]]
        visited = {start}
        found_paths: list[str] = []
        while queue:
            path = queue.pop(0)
            node = path[-1]
            for dep in graph.get(node, ()):
                next_path = [*path, dep]
                if dep in ENGINE_PACKAGES:
                    found_paths.append(" -> ".join(next_path))
                elif dep not in visited and dep in graph:
                    visited.add(dep)
                    queue.append(next_path)
        for chain in sorted(set(found_paths)):
            problems.append(
                f"{start}: reaches Agent engine transitively ({chain}); clients and mobile must not link po-agent/po-providers"
            )
    return problems


def _is_test_only_desktop_path(rel: str) -> bool:
    parts = Path(rel).parts
    name = Path(rel).name
    return (
        "tests" in parts
        or name in {"tests.rs", "fixture.rs", "fixtures.rs", "testing.rs", "lab.rs"}
        or name.endswith("_tests.rs")
    )


def desktop_ui_boundary_problems(root: Path = ROOT) -> list[str]:
    """Desktop UI modules outside the composition root / Server entry points may
    not reach the Agent engine internals or call `po_providers::install()`."""
    base = root / DESKTOP_UI_DIR
    if not base.is_dir():
        return []
    problems: list[str] = []
    for path in sorted(base.rglob("*.rs")):
        rel = path.relative_to(root).as_posix()
        if rel in DESKTOP_ENGINE_ALLOWLIST:
            continue
        is_test_file = _is_test_only_desktop_path(rel)
        patterns = (
            DESKTOP_UI_FORBIDDEN_PATTERNS
            if is_test_file
            else DESKTOP_UI_FORBIDDEN_PATTERNS + DESKTOP_UI_PROD_ONLY_FORBIDDEN
        )
        in_cfg_test = False
        lines = path.read_text(encoding="utf-8").splitlines()
        for idx, line in enumerate(lines):
            number = idx + 1
            code = line.split("//", 1)[0]
            if not is_test_file and re.search(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]", code):
                # Only treat an inline `#[cfg(test)] mod ... {` block as the
                # test tail of a production file, never top-of-file
                # `#[cfg(test)] mod fixtures;` declarations or single-line items.
                lookahead = " ".join(
                    lines[j].split("//", 1)[0].strip()
                    for j in range(idx, min(idx + 3, len(lines)))
                )
                if re.search(r"\bmod\s+[A-Za-z_][A-Za-z0-9_]*\s*\{", lookahead):
                    in_cfg_test = True
            active_patterns = DESKTOP_UI_FORBIDDEN_PATTERNS if in_cfg_test else patterns
            for label, pattern in active_patterns:
                if pattern.search(code):
                    problems.append(
                        f"{rel}:{number}: forbidden desktop UI engine reference `{label}` (use po-client / po-contracts instead)"
                    )
                    break
    return problems


def main() -> int:
    if "--write-baseline" in sys.argv[1:]:
        counts = engine_references(ROOT)
        (ROOT / ENGINE_BASELINE).write_text(json.dumps(counts, indent=2) + "\n", encoding="utf-8")
        print(f"client engine baseline: {sum(counts.values())} references in {len(counts)} files")
        return 0
    problems = scan(ROOT)
    if problems:
        print("invalid native package dependencies:")
        for problem in problems:
            print(f"  {problem}")
        return 1
    transitive = transitive_engine_dependency_problems(ROOT)
    if transitive:
        print("mobile / client must not depend on po-agent or po-providers:")
        for problem in transitive:
            print(f"  {problem}")
        return 1
    desktop_ui = desktop_ui_boundary_problems(ROOT)
    if desktop_ui:
        print("desktop UI modules must not reach Agent engine internals:")
        for problem in desktop_ui:
            print(f"  {problem}")
        return 1
    products = engine_product_problems(ROOT)
    if products:
        print("the Agent engine must hold no product:")
        for problem in products:
            print(f"  {problem}")
        return 1
    engine = engine_problems(ROOT)
    if engine:
        print("the client must not reach further into the Agent engine:")
        for problem in engine:
            print(f"  {problem}")
        return 1
    retired = retired_name_problems(ROOT)
    if retired:
        print("retired compatibility layer names must not appear:")
        for problem in retired:
            print(f"  {problem}")
        return 1
    count = sum(1 for group in CRATES.values() for pattern in group for _ in ROOT.glob(pattern))
    print(f"native dependencies: {count} crates, none on GPUI or the desktop")
    return 0


if __name__ == "__main__":
    sys.exit(main())
