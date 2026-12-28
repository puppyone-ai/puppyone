#!/usr/bin/env python3
"""End-to-end Windows NSIS packaging, Authenticode signing, silent install,
CLI Named Pipe handshake, local-feed self-update, and clean uninstall smoke test.

Intended for Windows CI (`windows-2025`):
  1. Generates a temporary self-signed Authenticode certificate (`CN=PuppyOne`),
     trusts it on the disposable runner, and cleans it up in `finally`.
  2. Packages v1 (`0.4.90`) and v2 (`0.4.91`) signed NSIS installers via
     `tools/release/package.py --target windows --channel stable`.
  3. Silently installs v1 (`/S`), checks installed files, `pdfium.dll`, HKCU
     URL scheme registration, and `--puppyone-build-info`.
  4. Launches the installed `puppy-one-rust.exe --puppyone-cli-launch` with an
     isolated `PUPPYONE_RUST_DATA_DIR`, connects to its Windows Named Pipe, and
     verifies the `hello` protocol v1 JSON response and clean process exit.
  5. Serves v2 (`stable.yml` + signed NSIS `.exe`) over local HTTP and runs
     the Rust `po-platform` Windows updater smoke test (`updates::check` ->
     `updates::download` -> `Backend::prepare` with `WinVerifyTrust` & publisher
     check -> PowerShell out-of-process `/S` update helper), verifying the
     installed binary upgraded cleanly to `0.4.91`.
  6. Runs `Uninstall.exe /S` and verifies installation directory and HKCU
     registry cleanup.
"""
import argparse
import ctypes
import functools
import hashlib
import http.server
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

if sys.platform == 'win32':
    import winreg

ROOT = Path(__file__).resolve().parents[4]

# Each -NoProfile process starts a fresh session. The PKI cmdlets can be
# available before the Security module has mounted the Cert: provider.
CERT_SESSION = """
$ErrorActionPreference = 'Stop'
Import-Module Microsoft.PowerShell.Security -ErrorAction Stop
Get-PSDrive -Name Cert -PSProvider Certificate -ErrorAction Stop | Out-Null
"""


def run(cmd, *, env=None, check=True, capture=False, timeout=None):
    print(f"+ {' '.join(str(c) for c in cmd)}", flush=True)
    res = subprocess.run(
        [str(c) for c in cmd],
        cwd=str(ROOT),
        env=env,
        check=False,
        text=True,
        capture_output=capture,
        timeout=timeout,
    )
    if check and res.returncode != 0:
        if capture:
            if res.stdout:
                print(res.stdout, file=sys.stderr, flush=True)
            if res.stderr:
                print(res.stderr, file=sys.stderr, flush=True)
        raise subprocess.CalledProcessError(res.returncode, cmd, res.stdout, res.stderr)
    return res


def create_ci_signing_cert(pfx_path: Path, password: str) -> str:
    # Install the temporary CI root certificate into LocalMachine\Root (non-interactive;
    # CurrentUser\Root pops up a confirmation dialog that fails in headless CI).
    script = CERT_SESSION + """
$cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=PuppyOne' -CertStoreLocation 'Cert:\\CurrentUser\\My' -NotAfter (Get-Date).AddDays(2)
$pwd = ConvertTo-SecureString -String $env:CI_PFX_PASSWORD -Force -AsPlainText
Export-PfxCertificate -Cert $cert -FilePath $env:CI_PFX_PATH -Password $pwd | Out-Null
$cer = Join-Path (Split-Path $env:CI_PFX_PATH) 'ci-signing.cer'
Export-Certificate -Cert $cert -FilePath $cer | Out-Null
Import-Certificate -FilePath $cer -CertStoreLocation 'Cert:\\LocalMachine\\Root' | Out-Null
Write-Output $cert.Thumbprint
"""
    res = run(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script],
        env={**os.environ, 'CI_PFX_PATH': str(pfx_path), 'CI_PFX_PASSWORD': password},
        capture=True,
        timeout=60,
    )
    thumbprint = res.stdout.strip().splitlines()[-1].strip()
    if not thumbprint:
        raise RuntimeError(f"Failed to create CI signing certificate: {res.stderr}")
    print(f"Created and trusted temporary CI Authenticode cert: {thumbprint}", flush=True)
    return thumbprint


