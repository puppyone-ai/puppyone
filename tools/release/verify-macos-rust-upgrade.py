#!/usr/bin/env python3
"""End-to-end macOS verification of upgrading from real Rust GPUI 0.5.1 to a
new Rust GPUI build through a local HTTP update feed.

Exercises the real macOS Stable upgrade path (`0.5.1 -> 0.6.0+`):
  1. Downloads the real public Rust GPUI 0.5.1 macOS archive
     (`puppyone-0.5.1-arm64.zip`, 34.5 MB) from GitHub Release `v0.5.1` into
     an isolated empty directory, verifying exact byte size, SHA-256, and
     SHA-512 before unpacking.
  2. Verifies the untouched real 0.5.1 `PuppyOne.app` bundle:
     - `build-info.json` (`runtime == "gpui"`, `version == "0.5.1"`, `channel == "stable"`),
     - `Info.plist` (`CFBundleIdentifier == "ai.puppyone.desktop"`),
     - Developer ID signature & designated requirement (`TeamIdentifier=CML92F922U`),
     - real `0.5.1` executable `--puppyone-build-identity`.
  3. Seeds realistic 0.5.1 user data (`preferences.json` in exact 0.5.1 schema,
     `desktop-update-preferences.json`, `agent-runtime/upgrade-marker.json`)
     and a synthetic 0.5.1 Cloud login credential in an isolated temporary
     macOS Keychain under `"Puppyone Native Cloud Auth"` / `"session-v1/default"`.
  4. Assembles a candidate `PuppyOne.app` from `--candidate-binary`, signs the
     copied 0.5.1 bundle and the candidate bundle with a shared explicit
     designated requirement (`designated => identifier "ai.puppyone.desktop"`),
     archives the candidate `.zip`, and writes `stable-mac.yml`.
  5. Serves `stable-mac.yml` + candidate `.zip` over a local loopback HTTP
     server and drives the real Rust updater (`po-platform` `updates::check` ->
     `policy::evaluate` -> `updates::download` -> `PreparedUpdate::prepare` ->
     `PreparedUpdate::install_on_exit`) to swap `PuppyOne.app` in place.
  6. Verifies the upgraded `PuppyOne.app` executable & metadata, confirms all
     user data files survived byte-for-byte, confirms the isolated Keychain
     login credential survived intact, and runs the upgraded `po-app`
     deserialization probe to prove 0.5.1 preferences and credentials load
     cleanly into the new build.

    python3 tools/release/verify-macos-rust-upgrade.py --candidate-binary target/release/puppy-one-rust
"""
import argparse
import base64
import functools
import hashlib
import http.server
import json
import os
import platform
import plistlib
import shutil
import stat
import subprocess
import sys
import tempfile
import threading
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))
if str(ROOT / 'tools') not in sys.path:
    sys.path.insert(0, str(ROOT / 'tools'))

import bundle  # noqa: E402
import dmg  # noqa: E402
import feed  # noqa: E402
import icon  # noqa: E402
import identity  # noqa: E402

# Pinned coordinates of the real public GitHub Release `v0.5.1` macOS Rust GPUI archive.
RUST_051_TAG = 'v0.5.1'
RUST_051_VERSION = '0.5.1'
RUST_051_FILENAME = 'puppyone-0.5.1-arm64.zip'
RUST_051_URL = (
    f'https://github.com/puppyone-ai/puppyone/releases/download/'
    f'{RUST_051_TAG}/{RUST_051_FILENAME}'
)
RUST_051_SIZE = 34_528_373
RUST_051_SHA256 = '702c1a6f114316ec67164febc5b98bf340bc31c3351f858e11fdab4081905bb7'
RUST_051_SHA512_B64 = (
    'twAfy8PDxpMD2U4uPAraFApJKZTgBAnIqrrBmFbWnGsAjvAJz9XB3zXa+Z+Iy27WXtfhy+54shpN5Nktfv0mLg=='
)
RUST_051_BUNDLE_ID = 'ai.puppyone.desktop'
RUST_051_TEAM_ID = 'CML92F922U'
KEYCHAIN_SERVICE = 'Puppyone Native Cloud Auth'
KEYCHAIN_ACCOUNT = 'session-v1/default'


