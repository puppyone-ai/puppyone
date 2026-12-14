#!/usr/bin/env python3
"""Prepare a disposable Host folder, exercise it from another PC, or check a 3x3 report."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import uuid

ROOT = Path(__file__).resolve().parents[1]
SYSTEMS = {"darwin": "macOS", "win32": "Windows", "linux": "Linux"}
TEST = ("workspace::hosts::e2e_live_tests::"
        "an_installed_host_serves_a_disposable_cross_platform_workspace")


def prepare(parent):
    code = str(uuid.uuid4())
    folder = parent.resolve(strict=True) / f"PuppyOne-check-{code}"
    folder.mkdir(mode=0o700)
    (folder / "分享方.txt").write_bytes(f"{sys.platform}\r\n{code}\r\n".encode())
    print(f"Share only {folder} using its original name. Permit editing.")
    print("For the Agent test, also enable Agent on this folder.")
    print(f"Pair code for the other computer  {code}")
    return folder


def check(args):
    for name in ("ACCEPT_API", "ACCEPT_ACCOUNT_FILE", "ACCEPT_SUPABASE_FILE"):
        if not os.environ.get(name):
            raise ValueError(f"Set {name} explicitly for the test account")
    mode = "agent" if args.provider else "files"
    code = str(args.code)
    env = dict(os.environ, PUPPYONE_PAIR_CHECK=code, PUPPYONE_PAIR_MODE=mode,
               PUPPYONE_PAIR_PROVIDER=args.provider or "")
    command = ["cargo", "test", "--locked", "-p", "po-workspace", "--lib",
               "--features", "live-tests", "--", "--exact", TEST, "--nocapture"]
    # The live runner also asks the sharing user to withdraw permissions.
    # Keep those prompts visible and retain only the success marker.
    marker = None
    with subprocess.Popen(command, cwd=ROOT, env=env, stdout=subprocess.PIPE,
                          text=True, encoding="utf-8", errors="replace") as proc:
        for line in proc.stdout:
            print(line, end="", flush=True)
            if line.startswith("PAIR_OK "):
                marker = line.split()
        if proc.wait() or not marker or len(marker) != 5:
            raise ValueError("Missing verified pair result")
    _, client, host, reported_mode, reported_code = marker
    if (client, reported_mode, reported_code) != (sys.platform, mode, code) or host not in SYSTEMS:
        raise ValueError("Mismatched pair result")
    args.results.mkdir(parents=True, exist_ok=True)
    report = dict(client=client, host=host, mode=mode, code=code, suite=1)
    with (args.results / f"{code}.json").open("x", encoding="utf-8") as output:
        json.dump(report, output)
    print(f"Verified {SYSTEMS[client]} → {SYSTEMS[host]} ({mode})")


def matrix(results):
    if not results.is_dir():
        raise ValueError("Expected a directory of pair results from this build")
    seen = set()
    for path in results.glob("*.json"):
        data = json.loads(path.read_text(encoding="utf-8"))
        if not isinstance(data, dict) or data.get("suite") != 1 or data.get("code") != path.stem:
            raise ValueError(f"Invalid pair report {path}")
        if str(uuid.UUID(path.stem)) != path.stem:
            raise ValueError(f"Invalid pair code {path}")
        case = (data.get("client"), data.get("host"), data.get("mode"))
        if case[0] not in SYSTEMS or case[1] not in SYSTEMS or case[2] not in ("files", "agent"):
            raise ValueError(f"Invalid pair labels {path}")
        seen.add(case)
    print("Client → Host     Files only    Agent")
    for client, a in SYSTEMS.items():
        for host, b in SYSTEMS.items():
            row = ["pass" if (client, host, mode) in seen else "missing"
                   for mode in ("files", "agent")]
            print(f"{a:7} → {b:7}   {row[0]:10}    {row[1]}")
    return len(seen) == 2 * len(SYSTEMS) ** 2


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("prepare").add_argument("parent", type=Path)
    runner = sub.add_parser("check")
    runner.add_argument("code", type=uuid.UUID)
    runner.add_argument("results", type=Path)
    runner.add_argument("--provider", help="Opt into one actual model turn on the Host (may incur cost)")
    sub.add_parser("matrix").add_argument("results", type=Path)
    args = parser.parse_args()
    try:
        if args.command == "matrix":
            return 0 if matrix(args.results) else 1
        if sys.platform not in SYSTEMS:
            raise ValueError("Unsupported desktop OS")
        if args.command == "prepare":
            prepare(args.parent)
        else:
            check(args)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    return 0


if __name__ == "__main__":
    sys.exit(main())