def remove_ci_signing_cert(thumbprint: str) -> None:
    if not thumbprint:
        return
    script = CERT_SESSION + f"""
Get-ChildItem 'Cert:\\CurrentUser\\My\\{thumbprint}' -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
Get-ChildItem 'Cert:\\LocalMachine\\Root\\{thumbprint}' -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
"""
    run(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script],
        check=False,
        timeout=30,
    )


def named_pipe_hello(data_dir: Path, timeout_s: float = 20.0) -> dict:
    token = hashlib.sha256(str(data_dir).encode("utf-8")).hexdigest()[:24]
    pipe_name = rf"\\.\pipe\puppyone-cli-{token}"
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

    GENERIC_READ = 0x80000000
    GENERIC_WRITE = 0x40000000
    OPEN_EXISTING = 3
    INVALID_HANDLE_VALUE = ctypes.c_void_p(-1).value

    kernel32.CreateFileW.argtypes = [
        ctypes.c_wchar_p,
        ctypes.c_uint32,
        ctypes.c_uint32,
        ctypes.c_void_p,
        ctypes.c_uint32,
        ctypes.c_uint32,
        ctypes.c_void_p,
    ]
    kernel32.CreateFileW.restype = ctypes.c_void_p
    kernel32.WaitNamedPipeW.argtypes = [ctypes.c_wchar_p, ctypes.c_uint32]
    kernel32.WaitNamedPipeW.restype = ctypes.c_int
    kernel32.WriteFile.argtypes = [
        ctypes.c_void_p,
        ctypes.c_void_p,
        ctypes.c_uint32,
        ctypes.POINTER(ctypes.c_uint32),
        ctypes.c_void_p,
    ]
    kernel32.WriteFile.restype = ctypes.c_int
    kernel32.ReadFile.argtypes = [
        ctypes.c_void_p,
        ctypes.c_void_p,
        ctypes.c_uint32,
        ctypes.POINTER(ctypes.c_uint32),
        ctypes.c_void_p,
    ]
    kernel32.ReadFile.restype = ctypes.c_int
    kernel32.CloseHandle.argtypes = [ctypes.c_void_p]
    kernel32.CloseHandle.restype = ctypes.c_int

    deadline = time.monotonic() + timeout_s
    handle = INVALID_HANDLE_VALUE
    while time.monotonic() < deadline:
        kernel32.WaitNamedPipeW(pipe_name, 250)
        h = kernel32.CreateFileW(
            pipe_name,
            GENERIC_READ | GENERIC_WRITE,
            0,
            None,
            OPEN_EXISTING,
            0,
            None,
        )
        if h != INVALID_HANDLE_VALUE:
            handle = h
            break
        time.sleep(0.1)

    if handle == INVALID_HANDLE_VALUE:
        raise TimeoutError(f"Timed out connecting to Windows CLI Named Pipe {pipe_name}")

    try:
        payload = b'{"protocol":1,"type":"hello"}\n'
        written = ctypes.c_uint32(0)
        ok = kernel32.WriteFile(handle, payload, len(payload), ctypes.byref(written), None)
        if not ok or written.value != len(payload):
            raise OSError(f"WriteFile failed (err={ctypes.get_last_error()})")

        chunks = bytearray()
        buf = ctypes.create_string_buffer(4096)
        while b"\n" not in chunks:
            read_n = ctypes.c_uint32(0)
            ok = kernel32.ReadFile(handle, buf, len(buf), ctypes.byref(read_n), None)
            if not ok or read_n.value == 0:
                break
            chunks.extend(buf.raw[: read_n.value])
        line = chunks.split(b"\n", 1)[0].decode("utf-8").strip()
        return json.loads(line)
    finally:
        kernel32.CloseHandle(handle)


def check_hkcu_key_exists(subkey: str) -> bool:
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, subkey):
            return True
    except FileNotFoundError:
        return False


def wait_for_file(path: Path, *, should_exist: bool, timeout_s: float = 45.0) -> None:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        if path.exists() == should_exist:
            return
        time.sleep(0.25)
    state = "appear" if should_exist else "disappear"
    raise TimeoutError(f"Timed out waiting for {path} to {state}")


