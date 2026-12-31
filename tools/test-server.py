"""Verify Server assembly, isolation and the supported build profiles."""
from pathlib import Path
import argparse
import os
import subprocess
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--tree-only", action="store_true", help="Verify just the normal dependency graph for every profile")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]

    def cargo(command, *options, capture=False):
        cmd = ["cargo", command, "--locked"]
        if args.offline:
            cmd.append("--offline")
        cmd.extend(options)
        print("+", " ".join(cmd), flush=True)
        return subprocess.run(cmd, cwd=root, check=True, text=True,
                              stdout=subprocess.PIPE if capture else None).stdout

    standalone = ["-p", "puppyone-server", "--no-default-features", "--features"]
    modules = {"execute", "files", "git", "terminal", "screen", "agent-runtime", "apps"}
    profiles = {
        "apps": {"apps"},
        "execute": {"execute"},
        "files": {"execute", "files"},
        "git": {"execute", "files", "git"},
        "terminal": {"execute", "files", "terminal"},
        "screen": {"screen"},
        "agent-runtime": {"execute", "agent-runtime", "files"},
        "human-agent": modules - {"agent-runtime", "apps"},
        "full": modules,
        # The existing headless cloud artifact has a separate media service.
        "agent-runtime,git,terminal": modules - {"screen", "apps"},
        "agent-runtime,git,terminal,apps": modules - {"screen"},
    }
    for profile, enabled in profiles.items():
        tree = cargo("tree", *standalone, profile, "--edges", "normal", "--prefix", "none",
                     capture=True)
        packages = {line.split()[0] for line in tree.splitlines() if line.strip()}
        expected = {"po-server-" + name for name in enabled | {"runtime", "ports"}}
        actual = {name for name in packages if name.startswith("po-server-")}
        forbidden = {"po-client", "po-app"}
        if "agent-runtime" not in enabled:
            forbidden |= {"po-agent", "po-providers"}
        if "screen" not in enabled:
            forbidden.add("puppyone-stream")
        unexpected = packages & forbidden | {p for p in packages if p.startswith("gpui")}
        if unexpected or expected != actual:
            raise SystemExit(f"{profile}: unexpected dependencies {sorted(unexpected | (expected ^ actual))}")

    if args.tree_only:
        return

    # This crate has its own lockfile for the Cloud mirror. A workspace
    # build links the library without running its tests.
    probes = ["--features", "x11-probes"] if sys.platform == "linux" else []
    cargo("test", "--manifest-path", "server/modules/screen/stream/Cargo.toml",
          "--target-dir", os.getenv("CARGO_TARGET_DIR", str(root / "target")), *probes)

    for profile in ("execute", "screen", "human-agent"):
        cargo("test", *standalone, profile)
    for profile in ("apps", "files", "agent-runtime,git,terminal,apps"):
        cargo("test", *standalone, profile, "--test", "integration_modules")
    cargo("test", "-p", "puppyone-server", "-p", "po-server-runtime", "-p", "po-server-execute",
          "-p", "po-server-files", "-p", "po-server-git", "-p", "po-server-screen",
          "-p", "po-server-apps", "-p", "po-packages", "-p", "po-server-terminal", "-p", "po-server-agent-runtime")
    cargo("test", "-p", "po-client", "--lib", "--", "server_access::", "cloud_access::devices::", "application::computers::", "application::screen::")


if __name__ == "__main__":
    main()