def verify_untrusted_archive(
    path: Path,
    *,
    expected_size: int = RUST_051_SIZE,
    expected_sha256: str = RUST_051_SHA256,
    expected_sha512_b64: str = RUST_051_SHA512_B64,
) -> dict:
    """Verify byte size, SHA-256, and SHA-512 of an untrusted downloaded release archive."""
    path = Path(path)
    if not path.is_file():
        raise ValueError(f'Baseline archive does not exist: {path}')
    actual_size = path.stat().st_size
    if actual_size != expected_size:
        raise ValueError(
            f'{path.name} size mismatch: expected {expected_size} bytes, got {actual_size}'
        )
    sha256 = hashlib.sha256()
    sha512 = hashlib.sha512()
    with path.open('rb') as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b''):
            sha256.update(chunk)
            sha512.update(chunk)
    actual_sha256 = sha256.hexdigest()
    actual_sha512_b64 = base64.b64encode(sha512.digest()).decode('ascii')
    if actual_sha256 != expected_sha256:
        raise ValueError(
            f'{path.name} SHA-256 mismatch: expected {expected_sha256}, got {actual_sha256}'
        )
    if actual_sha512_b64 != expected_sha512_b64:
        raise ValueError(
            f'{path.name} SHA-512 mismatch: expected {expected_sha512_b64}, got {actual_sha512_b64}'
        )
    return {
        'size': actual_size,
        'sha256': actual_sha256,
        'sha512_b64': actual_sha512_b64,
    }


def seed_051_user_data(data_dir: Path, project_dir: Path) -> dict:
    """Write realistic Rust 0.5.1 user data (`preferences.json` in 0.5.1 schema,
    update preferences, and an agent-runtime marker) and return SHA-256 hashes."""
    data_dir = Path(data_dir)
    project_dir = Path(project_dir)
    (data_dir / 'agent-runtime').mkdir(parents=True, exist_ok=True)
    project_dir.mkdir(parents=True, exist_ok=True)
    (project_dir / 'README.md').write_text('# Project 0.5.1\n', encoding='utf-8')

    # Exact 0.5.1 Preferences JSON (intentionally omits 0.6.0's new fields).
    prefs_051 = {
        'version': 1,
        'locale': 'zh-Hans',
        'dark': True,
        'theme_mode': 'dark',
        'explorer_width': 300.0,
        'sidebar_collapsed': True,
        'right_sidebar_width': 440.0,
        'homepage_project_layout': 'list',
        'first_run_sign_in_completed': True,
        'recent_projects': [
            {
                'path': str(project_dir),
                'name': 'Project 0.5.1',
                'opened_at': 1764300000,
            },
        ],
    }
    (data_dir / 'preferences.json').write_text(
        json.dumps(prefs_051, indent=2) + '\n',
        encoding='utf-8',
    )
    (data_dir / 'desktop-update-preferences.json').write_text(
        json.dumps({'automaticallyDownload': True}, indent=2) + '\n',
        encoding='utf-8',
    )
    (data_dir / 'agent-runtime' / 'upgrade-marker.json').write_text(
        json.dumps({'version': RUST_051_VERSION, 'sessions': ['s-051']}, indent=2) + '\n',
        encoding='utf-8',
    )

    credential_payload = json.dumps({
        'version': 1,
        'environment': {
            'api': 'https://api.puppyone.ai/api/v1',
            'web': 'https://try.puppyone.ai',
        },
        'user': 'user-051-upgrade-test',
        'email': 'upgrade-test@example.invalid',
        'refresh': 'synthetic-051-refresh-token-not-a-secret',
    })

    return {
        'data_dir': data_dir,
        'project_dir': project_dir,
        'expected_locale': 'zh-Hans',
        'credential_json': credential_payload,
        'hashes': snapshot_hashes(data_dir),
    }