def build_pair(work: Path, destination: Path) -> None:
    if not shutil.which('makensis') or not shutil.which('signtool'):
        raise SystemExit('Building NSIS fixtures requires makensis and signtool')
    pfx_path = work / 'ci-signing.pfx'
    pfx_password = 'puppyone-ci-smoke-password'
    thumbprint = create_ci_signing_cert(pfx_path, pfx_password)
    try:

        pkg_env = {
            **os.environ,
            "VITE_DESKTOP_CLOUD_API_URL": "https://api.puppyone.ai/api/v1",
            "VITE_DESKTOP_CLOUD_WEB_URL": "https://puppyone.ai",
            "WIN_CSC_LINK": str(pfx_path),
            "WIN_CSC_KEY_PASSWORD": pfx_password,
            "WIN_TIMESTAMP_URL": "none",
            # The self-signed certificate's subject: the built app trusts updates
            # from this publisher only (`PUPPYONE_WIN_EXPECTED_PUBLISHERS`).
            "WINDOWS_SIGNER_SUBJECT": "CN=PuppyOne",
        }

        v1_out = work / "v1"
        v2_out = work / "v2"

        # 1. Build and sign v1 (0.4.90) NSIS installer.
        run(
            [
                sys.executable,
                "tools/release/package.py",
                "--target",
                "windows",
                "--channel",
                "stable",
                "--build-number",
                "100",
                "--base-version",
                "0.4.90",
                "--update-feed-url",
                "https://updates.puppyone.ai/desktop/stable/windows/x64/nsis/latest",
                "--out",
                str(v1_out),
            ],
            env=pkg_env,
        )
        v1_installer = next((v1_out / "stable").glob("puppyone-0.4.90-*-setup.exe"))
        assert (v1_out / "stable" / "stable.yml").is_file(), "missing v1 stable.yml"

        # 2. Build and sign v2 (0.4.91) NSIS installer (incremental release rebuild).
        run(
            [
                sys.executable,
                "tools/release/package.py",
                "--target",
                "windows",
                "--channel",
                "stable",
                "--build-number",
                "101",
                "--base-version",
                "0.4.91",
                "--update-feed-url",
                "https://updates.puppyone.ai/desktop/stable/windows/x64/nsis/latest",
                "--out",
                str(v2_out),
            ],
            env=pkg_env,
        )
        v2_dir = v2_out / "stable"
        v2_installer, = v2_dir.glob('puppyone-0.4.91-*-setup.exe')
        # Never transfer the signing directory, the private key or build outputs.
        destination.mkdir()
        for source in (v1_installer, v2_installer, v2_dir / 'stable.yml', work / 'ci-signing.cer'):
            shutil.copyfile(source, destination / source.name)
    finally:
        remove_ci_signing_cert(thumbprint)


def pair_digest(folder: Path, kind='full') -> str:
    files = sorted(folder.iterdir())
    expected = {'ci-signing.cer', 'stable.yml', 'puppyone-0.4.90-x64-setup.exe',
                'puppyone-0.4.91-x64-setup.exe'}
    if {file.name for file in files} != expected:
        raise ValueError('Unexpected installer set')
    # Bind both versions, the feed and public certificate to this workflow run.
    identity = {k: os.environ[k] for k in ('GITHUB_REPOSITORY', 'GITHUB_RUN_ID', 'GITHUB_SHA')}
    if os.getenv('GITHUB_EVENT_NAME') == 'schedule':
        identity['snapshot'] = os.environ['NIGHTLY_SHA']
    identity['kind'] = kind
    for file in files:
        if file.is_symlink() or not file.is_file():
            raise ValueError('Not a regular fixture file')
        with file.open('rb') as stream:
            identity[file.name] = hashlib.file_digest(stream, 'sha256').hexdigest()
    return hashlib.sha256(json.dumps(identity, sort_keys=True).encode()).hexdigest()


def trust_pair(folder: Path) -> str:
    # Accept only this job's CI leaf on a disposable Windows runner. The public
    # certificate is never persisted in a release artifact or a dependency cache.
    script = CERT_SESSION + r'''
$path = Join-Path $env:PAIR_DIR 'ci-signing.cer'
$cert = [System.Security.Cryptography.X509Certificates.X509Certificate2]::new($path)
if ($cert.Subject -ne 'CN=PuppyOne' -or $cert.Issuer -ne $cert.Subject) { throw 'Unexpected test identity' }
foreach ($exe in Get-ChildItem -LiteralPath $env:PAIR_DIR -Filter '*.exe') {
    $signature = Get-AuthenticodeSignature -LiteralPath $exe.FullName
    if ($signature.SignerCertificate.Thumbprint -ne $cert.Thumbprint) { throw 'Wrong test signer' }
}
Import-Certificate -FilePath $path -CertStoreLocation 'Cert:\LocalMachine\Root' | Out-Null
try {
    foreach ($exe in Get-ChildItem -LiteralPath $env:PAIR_DIR -Filter '*.exe') {
        if ((Get-AuthenticodeSignature -LiteralPath $exe.FullName).Status -ne 'Valid') { throw 'Invalid fixture' }
    }
} catch {
    Remove-Item "Cert:\LocalMachine\Root\$($cert.Thumbprint)" -Force
    throw
}
Write-Output $cert.Thumbprint
'''
    result = run(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command', script],
                 capture=True, timeout=60, env={**os.environ, 'PAIR_DIR': str(folder)})
    return result.stdout.strip().splitlines()[-1].strip()


