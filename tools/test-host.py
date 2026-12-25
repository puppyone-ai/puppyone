"""Verify Host assembly, isolation and the three supported build profiles."""
from pathlib import Path
import argparse
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--offline", action="store_true")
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

    standalone = ["-p", "puppyone-host", "--no-default-features", "--features"]
    modules = {"files", "git", "terminal", "screen", "agent-runtime"}
    profiles = {
        "execute": set(),
        "files": {"files"},
        "git": {"files", "git"},
        "terminal": {"files", "terminal"},
        "screen": {"screen"},
        "agent-runtime": {"agent-runtime", "files"},
        "human-agent": modules - {"agent-runtime"},
        "full": modules,
        # The existing headless cloud artifact has a separate media service.
        "agent-runtime,git,terminal": modules - {"screen"},
    }
    for profile, enabled in profiles.items():
        tree = cargo("tree", *standalone, profile, "--edges", "normal", "--prefix", "none",
                     capture=True)
        packages = {line.split()[0] for line in tree.splitlines() if line.strip()}
        expected = {"po-host-" + name for name in enabled | {"core", "execute"}}
        actual = {name for name in packages if name.startswith("po-host-")}
        forbidden = {"po-client", "po-app"}
        if "agent-runtime" not in enabled:
            forbidden |= {"po-agent", "po-providers"}
        if "screen" not in enabled:
            forbidden.add("puppyone-stream")
        unexpected = packages & forbidden | {p for p in packages if p.startswith("gpui")}
        if unexpected or expected != actual:
            raise SystemExit(f"{profile}: unexpected dependencies {sorted(unexpected | (expected ^ actual))}")

    for profile in ("execute", "human-agent"):
        cargo("test", *standalone, profile)
    for profile in ("files", "agent-runtime,git,terminal"):
        cargo("test", *standalone, profile, "--test", "integration_modules")
    cargo("test", "-p", "puppyone-host", "-p", "po-host-core", "-p", "po-host-execute",
          "-p", "po-host-files", "-p", "po-host-git", "-p", "po-host-screen",
          "-p", "po-host-terminal", "-p", "po-host-agent-runtime")
    cargo("test", "-p", "po-workspace", "--lib", "--", "hosts::")


if __name__ == "__main__":
    main()