def snapshot_hashes(root: Path) -> dict[str, str]:
    root = Path(root)
    return {
        p.relative_to(root).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
        for p in sorted(root.rglob('*'))
        if p.is_file()
    }


def verify_user_data_preserved(data_dir: Path, expected_hashes: dict[str, str]) -> list[str]:
    actual = snapshot_hashes(data_dir)
    errors: list[str] = []
    for rel, digest in sorted(expected_hashes.items()):
        if rel not in actual:
            errors.append(f'User data file missing after upgrade: {rel}')
        elif actual[rel] != digest:
            errors.append(f'User data file altered during OTA bundle swap: {rel}')
    return errors


def _run(cmd, *, env=None, check=True, capture=False, timeout=None):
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


def _download_baseline_051(dest_dir: Path) -> Path:
    dest_dir.mkdir(parents=True, exist_ok=True)
    if any(dest_dir.iterdir()):
        raise RuntimeError(f'Untrusted download directory must start empty: {dest_dir}')
    target = dest_dir / RUST_051_FILENAME
    print(f'Downloading real macOS Rust 0.5.1 archive from {RUST_051_URL} -> {target}', flush=True)
    req = urllib.request.Request(RUST_051_URL, headers={'User-Agent': 'puppyone-release-verify'})
    with urllib.request.urlopen(req, timeout=300) as resp, target.open('wb') as out:
        shutil.copyfileobj(resp, out, length=1024 * 1024)
    return target


def _ensure_user_writable(root: Path) -> None:
    """Make an unpacked release bundle writable in our temp dir so ad-hoc
    re-signing can update Mach-O signatures on read-only dylibs like libpdfium.dylib."""
    for path in [root, *root.rglob('*')]:
        if path.is_symlink():
            continue
        mode = path.stat().st_mode
        add = stat.S_IWUSR | (stat.S_IXUSR if path.is_dir() else 0)
        if (mode & add) != add:
            path.chmod(mode | add)


def _refresh_inode(path: Path) -> None:
    """Write `path` to a fresh inode so macOS kernel code-signature caches from
    an earlier execution of the untouched binary cannot cause EPERM on re-sign."""
    mode = path.stat().st_mode
    data = path.read_bytes()
    path.unlink()
    path.write_bytes(data)
    path.chmod(mode | stat.S_IWUSR)


def _sign_with_explicit_identifier(target: Path, bundle_id: str) -> None:
    """Sign `target` ad-hoc with an explicit designated requirement so local/CI
    verification exercises real `codesign -d -r-` and `codesign --verify -R`
    without needing Apple Developer ID secrets."""
    _ensure_user_writable(target)
    subprocess.run(['/usr/bin/xattr', '-cr', str(target)], check=False, capture_output=True)
    # Remove any stapled notarization ticket / prior seal before ad-hoc re-signing.
    for stale in (target / 'Contents/CodeResources', target / 'Contents/_CodeSignature'):
        if stale.is_dir():
            shutil.rmtree(stale)
        elif stale.exists():
            stale.unlink()
    req = f'designated => identifier "{bundle_id}"'
    frameworks = target / 'Contents/Frameworks'
    if frameworks.is_dir():
        for dylib in sorted(frameworks.glob('*.dylib')):
            # Preserve already-valid Developer ID signatures on nested dylibs
            # (macOS codesign can hit an internal error when shrinking a
            # Developer ID Mach-O signature to ad-hoc on prebuilt dylibs).
            already_valid = subprocess.run(
                ['/usr/bin/codesign', '--verify', '--strict', str(dylib)],
                capture_output=True,
                text=True,
            )
            if already_valid.returncode == 0:
                continue
            _refresh_inode(dylib)
            res = subprocess.run(
                ['/usr/bin/codesign', '--force', '--sign', '-', str(dylib)],
                capture_output=True,
                text=True,
            )
            if res.returncode != 0:
                raise RuntimeError(
                    f'codesign failed for {dylib.name}: {res.stdout}{res.stderr}'
                )
    exe = target / 'Contents/MacOS' / bundle.EXECUTABLE
    if exe.is_file():
        _refresh_inode(exe)
    res = subprocess.run(
        ['/usr/bin/codesign', '--force', '--sign', '-', f'-r={req}', str(target)],
        capture_output=True,
        text=True,
    )
    if res.returncode != 0:
        raise RuntimeError(f'codesign failed for {target.name}: {res.stdout}{res.stderr}')


