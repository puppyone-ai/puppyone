#!/usr/bin/env python3
"""Install and launch both Linux desktop formats under Xvfb.

By default CI builds a fixture. Release workflows pass the exact directory,
channel and version they will upload, so no second compilation is possible.
"""
import argparse
import hashlib
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "tools/release"))
import feed
import identity



def run(cmd, *, cwd=ROOT, env=None, check=True, capture=False, timeout=None):
    print(f"+ {' '.join(str(c) for c in cmd)}", flush=True)
    return subprocess.run(
        [str(c) for c in cmd],
        cwd=str(cwd),
        env=env,
        check=check,
        text=True,
        capture_output=capture,
        timeout=timeout,
    )


def cli_socket_path(data_dir: Path) -> Path:
    preferred = data_dir / "cli" / "control.sock"
    if len(str(preferred)) <= 103:
        return preferred
    digest = hashlib.sha256(str(data_dir).encode("utf-8")).hexdigest()[:16]
    return Path("/tmp") / f"puppyone-cli-{os.getuid()}" / f"{digest}.sock"


def unix_socket_hello(data_dir: Path, timeout_s: float = 25.0) -> dict:
    sock_path = cli_socket_path(data_dir)
    deadline = time.monotonic() + timeout_s
    last_err = None
    while time.monotonic() < deadline:
        if sock_path.exists():
            s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            s.settimeout(5.0)
            try:
                s.connect(str(sock_path))
                s.sendall(b'{"protocol":1,"type":"hello"}\n')
                s.shutdown(socket.SHUT_WR)
                chunks = bytearray()
                while True:
                    data = s.recv(4096)
                    if not data:
                        break
                    chunks.extend(data)
                return json.loads(chunks.decode("utf-8").strip())
            except OSError as exc:
                last_err = exc
            finally:
                s.close()
        time.sleep(0.15)
    raise TimeoutError(f"Timed out waiting for Linux CLI socket {sock_path}: {last_err}")