def run_updater(folder: Path, installed_exe: Path, *, light=False, current='0.4.90',
                expected='0.4.91', publisher='PuppyOne'):
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(folder))
    with http.server.ThreadingHTTPServer(('127.0.0.1', 0), handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            env = {
                **os.environ,
                'PUPPYONE_SMOKE_FEED_URL': f'http://127.0.0.1:{server.server_address[1]}',
                'PUPPYONE_SMOKE_INSTALLED_EXE': str(installed_exe),
                'PUPPYONE_SMOKE_CURRENT_VERSION': current,
                'PUPPYONE_SMOKE_EXPECTED_VERSION': expected,
                'PUPPYONE_SMOKE_EXPECTED_PUBLISHERS': publisher,
                'PUPPYONE_SMOKE_LIGHT': '1' if light else '0',
            }
            if os.environ.get('PUPPYONE_CI_UPDATE_PROBE') == '1':
                command = [sys.executable, '-B', 'tools/ci_test_binary.py', 'run', 'windows-update']
            else:
                command = ['cargo', 'test', '--locked', '-p', 'po-platform', '--features', 'native-probes',
                           '--lib', 'platform::updates::installer::windows::e2e_native_tests::'
                           'windows_local_feed_update_smoke_installs_signed_nsis_installer',
                           '--', '--exact', '--nocapture']
            smoke = run(command, env=env, capture=True, timeout=600)
            print(smoke.stdout, flush=True)
            print(smoke.stderr, file=sys.stderr, flush=True)
            if 'test result: ok. 1 passed; 0 failed; 0 ignored;' not in smoke.stdout:
                raise RuntimeError('update smoke test did not run')
        finally:
            server.shutdown()
            thread.join(timeout=5)


def exercise(work: Path, v2_dir: Path) -> None:
    install_dir = Path(os.environ['LOCALAPPDATA']) / 'Programs' / 'PuppyOne'
    if install_dir.exists():
        raise RuntimeError('NSIS smoke requires a clean, disposable Windows user')
    uninstaller = install_dir / 'Uninstall.exe'
    v1_installer, = v2_dir.glob('puppyone-0.4.90-*-setup.exe')
    thumbprint = trust_pair(v2_dir)
    try:
        # 3. Silent NSIS install of v1.
        run([v1_installer, "/S"])
        installed_exe = install_dir / "puppy-one-rust.exe"
        wait_for_file(installed_exe, should_exist=True)
        assert (install_dir / "pdfium.dll").is_file(), "pdfium.dll missing from NSIS install"
        assert uninstaller.is_file(), "Uninstall.exe missing from NSIS install"
        assert check_hkcu_key_exists(r"Software\Classes\puppyone"), "URL scheme key missing"
        assert check_hkcu_key_exists(
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ai.puppyone.desktop"
        ), "Uninstall registry key missing"

        # 4. Verify --puppyone-build-identity on installed v1 binary.
        info_v1 = json.loads(
            run(
                [installed_exe, "--puppyone-build-identity"],
                capture=True,
                timeout=30,
            ).stdout
        )
        print("Installed v1 build-identity:", info_v1, flush=True)
        assert info_v1["runtime"] == "gpui", info_v1
        assert info_v1["version"] == "0.4.90", info_v1
        assert info_v1["channel"] == "stable", info_v1
        assert info_v1["updateFeedUrl"] == "https://updates.puppyone.ai/desktop/stable/windows/x64/nsis/latest", info_v1

        # 5. Launch installed app and perform CLI Named Pipe hello handshake.
        cli_data_dir = work / "cli-data"
        cli_data_dir.mkdir(parents=True, exist_ok=True)
        proc = subprocess.Popen(
            [str(installed_exe), "--puppyone-cli-launch"],
            env={**os.environ, "PUPPYONE_ISOLATED_HOST": "1", "PUPPYONE_RUST_DATA_DIR": str(cli_data_dir)},
        )
        try:
            hello = named_pipe_hello(cli_data_dir)
            print("Windows CLI Named Pipe hello reply:", hello, flush=True)
            assert hello["ok"] is True, hello
            assert hello["protocol"] == 1, hello
            assert hello["app"]["version"] == "0.4.90", hello
            assert hello["app"]["channel"] == "stable", hello
            proc.wait(timeout=20)
            assert proc.returncode == 0, f"app exited with {proc.returncode}"
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)

        # 6. Serve v2 feed over local HTTP and exercise real Rust updater -> NSIS /S upgrade
        # while a detached `--puppyone-host` daemon is actively holding the installed `.exe`.
        server_data_dir = work / "host-data"
        server_data_dir.mkdir(parents=True, exist_ok=True)
        host_proc = subprocess.Popen(
            [str(installed_exe), "--puppyone-host"],
            env={**os.environ, "PUPPYONE_ISOLATED_HOST": "1", "PUPPYONE_RUST_DATA_DIR": str(server_data_dir)},
        )
        try:
            wait_for_file(server_data_dir / 'channel1.sock', should_exist=True, timeout_s=20.0)
            run_updater(v2_dir, installed_exe)
        finally:
            if host_proc.poll() is None:
                host_proc.terminate()
                host_proc.wait(timeout=10)

        # Verify installed executable upgraded to 0.4.91!
        info_v2 = json.loads(
            run(
                [installed_exe, "--puppyone-build-identity"],
                capture=True,
                timeout=30,
            ).stdout
        )
        print("Upgraded v2 build-identity:", info_v2, flush=True)
        assert info_v2["runtime"] == "gpui", info_v2
        assert info_v2["version"] == "0.4.91", info_v2
        assert info_v2["channel"] == "stable", info_v2

        # 7. Silent NSIS uninstall and cleanup verification while v2 `--puppyone-host` is active.
        host_v2_dir = work / "host-v2-data"
        host_v2_dir.mkdir(parents=True, exist_ok=True)
        host_v2 = subprocess.Popen(
            [str(installed_exe), "--puppyone-host"],
            env={**os.environ, "PUPPYONE_ISOLATED_HOST": "1", "PUPPYONE_RUST_DATA_DIR": str(host_v2_dir)},
        )
        try:
            wait_for_file(host_v2_dir / "channel1.sock", should_exist=True, timeout_s=20.0)
            run([uninstaller, "/S"])
            wait_for_file(installed_exe, should_exist=False)
            wait_for_file(install_dir, should_exist=False)
        finally:
            if host_v2.poll() is None:
                host_v2.terminate()
                host_v2.wait(timeout=10)
        assert not check_hkcu_key_exists(r"Software\Classes\puppyone"), "URL scheme left behind"
        assert not check_hkcu_key_exists(
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ai.puppyone.desktop"
        ), "Uninstall registry key left behind"
        print("Windows NSIS full lifecycle smoke test PASSED.", flush=True)
    finally:
        try:
            if uninstaller.is_file():
                run([uninstaller, '/S'], check=False)
        finally:
            remove_ci_signing_cert(thumbprint)


def main() -> None:
    if sys.platform != 'win32':
        raise SystemExit('smoke_windows_nsis.py must run on Windows')
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--prepare', type=Path)
    mode.add_argument('--prepared', type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='puppyone-nsis-smoke-') as tmp:
        work = Path(tmp)
        if args.prepare:
            build_pair(work, args.prepare)
            with open(os.environ['GITHUB_OUTPUT'], 'a', encoding='utf-8') as output:
                print('digest=' + pair_digest(args.prepare), file=output)
            return
        if args.prepared:
            if os.environ.get('PUPPYONE_CI_UPDATE_PROBE') != '1':
                raise ValueError('Prepared smoke requires the prebuilt updater probe')
            if pair_digest(args.prepared) != os.environ['NSIS_PAIR_DIGEST']:
                raise ValueError('Wrong NSIS run, source or artifact digest')
            exercise(work, args.prepared.resolve())
        else:
            build_pair(work, work / 'installers')
            exercise(work, work / 'installers')


if __name__ == "__main__":
    main()