def _verify_untouched_051_bundle(app_path: Path) -> str:
    """Validate the untouched real 0.5.1 bundle before test re-signing; return binary SHA-256."""
    build_info = json.loads((app_path / 'Contents/Resources/build-info.json').read_text(encoding='utf-8'))
    assert build_info['runtime'] == 'gpui', build_info
    assert build_info['version'] == RUST_051_VERSION, build_info
    assert build_info['channel'] == 'stable', build_info

    with (app_path / 'Contents/Info.plist').open('rb') as fp:
        plist = plistlib.load(fp)
    assert plist['CFBundleIdentifier'] == RUST_051_BUNDLE_ID, plist
    assert plist['CFBundleExecutable'] == bundle.EXECUTABLE, plist

    dv = _run(['/usr/bin/codesign', '-dv', '--verbose=4', str(app_path)], capture=True)
    dv_text = f'{dv.stdout}\n{dv.stderr}'
    assert f'TeamIdentifier={RUST_051_TEAM_ID}' in dv_text, dv_text
    assert 'Authority=Developer ID Application:' in dv_text, dv_text

    req = _run(['/usr/bin/codesign', '-d', '-r-', str(app_path)], capture=True)
    req_text = f'{req.stdout}\n{req.stderr}'
    assert f'designated => identifier "{RUST_051_BUNDLE_ID}"' in req_text, req_text

    exe = app_path / 'Contents/MacOS' / bundle.EXECUTABLE
    id_res = _run([exe, '--puppyone-build-identity'], capture=True, timeout=30)
    id_json = json.loads(id_res.stdout)
    print('Real untouched 0.5.1 build-identity:', id_json, flush=True)
    assert id_json['runtime'] == 'gpui', id_json
    assert id_json['version'] == RUST_051_VERSION, id_json
    assert id_json['channel'] == 'stable', id_json
    assert id_json['updateFeedUrl'] == 'https://updates.puppyone.ai/desktop/stable/mac/latest', id_json
    return hashlib.sha256(exe.read_bytes()).hexdigest()


def _create_isolated_keychain(keychain_path: Path, password: str, credential_json: str) -> None:
    for cmd in (
        ['/usr/bin/security', 'create-keychain', '-p', password, str(keychain_path)],
        ['/usr/bin/security', 'unlock-keychain', '-p', password, str(keychain_path)],
        [
            '/usr/bin/security', 'add-generic-password',
            '-s', KEYCHAIN_SERVICE,
            '-a', KEYCHAIN_ACCOUNT,
            '-w', credential_json,
            '-U',
            str(keychain_path),
        ],
    ):
        res = subprocess.run(cmd, capture_output=True, text=True)
        if res.returncode != 0:
            raise RuntimeError(f'security {cmd[1]} failed: {res.stderr.strip()}')


def _read_isolated_keychain(keychain_path: Path, password: str) -> str:
    unlock = subprocess.run(
        ['/usr/bin/security', 'unlock-keychain', '-p', password, str(keychain_path)],
        capture_output=True,
        text=True,
    )
    if unlock.returncode != 0:
        raise RuntimeError(f'security unlock-keychain failed: {unlock.stderr.strip()}')
    res = subprocess.run(
        [
            '/usr/bin/security', 'find-generic-password',
            '-s', KEYCHAIN_SERVICE,
            '-a', KEYCHAIN_ACCOUNT,
            '-w',
            str(keychain_path),
        ],
        capture_output=True,
        text=True,
    )
    if res.returncode != 0:
        raise RuntimeError(f'security find-generic-password failed: {res.stderr.strip()}')
    return res.stdout.strip()


