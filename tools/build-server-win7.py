"""Build the standalone x64 Execute-only Server with nightly + rust-src and MSVC."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess


ROOT = Path(__file__).resolve().parents[1]
TARGET = "x86_64-win7-windows-msvc"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config", type=Path, help="Optional Cargo config for the linker and SDK")
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--llvm-readobj", default=shutil.which("llvm-readobj"))
    args = parser.parse_args()
    # The stock SP1 image lacks the newer Visual C++ runtime.
    target_dir = ROOT / "target" / "win7"
    cmd = ["cargo", "+nightly", "rustc", "-Z", "build-std", "--locked",
           "--target", TARGET, "--target-dir", str(target_dir),
           "-p", "puppyone-server", "--bin", "puppyone-server",
           "--no-default-features", "--features", "execute",
           "--config", f'target.{TARGET}.rustflags=["-C","target-feature=+crt-static"]']
    if args.config:
        cmd.extend(["--config", str(args.config.resolve())])
    if args.offline:
        cmd.append("--offline")
    if args.release:
        cmd.append("--release")
    # MSVC can otherwise resolve CoTaskMemFree from combase (Windows 8+).
    # Pass this library before dependency-provided import libraries.
    cmd.extend(["--", "-l", "dylib=ole32"])
    env = os.environ.copy()
    env.setdefault("CARGO_PROFILE_DEV_DEBUG", "0")
    subprocess.run(cmd, cwd=ROOT, env=env, check=True)
    exe = target_dir / TARGET / ("release" if args.release else "debug") / "puppyone-server.exe"
    if args.llvm_readobj:
        imports = subprocess.check_output([args.llvm_readobj, "--coff-imports", str(exe)],
                                          text=True).lower()
        for item in ("combase.dll", "powerregistersuspendresumenotification",
                     "vcruntime140", "api-ms-win-crt-", "getsystemtimepreciseasfiletime",
                     "bcryptprimitives.dll", "waitonaddress"):
            if item in imports:
                raise SystemExit(f"Unsupported Windows 7 import: {item}")
    else:
        print("llvm-readobj unavailable. Static import check skipped.")
    print(exe)
    print("SHA256", hashlib.sha256(exe.read_bytes()).hexdigest())


if __name__ == "__main__":
    main()
