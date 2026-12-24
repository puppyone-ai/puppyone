"""Verify the full and Execute-only Host as independent Cargo builds."""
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

    minimal = ["-p", "puppyone-host", "--no-default-features", "--features", "execute"]
    tree = cargo("tree", *minimal, "--edges", "normal", "--prefix", "none", capture=True)
    packages = {line.split()[0] for line in tree.splitlines() if line.strip()}
    forbidden = {"po-host-agent-runtime", "po-agent", "po-providers", "po-client",
                 "po-app", "puppyone-stream"}
    unexpected = packages & forbidden | {p for p in packages if p.startswith("gpui")}
    if unexpected or not {"po-host-core", "po-host-execute"} <= packages:
        raise SystemExit(f"Unexpected Execute-only dependencies: {sorted(unexpected)}")
    cargo("test", *minimal)
    cargo("test", "-p", "puppyone-host", "-p", "po-host-core", "-p", "po-host-execute",
          "-p", "po-host-agent-runtime")
    cargo("test", "-p", "po-workspace", "--lib", "--", "hosts::")


if __name__ == "__main__":
    main()