def _delete_isolated_keychain(keychain_path: Path) -> None:
    if keychain_path.exists():
        subprocess.run(
            ['/usr/bin/security', 'delete-keychain', str(keychain_path)],
            check=False,
            capture_output=True,
            text=True,
        )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument(
        '--baseline-zip',
        type=Path,
        default=None,
        help='Optional pre-downloaded puppyone-0.5.1-arm64.zip (still SHA-256/SHA-512 verified).',
    )
    parser.add_argument(
        '--candidate-binary',
        type=Path,
        default=None,
        help='Built Rust GPUI binary to package as the upgrade target (defaults to target/release/puppy-one-rust).',
    )
    parser.add_argument(
        '--candidate-version',
        default=None,
        help='Candidate release version (defaults to package.json version, e.g. 0.6.0).',
    )
    args = parser.parse_args(argv)

    if platform.system() != 'Darwin':
        raise SystemExit('verify-macos-rust-upgrade.py requires macOS.')
    arch = {'arm64': 'arm64', 'x86_64': 'x64'}[platform.machine()]
    if arch != 'arm64':
        raise SystemExit(
            f'Real v0.5.1 macOS asset ({RUST_051_FILENAME}) is arm64-only; current host is {arch}.'
        )

    cargo = shutil.which('cargo') or str(Path.home() / '.cargo/bin/cargo')
    if not Path(cargo).is_file():
        raise SystemExit('cargo is required to drive the Rust updater and post-upgrade probes.')

    default_version = json.loads((ROOT / 'package.json').read_text(encoding='utf-8'))['version']
    candidate_version = args.candidate_version or default_version

    candidate_binary = args.candidate_binary
    if candidate_binary is None:
        release_bin = ROOT / 'target/release' / bundle.EXECUTABLE
        if release_bin.is_file():
            candidate_binary = release_bin
        else:
            _run([cargo, 'build', '--locked', '--release'])
            candidate_binary = release_bin
    candidate_binary = candidate_binary.resolve()
    if not candidate_binary.is_file():
        raise SystemExit(f'Candidate binary not found: {candidate_binary}')
    candidate_bin_sha256 = hashlib.sha256(candidate_binary.read_bytes()).hexdigest()

    work = Path(tempfile.mkdtemp(prefix='puppyone-mac-051-upgrade-'))
    keychain_path = work / 'upgrade-test.keychain-db'
    keychain_password = 'puppyone-isolated-upgrade-test-keychain'
    server = None

    try:
        # 1. Acquire and verify the real public Rust 0.5.1 macOS ZIP.
        if args.baseline_zip is not None:
            baseline_zip = args.baseline_zip.resolve()
        else:
            baseline_zip = _download_baseline_051(work / 'untrusted-rust-0.5.1')
        digests = verify_untrusted_archive(baseline_zip)
        print(
            f'Verified real {RUST_051_FILENAME}: '
            f'{digests["size"]} bytes, sha256={digests["sha256"]}',
            flush=True,
        )

        # 2. Extract real 0.5.1 PuppyOne.app into an untouched inspection dir first
        #    so executing the real Developer ID binary never triggers macOS App
        #    Bundle Protection (EPERM) on the separate copy we re-sign for the OTA swap.
        untouched_dir = work / 'untouched-0.5.1'
        untouched_dir.mkdir(parents=True)
        _run(['/usr/bin/ditto', '-x', '-k', str(baseline_zip), str(untouched_dir)])
        untouched_app = untouched_dir / 'PuppyOne.app'
        assert untouched_app.is_dir(), f'Expected PuppyOne.app in {untouched_dir}'
        baseline_bin_sha256 = _verify_untouched_051_bundle(untouched_app)
        assert baseline_bin_sha256 != candidate_bin_sha256, (
            'Candidate binary is byte-identical to 0.5.1; cannot prove upgrade replaced executable'
        )

        # Extract a clean, never-executed copy of real 0.5.1 into Applications/ for the OTA swap.
        apps_dir = work / 'Applications'
        apps_dir.mkdir(parents=True)
        _run(['/usr/bin/ditto', '-x', '-k', str(baseline_zip), str(apps_dir)])
        installed_app = apps_dir / 'PuppyOne.app'
        assert installed_app.is_dir(), f'Expected PuppyOne.app in {apps_dir}'

        # 3. Seed 0.5.1 user data and isolated Keychain login credential.
        data_dir = work / 'user-data'
        project_dir = work / 'projects' / 'project-051'
        seeded = seed_051_user_data(data_dir, project_dir)
        _create_isolated_keychain(keychain_path, keychain_password, seeded['credential_json'])
        print(f'Seeded 0.5.1 user data at {data_dir} and isolated Keychain at {keychain_path}', flush=True)

        # 4. Assemble candidate PuppyOne.app and local HTTP update feed (`stable-mac.yml` + `.zip`).
        commit, _ = identity.source_state(ROOT)
        release = identity.release_identity(
            candidate_version,
            'stable',
            commit,
            build_number='900',
            built_at='2026-12-10T00:00:00.000Z',
            dirty=False,
        )
        policy = identity.policy('stable')
        icon_source = icon.source_for('stable')
        cloud = identity.cloud_configuration('https://api.puppyone.ai/api/v1', 'https://try.puppyone.ai')
        info = identity.info_plist(release, bundle.document_types(), bundle.cli_declaration())

        feed_dir = work / 'local-feed'
        feed_dir.mkdir(parents=True)
        candidate_app = work / 'candidate' / 'PuppyOne.app'
        bundle.assemble(
            candidate_app,
            candidate_binary,
            info,
            resources={
                'desktop-cloud.json': json.dumps(cloud).encode('utf-8'),
                'build-info.json': identity.build_info(release),
                'puppy-app-image.png': icon_source.read_bytes(),
            },
        )
        icon.build_for('stable', candidate_app)

        # Re-sign both temp copies with the same explicit bundle-ID designated requirement
        # so PreparedUpdate's real `codesign -d -r-` / `codesign --verify -R` path runs cleanly
        # without requiring production Apple Developer ID credentials in CI.
        _sign_with_explicit_identifier(installed_app, RUST_051_BUNDLE_ID)
        _sign_with_explicit_identifier(candidate_app, RUST_051_BUNDLE_ID)
        signed_candidate_sha256 = hashlib.sha256(
            (candidate_app / 'Contents/MacOS' / bundle.EXECUTABLE).read_bytes()
        ).hexdigest()
        assert signed_candidate_sha256 != baseline_bin_sha256, (
            'Signed candidate binary must differ from baseline 0.5.1 binary'
        )

        stem = f'puppyone-{release["version"]}-{arch}'
        candidate_zip = dmg.archive(candidate_app, feed_dir / f'{stem}.zip')
        feed_yml = feed.write(
            feed_dir,
            'stable',
            release['version'],
            [candidate_zip],
            released=release['builtAt'],
        )
        print(f'Prepared local macOS update feed: {feed_yml} -> {candidate_zip.name}', flush=True)

        # 5. Serve local HTTP feed and run the real Rust `po-platform` updater smoke test.
        handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(feed_dir))
        server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), handler)
        port = server.server_address[1]
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()

        staging_dir = work / 'Caches' / 'PuppyOne GPUI.prepared-update'
        smoke_env = {
            **os.environ,
            'PUPPYONE_MACOS_SMOKE_FEED_URL': f'http://127.0.0.1:{port}',
            'PUPPYONE_MACOS_SMOKE_INSTALLED_APP': str(installed_app),
            'PUPPYONE_MACOS_SMOKE_STAGING_DIR': str(staging_dir),
            'PUPPYONE_MACOS_SMOKE_CURRENT_VERSION': RUST_051_VERSION,
            'PUPPYONE_MACOS_SMOKE_EXPECTED_VERSION': candidate_version,
        }
        smoke = _run(
            [
                cargo, 'test', '--locked',
                '-p', 'po-platform',
                '--features', 'native-probes',
                '--lib',
                'platform::updates::installer::macos::e2e_native_tests::'
                'macos_local_feed_update_smoke_installs_prepared_bundle',
                '--', '--exact', '--nocapture',
            ],
            env=smoke_env,
            capture=True,
        )
        print(smoke.stdout, flush=True)
        if smoke.stderr:
            print(smoke.stderr, file=sys.stderr, flush=True)
        assert 'test result: ok. 1 passed' in smoke.stdout, 'macOS updater smoke test did not run'

        # 6. Verify upgraded bundle, replaced executable, user data, and login credential.
        upgraded_info = json.loads(
            (installed_app / 'Contents/Resources/build-info.json').read_text(encoding='utf-8')
        )
        assert upgraded_info['runtime'] == 'gpui', upgraded_info
        assert upgraded_info['version'] == candidate_version, upgraded_info
        upgraded_exe = installed_app / 'Contents/MacOS' / bundle.EXECUTABLE
        upgraded_bin_sha256 = hashlib.sha256(upgraded_exe.read_bytes()).hexdigest()
        assert upgraded_bin_sha256 == signed_candidate_sha256, (
            'Installed binary SHA-256 does not match signed candidate binary after OTA swap'
        )
        upgraded_id = json.loads(
            _run([upgraded_exe, '--puppyone-build-identity'], capture=True, timeout=30).stdout
        )
        print('Upgraded executable --puppyone-build-identity:', upgraded_id, flush=True)
        assert upgraded_id['runtime'] == 'gpui', upgraded_id

        data_errors = verify_user_data_preserved(data_dir, seeded['hashes'])
        if data_errors:
            raise AssertionError('; '.join(data_errors))

        retrieved_credential = _read_isolated_keychain(keychain_path, keychain_password)
        assert retrieved_credential == seeded['credential_json'], (
            'Keychain login credential did not survive macOS OTA upgrade intact'
        )
        cred_file = work / 'retrieved-credential.json'
        cred_file.write_text(retrieved_credential, encoding='utf-8')

        verify_env = {
            **os.environ,
            'PUPPYONE_MACOS_UPGRADE_DATA_DIR': str(data_dir),
            'PUPPYONE_MACOS_UPGRADE_EXPECT_PROJECT': str(project_dir),
            'PUPPYONE_MACOS_UPGRADE_EXPECT_LOCALE': seeded['expected_locale'],
            'PUPPYONE_MACOS_UPGRADE_CREDENTIAL_FILE': str(cred_file),
        }
        post = _run(
            [
                cargo, 'test', '--locked',
                '-p', 'po-app',
                '--features', 'native-probes',
                '--bin', 'puppy-one-rust',
                'features::settings::preferences_store::e2e_native_tests::'
                'rust_051_data_and_login_state_survive_macos_upgrade',
                '--', '--exact', '--nocapture',
            ],
            env=verify_env,
            capture=True,
        )
        print(post.stdout, flush=True)
        if post.stderr:
            print(post.stderr, file=sys.stderr, flush=True)
        assert 'test result: ok. 1 passed' in post.stdout, 'post-upgrade data/auth probe did not run'

        print(
            f'Verified real macOS Rust {RUST_051_VERSION} -> {candidate_version} '
            'local-feed OTA upgrade with preserved user data and login state.',
            flush=True,
        )
        return 0
    finally:
        if server is not None:
            server.shutdown()
            server.server_close()
        _delete_isolated_keychain(keychain_path)
        shutil.rmtree(work, ignore_errors=True)


if __name__ == '__main__':
    raise SystemExit(main())