def launch_and_verify_cli_hello(cmd: list[str], label: str, expected_version: str, channel: str) -> None:
    data_dir = Path(tempfile.mkdtemp(prefix="po-cli-", dir="/tmp"))
    try:
        env = {
            **os.environ,
            "PUPPYONE_ISOLATED_HOST": "1", "PUPPYONE_RUST_DATA_DIR": str(data_dir),
            "XDG_RUNTIME_DIR": str(data_dir),
            "LIBGL_ALWAYS_SOFTWARE": "1",
        }
        full_cmd = ["xvfb-run", "-a", *cmd, "--puppyone-cli-launch"]
        print(f"+ {' '.join(full_cmd)}", flush=True)
        proc = subprocess.Popen(
            full_cmd,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            reply = unix_socket_hello(data_dir)
            print(f"[{label}] CLI hello reply: {reply}", flush=True)
            assert reply["ok"] is True, reply
            assert reply["protocol"] == 1, reply
            assert reply["app"]["version"] == expected_version, reply
            assert reply["app"]["channel"] == channel, reply
            out, err = proc.communicate(timeout=20)
            assert proc.returncode == 0, f"[{label}] exited {proc.returncode}: stdout={out} stderr={err}"
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.communicate(timeout=10)
                except subprocess.TimeoutExpired:
                    proc.kill()
    finally:
        shutil.rmtree(data_dir, ignore_errors=True)


def verify_desktop(cmd, label, channel, version):
    info = json.loads(run([*cmd, "--puppyone-build-identity"], capture=True, timeout=60).stdout)
    assert info["runtime"] == "gpui", info
    assert info["version"] == version, info
    assert info["channel"] == channel, info
    assert info["updateFeedUrl"] == identity.platform_feed(channel, "linux"), info
    launch_and_verify_cli_hello(cmd, label, version, channel)

    # Xvfb has no window manager or other apps. Require a mapped desktop
    # window on this fresh display, not just a responsive background socket.
    with tempfile.TemporaryDirectory(prefix="po-gui-") as data:
        env = {**os.environ, "HOME": data, "XDG_RUNTIME_DIR": data,
               "PUPPYONE_ISOLATED_HOST": "1", "PUPPYONE_RUST_DATA_DIR": data,
               "LIBGL_ALWAYS_SOFTWARE": "1"}
        env.pop("WAYLAND_DISPLAY", None)
        # AppImage may leave the desktop in a child of its launcher. Stop the
        # test process group before TemporaryDirectory removes its profile.
        run(["xvfb-run", "-a", "bash", "-ec", """
            setsid "$@" &
            app=$!
            stop_desktop() {
                kill -TERM -- "-$app" 2>/dev/null || kill "$app" 2>/dev/null || true
                for attempt in {1..50}; do
                    kill -0 -- "-$app" 2>/dev/null || break
                    if (( attempt == 50 )); then
                        kill -KILL -- "-$app" 2>/dev/null || true
                    fi
                    sleep 0.1
                done
                wait "$app" 2>/dev/null || true
            }
            trap stop_desktop EXIT
            timeout 60 xdotool search --sync --onlyvisible --maxdepth 1 --name '.+'
            kill -0 "$app"
        """, label, *cmd], env=env, timeout=75)


def verify_packages(release_dir, channel, version, work):
    stem = f"puppyone-{version}-linux-x64"
    deb = release_dir / (stem + ".deb")
    appimage = release_dir / (stem + ".AppImage")
    run(["sha256sum", "-c", "SHA256SUMS.txt"], cwd=release_dir)
    metadata = feed.parse((release_dir / f"{channel}-linux.yml").read_text(), target_os="linux")
    assert metadata["version"] == version and metadata["path"] == appimage.name, metadata
    assert {entry["url"]: (entry["sha512"], entry["size"]) for entry in metadata["files"]} == {
        file.name: (feed.sha512(file), file.stat().st_size) for file in (appimage, deb)
    }, metadata
    desktop = identity.policy(channel)["id"] + ".desktop"
    package = "puppyone" if channel == "stable" else "puppyone-internal"
    assert run(["dpkg-deb", "-f", deb, "Package"], capture=True).stdout.strip() == package
    run(["sudo", "dpkg", "-i", deb])
    try:
        assert Path("/usr/lib/puppyone/libpdfium.so").is_file()
        entry = Path("/usr/share/applications") / desktop
        assert "Exec=/usr/bin/puppy-one-rust %u" in entry.read_text()
        verify_desktop(["/usr/bin/puppy-one-rust"], "deb", channel, version)
    finally:
        run(["sudo", "dpkg", "-r", package])
    assert not Path("/usr/bin/puppy-one-rust").exists()

    run([appimage, "--appimage-extract"], cwd=work)
    root = work / "squashfs-root"
    assert (root / "usr/lib/libpdfium.so").is_file()
    assert "Exec=puppy-one-rust %u" in (root / desktop).read_text()
    verify_desktop([str(appimage), "--appimage-extract-and-run"], "appimage", channel, version)
    print("Linux .deb + .AppImage desktop and CLI smoke tests passed.", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release-dir", type=Path)
    parser.add_argument("--channel", choices=("internal", "stable"))
    parser.add_argument("--version")
    args = parser.parse_args()
    if any(vars(args).values()) and not all(vars(args).values()):
        parser.error("--release-dir, --channel and --version must be provided together")
    if sys.platform != "linux":
        raise SystemExit("smoke_linux_packages.py must run on Linux")

    with tempfile.TemporaryDirectory(prefix="puppyone-linux-smoke-") as tmp:
        work = Path(tmp)
        if args.release_dir:
            verify_packages(args.release_dir.resolve(), args.channel, args.version, work)
            return
        run([
            sys.executable, "tools/release/package.py", "--target", "linux", "--channel", "internal",
            "--build-number", "100", "--base-version", "0.4.90", "--out", work / "out",
        ], env={
            **os.environ,
            "VITE_DESKTOP_CLOUD_API_URL": "https://qubits-api.puppyone.ai/api/v1",
            "VITE_DESKTOP_CLOUD_WEB_URL": "https://qubits-try.puppyone.ai",
        })
        verify_packages(work / "out/internal", "internal", "0.4.90-internal.100", work)


if __name__ == "__main__":
    main()
