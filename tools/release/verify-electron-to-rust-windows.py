#!/usr/bin/env python3
"""End-to-end Windows verification of upgrading from real Electron 0.5.1 to a
new Rust GPUI NSIS installer.

Intended for Windows CI (`windows-2025` in `rust-cross-platform.yml` under
`windows-nsis-smoke` and `desktop-stable-release.yml` under `build-windows`)
and manual Windows pre-release drills:

  1. Downloads the real public Electron 0.5.1 Windows installer
     (`puppyone-0.5.1-x64-setup.exe`, 161 MB) from GitHub Release `v0.5.1`
     into a fresh empty directory, treating it as untrusted until its byte
     size, SHA-256, and SHA-512 match the pinned release digests.
  2. Silently installs Electron 0.5.1 (`/S`), records its install directory,
     Uninstall registry entry, and Start Menu / Desktop shortcuts, and verifies
     `PuppyOne.exe` and `resources/app.asar` are present.
  3. Seeds realistic Electron 0.5.1 user data into `%APPDATA%\\puppyone`:
     - recent projects (`desktop-workspace-state.json`),
     - locale (`desktop-locale-preference.json`),
     - Chromium renderer `Local Storage/leveldb` settings (sidebar, explorer
       width, layout, appearance, first-run sign-in flag, plus a foreign-origin
       negative control and a `LOCK` file), and
     - a synthetic Electron login session file (`desktop-cloud-session.json`,
       containing no real secrets).
  4. Runs the candidate Rust GPUI NSIS installer with the same silent flags
     Electron's `electron-updater` uses (`/S --updated`).
  5. Verifies every upgrade contract:
     - Installed to the exact same directory as Electron 0.5.1, with
       `puppy-one-rust.exe`, `pdfium.dll`, `Uninstall.exe`, and
       `resources/build-info.json` present.
     - Zero legacy Electron leftovers (`PuppyOne.exe`, `Uninstall PuppyOne.exe`,
       `resources/app.asar`, `resources/app-update.yml`, Chromium DLLs/paks,
       `locales/`).
     - Start Menu and Desktop shortcuts point only to `puppy-one-rust.exe`
       (zero stale shortcuts pointing to `PuppyOne.exe`).
     - Exactly one PuppyOne entry in HKCU Uninstall (`ai.puppyone.desktop`)
       reporting the new version and `Uninstall.exe`, `puppyone://` protocol
       pointing to `puppy-one-rust.exe`, and zero stale Electron
       `ai.puppyone.desktop.file` OpenWithProgids pointing to `PuppyOne.exe`.
     - Installed `puppy-one-rust.exe` answers `--puppyone-build-identity` and
       completes the Windows Named Pipe CLI `hello` handshake.
     - Electron user data files remain byte-for-byte intact after the NSIS run,
       and the Rust `po-app` Electron-to-Rust migration probe imports recent
       projects and settings into `preferences.json` while keeping Electron
       credentials separate (clean signed-out state requiring re-sign-in).
"""
import argparse
import base64
import ctypes
import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

if sys.platform == 'win32':
    import winreg

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]

# Pinned coordinates of the real public GitHub Release `v0.5.1` Electron Windows installer.
ELECTRON_051_TAG = 'v0.5.1'
ELECTRON_051_VERSION = '0.5.1'
ELECTRON_051_FILENAME = 'puppyone-0.5.1-x64-setup.exe'
ELECTRON_051_URL = (
    f'https://github.com/puppyone-ai/puppyone/releases/download/'
    f'{ELECTRON_051_TAG}/{ELECTRON_051_FILENAME}'
)
ELECTRON_051_SIZE = 161_778_735
ELECTRON_051_SHA256 = '39f066baa0385bb056267ea97818c42eacf06226dadaf93a79d2e03a15934fa8'
ELECTRON_051_SHA512_B64 = (
    'PG+AuN2HPUu/+U74LDkjco4bet9rEiMo17RcaETrjzXvFD+RaXXOQqUAaGyHsvS6vhNp2nJfLQh7M8mSwOYULg=='
)

RUST_EXECUTABLE = 'puppy-one-rust.exe'
RUST_UNINSTALLER = 'Uninstall.exe'
RUST_UNINSTALL_KEY = 'ai.puppyone.desktop'
LEGACY_ELECTRON_PROGID = 'ai.puppyone.desktop.file'

# Files/directories that belong exclusively to Electron 0.5.1 and MUST NOT
# survive an in-place upgrade to Rust GPUI.
ELECTRON_LEFTOVER_RELATIVE_PATHS = (
    'PuppyOne.exe',
    'Uninstall PuppyOne.exe',
    'resources/app.asar',
    'resources/app.asar.unpacked',
    'resources/app-update.yml',
    'chrome_100_percent.pak',
    'chrome_200_percent.pak',
    'd3dcompiler_47.dll',
    'ffmpeg.dll',
    'icudtl.dat',
    'libEGL.dll',
    'libGLESv2.dll',
    'v8_context_snapshot.bin',
    'vk_swiftshader.dll',
    'vulkan-1.dll',
    'locales',
)

RUST_REQUIRED_RELATIVE_FILES = (
    RUST_EXECUTABLE,
    'pdfium.dll',
    RUST_UNINSTALLER,
    'resources/build-info.json',
    'resources/desktop-cloud.json',
)

# --- Pure LevelDB WAL writer (Chromium Local Storage format) ----------------

_CRC32C_POLY = 0x82F63B78
_CRC32C_TABLE = []
for _i in range(256):
    _c = _i
    for _ in range(8):
        _c = (_c >> 1) ^ _CRC32C_POLY if (_c & 1) else (_c >> 1)
    _CRC32C_TABLE.append(_c)


def _crc32c(data: bytes) -> int:
    crc = 0xFFFFFFFF
    for byte in data:
        crc = _CRC32C_TABLE[(crc ^ byte) & 0xFF] ^ (crc >> 8)
    return crc ^ 0xFFFFFFFF


def _mask_crc32c(crc: int) -> int:
    return ((((crc >> 15) | (crc << 17)) & 0xFFFFFFFF) + 0xA282EAD8) & 0xFFFFFFFF


def _varint(value: int) -> bytes:
    if value < 0:
        raise ValueError(f'varint requires non-negative integer, got {value}')
    out = bytearray()
    while value >= 0x80:
        out.append((value & 0x7F) | 0x80)
        value >>= 7
    out.append(value)
    return bytes(out)


def _leveldb_log_record(payload: bytes) -> bytes:
    """Encode a single kFullType LevelDB log/MANIFEST record (< 32 KiB)."""
    if len(payload) > 32768 - 7:
        raise ValueError('Payload exceeds single LevelDB full record block size')
    record_type = 1  # kFullType
    crc = _mask_crc32c(_crc32c(bytes([record_type]) + payload))
    return struct.pack('<IHB', crc, len(payload), record_type) + payload


def _encode_dom_storage_text(text: str) -> bytes:
    """Chromium DOM Storage encoding: prefix 0x01 for Latin-1, 0x00 for UTF-16LE."""
    try:
        return b'\x01' + text.encode('latin-1')
    except UnicodeEncodeError:
        return b'\x00' + text.encode('utf-16le')


def write_chromium_local_storage_leveldb(
    leveldb_dir: Path,
    entries: dict[str, str],
    *,
    origin: str = 'file://',
    extra_raw_entries: list[tuple[bytes, bytes]] | None = None,
    write_lock_file: bool = True,
) -> Path:
    """Create a genuine Chromium-format LevelDB containing `entries` under
    `_<origin>\\0<encoded_key> -> <encoded_value>`, readable by `rusty-leveldb`
    and `core/platform/src/platform/electron_import.rs`."""
    leveldb_dir = Path(leveldb_dir)
    if leveldb_dir.exists():
        shutil.rmtree(leveldb_dir)
    leveldb_dir.mkdir(parents=True, exist_ok=True)

    # MANIFEST-000001: minimal VersionEdit referencing WAL 000003.log.
    comp = b'leveldb.BytewiseComparator'
    version_edit = b''.join([
        _varint(1), _varint(len(comp)), comp,  # Comparator
        _varint(2), _varint(3),                # LogNumber = 3
        _varint(3), _varint(4),                # NextFileNumber = 4
        _varint(4), _varint(0),                # LastSequence = 0
    ])
    (leveldb_dir / 'MANIFEST-000001').write_bytes(_leveldb_log_record(version_edit))
    (leveldb_dir / 'CURRENT').write_bytes(b'MANIFEST-000001\n')

    # 000003.log: single WriteBatch containing all DOM Storage key/value pairs.
    raw_pairs: list[tuple[bytes, bytes]] = []
    origin_prefix = f'_{origin}\x00'.encode('ascii')
    for key, value in sorted(entries.items()):
        raw_pairs.append((
            origin_prefix + _encode_dom_storage_text(key),
            _encode_dom_storage_text(value),
        ))
    if extra_raw_entries:
        raw_pairs.extend(extra_raw_entries)

    batch = bytearray(struct.pack('<QI', 1, len(raw_pairs)))
    for raw_key, raw_val in raw_pairs:
        batch.append(1)  # kTypeValue
        batch.extend(_varint(len(raw_key)))
        batch.extend(raw_key)
        batch.extend(_varint(len(raw_val)))
        batch.extend(raw_val)
    (leveldb_dir / '000003.log').write_bytes(_leveldb_log_record(bytes(batch)))

    if write_lock_file:
        # Simulate a running Electron process holding LOCK (import must ignore LOCK).
        (leveldb_dir / 'LOCK').write_bytes(b'')
    return leveldb_dir


# --- Pure verification & seeding helpers (cross-platform unit-testable) -----

def normalize_windows_path(raw: str | Path) -> str:
    """Normalize a Windows path for case- and slash-insensitive comparison."""
    text = str(raw).strip().strip('"').replace('/', '\\')
    while len(text) > 3 and text.endswith('\\'):
        text = text[:-1]
    return text.lower()


def verify_untrusted_file(
    path: Path,
    *,
    expected_size: int = ELECTRON_051_SIZE,
    expected_sha256: str = ELECTRON_051_SHA256,
    expected_sha512_b64: str = ELECTRON_051_SHA512_B64,
) -> dict:
    """Verify byte size, SHA-256, and SHA-512 of an untrusted downloaded file."""
    path = Path(path)
    if not path.is_file():
        raise ValueError(f'Untrusted artifact does not exist: {path}')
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


def seed_electron_user_data(electron_dir: Path, projects_root: Path) -> dict:
    """Populate realistic Electron 0.5.1 Windows userData (`%APPDATA%\\puppyone`):
    recent projects, locale, Chromium localStorage settings, and a synthetic
    login credential envelope (no real secrets)."""
    electron_dir = Path(electron_dir)
    projects_root = Path(projects_root)
    electron_dir.mkdir(parents=True, exist_ok=True)
    project_alpha = projects_root / 'alpha-project'
    project_beta = projects_root / 'beta-folder'
    project_alpha.mkdir(parents=True, exist_ok=True)
    project_beta.mkdir(parents=True, exist_ok=True)
    (project_alpha / 'README.md').write_text('# Alpha Project\n', encoding='utf-8')
    (project_beta / 'notes.md').write_text('# Beta Project\n', encoding='utf-8')

    workspace_state = {
        'version': 7,
        'lastActiveWorkspacePath': str(project_beta),
        'recentWorkspaces': [
            {
                'path': str(project_alpha),
                'name': 'alpha-project',
                'lastOpenedAt': '2026-11-28T10:00:00.000Z',
            },
            {
                'path': str(project_beta),
                'name': 'beta-folder',
                'displayName': 'Beta Project',
                'lastOpenedAt': '2026-11-29T12:30:00.000Z',
            },
        ],
    }
    (electron_dir / 'desktop-workspace-state.json').write_text(
        json.dumps(workspace_state, indent=2) + '\n',
        encoding='utf-8',
    )
    (electron_dir / 'desktop-locale-preference.json').write_text(
        json.dumps({'version': 1, 'language': 'zh-Hans'}, indent=2) + '\n',
        encoding='utf-8',
    )

    appearance_doc = {
        'schemaVersion': 6,
        'activeRootThemeId': 'default',
        'shared': {
            'pointerCursors': True,
            'showFileIcons': False,
        },
        'byRootTheme': {
            'default': {
                'requestedColorMode': 'dark',
                'requestedSubThemeIds': {
                    'light': 'default.neutral',
                    'dark': 'default.neutral',
                },
            },
        },
        'bySurface': {},
    }
    write_chromium_local_storage_leveldb(
        electron_dir / 'Local Storage' / 'leveldb',
        entries={
            'puppyone.desktop.sidebarCollapsed': 'true',
            'puppyone.desktop.explorerWidth': '312',
            'puppyone.desktop.homepageProjectLayout': 'list',
            'puppyone.desktop.firstRunSignInCompleted.v1': 'true',
            'puppyone.desktop.appearance': json.dumps(appearance_doc),
        },
        extra_raw_entries=[
            (b'_https://other.invalid\x00\x01secret', b'\x01must-not-import'),
        ],
        write_lock_file=True,
    )

    # Synthetic Electron 0.5.1 credential envelope (`desktop-cloud-session.json`),
    # matching `electron/main/auth/credential-store.mjs` without any real secret.
    synthetic_session = {
        'version': 2,
        'encoding': 'safeStorage',
        'ciphertext': base64.b64encode(b'synthetic-electron-0.5.1-session-fixture').decode('ascii'),
    }
    (electron_dir / 'desktop-cloud-session.json').write_text(
        json.dumps(synthetic_session, indent=2) + '\n',
        encoding='utf-8',
    )

    return {
        'electron_dir': electron_dir,
        'project_alpha': project_alpha,
        'project_beta': project_beta,
        'expected_recent_paths': [str(project_beta), str(project_alpha)],
        'expected_recent_names': ['Beta Project', 'alpha-project'],
        'expected_locale': 'zh-Hans',
        'hashes': snapshot_directory_hashes(electron_dir),
    }


def snapshot_directory_hashes(root: Path) -> dict[str, str]:
    """Return relative-path -> SHA-256 hex for every regular file under `root`."""
    root = Path(root)
    result: dict[str, str] = {}
    if not root.is_dir():
        return result
    for path in sorted(root.rglob('*')):
        if path.is_file():
            rel = path.relative_to(root).as_posix()
            result[rel] = hashlib.sha256(path.read_bytes()).hexdigest()
    return result


def verify_electron_user_data_untouched(electron_dir: Path, expected_hashes: dict[str, str]) -> list[str]:
    """Ensure the NSIS upgrade and Rust import never delete or alter Electron userData."""
    actual = snapshot_directory_hashes(electron_dir)
    errors: list[str] = []
    for rel, digest in sorted(expected_hashes.items()):
        if rel not in actual:
            errors.append(f'Electron userData file was removed during upgrade: {rel}')
        elif actual[rel] != digest:
            errors.append(f'Electron userData file was modified during upgrade: {rel}')
    return errors


def find_electron_leftovers(install_dir: Path) -> list[str]:
    """Return sorted relative paths of any legacy Electron 0.5.1 files still present."""
    install_dir = Path(install_dir)
    leftovers = [
        rel for rel in ELECTRON_LEFTOVER_RELATIVE_PATHS
        if (install_dir / rel).exists()
    ]
    return sorted(leftovers)


def verify_install_location(
    electron_install_dir: str | Path,
    rust_install_dir: str | Path,
    install_dir_fs: Path,
) -> list[str]:
    """Verify Rust installed to the same location as Electron 0.5.1 with required files."""
    errors: list[str] = []
    if normalize_windows_path(electron_install_dir) != normalize_windows_path(rust_install_dir):
        errors.append(
            f'Install location changed across upgrade: Electron was at {electron_install_dir!r}, '
            f'Rust registered {rust_install_dir!r}'
        )
    install_dir_fs = Path(install_dir_fs)
    for rel in RUST_REQUIRED_RELATIVE_FILES:
        if not (install_dir_fs / rel).is_file():
            errors.append(f'Missing required Rust file in install directory: {rel}')
    return errors


def verify_shortcuts(
    start_menu_shortcuts: list[dict],
    desktop_shortcuts: list[dict],
    expected_exe: str | Path,
) -> list[str]:
    """Verify Start Menu and Desktop shortcuts point to `puppy-one-rust.exe` with
    zero stale shortcuts pointing to legacy Electron `PuppyOne.exe`."""
    errors: list[str] = []
    expected_norm = normalize_windows_path(expected_exe)

    def check_group(label: str, items: list[dict], *, require_at_least_one: bool) -> None:
        valid_count = 0
        for item in items:
            lnk = item.get('path', '<unknown>')
            target = item.get('target', '')
            target_norm = normalize_windows_path(target)
            if target_norm.endswith('\\puppyone.exe') or target_norm == 'puppyone.exe':
                errors.append(
                    f'Stale Electron {label} shortcut still points to PuppyOne.exe: {lnk} -> {target}'
                )
            elif target_norm == expected_norm:
                valid_count += 1
            else:
                errors.append(
                    f'Unexpected {label} shortcut target: {lnk} -> {target!r} (expected {expected_exe})'
                )
        if require_at_least_one and valid_count == 0:
            errors.append(f'No {label} shortcut points to {expected_exe}')

    check_group('Start Menu', start_menu_shortcuts, require_at_least_one=True)
    check_group('Desktop', desktop_shortcuts, require_at_least_one=True)
    return errors


def verify_registry_entries(
    uninstall_entries: list[dict],
    url_open_command: str | None,
    open_with_entries: list[dict],
    *,
    expected_version: str,
    expected_install_dir: str | Path,
    expected_exe: str | Path,
) -> list[str]:
    """Verify HKCU Uninstall, `puppyone://` protocol, and OpenWithProgids after upgrade."""
    errors: list[str] = []
    expected_dir_norm = normalize_windows_path(expected_install_dir)
    expected_exe_norm = normalize_windows_path(expected_exe)

    puppyone_entries = [
        e for e in uninstall_entries
        if (e.get('DisplayName') or '').strip().lower().startswith('puppyone')
    ]
    if len(puppyone_entries) != 1:
        names = [
            f"{e.get('subkey')} (DisplayName={e.get('DisplayName')!r}, DisplayVersion={e.get('DisplayVersion')!r})"
            for e in puppyone_entries
        ]
        errors.append(
            f'Expected exactly 1 PuppyOne Uninstall registry entry after upgrade, found {len(puppyone_entries)}: {names}'
        )
    else:
        entry = puppyone_entries[0]
        if entry.get('subkey') != RUST_UNINSTALL_KEY:
            errors.append(
                f'Uninstall subkey should be {RUST_UNINSTALL_KEY!r}, got {entry.get("subkey")!r}'
            )
        if entry.get('DisplayVersion') != expected_version:
            errors.append(
                f'Uninstall DisplayVersion mismatch: expected {expected_version!r}, got {entry.get("DisplayVersion")!r}'
            )
        if normalize_windows_path(entry.get('InstallLocation', '')) != expected_dir_norm:
            errors.append(
                f'Uninstall InstallLocation mismatch: expected {expected_install_dir!r}, got {entry.get("InstallLocation")!r}'
            )
        uninstall_cmd = (entry.get('UninstallString') or '').lower()
        if 'uninstall puppyone.exe' in uninstall_cmd or 'uninstall.exe' not in uninstall_cmd:
            errors.append(
                f'UninstallString must point to Rust Uninstall.exe, got {entry.get("UninstallString")!r}'
            )

    if not url_open_command:
        errors.append('HKCU\\Software\\Classes\\puppyone\\shell\\open\\command is missing')
    else:
        cmd_norm = url_open_command.lower().replace('/', '\\')
        if expected_exe_norm not in cmd_norm:
            errors.append(
                f'puppyone:// URL command does not point to {expected_exe}: {url_open_command!r}'
            )
        if '\\puppyone.exe' in cmd_norm:
            errors.append(
                f'puppyone:// URL command still references legacy Electron PuppyOne.exe: {url_open_command!r}'
            )

    for assoc in open_with_entries:
        progid = assoc.get('progid', '')
        command = (assoc.get('command') or '').lower().replace('/', '\\')
        if progid.lower() == LEGACY_ELECTRON_PROGID.lower() or '\\puppyone.exe' in command:
            errors.append(
                f'Stale legacy Electron OpenWith registration remains: progid={progid!r}, command={assoc.get("command")!r}'
            )
    return errors


def infer_candidate_version(installer_path: Path | None, default_version: str) -> str:
    if installer_path is not None:
        match = re.search(r'puppyone-(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)-(?:x64|arm64)-setup\.exe$', installer_path.name)
        if match:
            return match.group(1)
    return default_version


# --- Windows live execution helpers -----------------------------------------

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


def _wait_for_file(path: Path, *, should_exist: bool, timeout_s: float = 60.0) -> None:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        if path.exists() == should_exist:
            return
        time.sleep(0.25)
    state = 'appear' if should_exist else 'disappear'
    raise TimeoutError(f'Timed out waiting for {path} to {state}')


def _download_electron_051(dest_dir: Path) -> Path:
    dest_dir.mkdir(parents=True, exist_ok=True)
    if any(dest_dir.iterdir()):
        raise RuntimeError(f'Untrusted download directory must start empty: {dest_dir}')
    target = dest_dir / ELECTRON_051_FILENAME
    print(f'Downloading real Electron 0.5.1 installer from {ELECTRON_051_URL} -> {target}', flush=True)
    req = urllib.request.Request(ELECTRON_051_URL, headers={'User-Agent': 'puppyone-release-verify'})
    with urllib.request.urlopen(req, timeout=300) as resp, target.open('wb') as out:
        shutil.copyfileobj(resp, out, length=1024 * 1024)
    return target


def _list_hkcu_uninstall_entries() -> list[dict]:
    entries = []
    base = r'Software\Microsoft\Windows\CurrentVersion\Uninstall'
    try:
        root = winreg.OpenKey(winreg.HKEY_CURRENT_USER, base)
    except FileNotFoundError:
        return entries
    with root:
        idx = 0
        while True:
            try:
                subkey_name = winreg.EnumKey(root, idx)
            except OSError:
                break
            idx += 1
            record = {'subkey': subkey_name}
            try:
                with winreg.OpenKey(root, subkey_name) as sub:
                    for field in ('DisplayName', 'DisplayVersion', 'InstallLocation', 'UninstallString', 'QuietUninstallString'):
                        try:
                            val, _ = winreg.QueryValueEx(sub, field)
                            record[field] = str(val)
                        except FileNotFoundError:
                            pass
            except OSError:
                continue
            entries.append(record)
    return entries


def _read_hkcu_default_value(subkey: str) -> str | None:
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, subkey) as key:
            val, _ = winreg.QueryValueEx(key, '')
            return str(val)
    except FileNotFoundError:
        return None


def _inspect_legacy_open_with_entries() -> list[dict]:
    found = []
    legacy_cmd = _read_hkcu_default_value(rf'Software\Classes\{LEGACY_ELECTRON_PROGID}\shell\open\command')
    if legacy_cmd is not None:
        found.append({'progid': LEGACY_ELECTRON_PROGID, 'command': legacy_cmd})
    for ext in ('md', 'markdown', 'csv', 'html', 'htm'):
        subkey = rf'Software\Classes\.{ext}\OpenWithProgids'
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, subkey) as key:
                idx = 0
                while True:
                    try:
                        name, _, _ = winreg.EnumValue(key, idx)
                    except OSError:
                        break
                    idx += 1
                    if name.lower() == LEGACY_ELECTRON_PROGID.lower():
                        found.append({'progid': f'.{ext}:{name}', 'command': legacy_cmd or ''})
        except FileNotFoundError:
            continue
    return found


def _inspect_windows_shortcuts(directories: list[Path]) -> list[dict]:
    lnk_files: list[Path] = []
    for directory in directories:
        if directory.is_dir():
            for lnk in sorted(directory.rglob('*.lnk')):
                if 'puppyone' in lnk.name.lower() or 'puppyone' in lnk.parent.name.lower():
                    lnk_files.append(lnk)
    if not lnk_files:
        return []
    ps_paths = json.dumps([str(p) for p in lnk_files])
    script = (
        '$ErrorActionPreference = "Stop"; '
        '$shell = New-Object -ComObject WScript.Shell; '
        f'$paths = ConvertFrom-Json -InputObject {json.dumps(ps_paths)}; '
        '$out = foreach ($p in $paths) { '
        '  $sc = $shell.CreateShortcut($p); '
        '  [pscustomobject]@{ path = $p; target = $sc.TargetPath; args = $sc.Arguments } '
        '}; '
        'ConvertTo-Json -InputObject @($out) -Compress'
    )
    res = _run(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command', script], capture=True, timeout=30)
    raw = (res.stdout or '').strip()
    if not raw:
        return []
    parsed = json.loads(raw)
    return parsed if isinstance(parsed, list) else [parsed]


def _named_pipe_hello(data_dir: Path, timeout_s: float = 20.0) -> dict:
    """Windows Named Pipe CLI `hello` handshake (mirrors `smoke_windows_nsis.py`)."""
    token = hashlib.sha256(str(data_dir).encode('utf-8')).hexdigest()[:24]
    pipe_name = rf'\\.\pipe\puppyone-cli-{token}'
    kernel32 = ctypes.WinDLL('kernel32', use_last_error=True)

    GENERIC_READ = 0x80000000
    GENERIC_WRITE = 0x40000000
    OPEN_EXISTING = 3
    INVALID_HANDLE_VALUE = ctypes.c_void_p(-1).value

    kernel32.CreateFileW.argtypes = [
        ctypes.c_wchar_p, ctypes.c_uint32, ctypes.c_uint32,
        ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p,
    ]
    kernel32.CreateFileW.restype = ctypes.c_void_p
    kernel32.WaitNamedPipeW.argtypes = [ctypes.c_wchar_p, ctypes.c_uint32]
    kernel32.WaitNamedPipeW.restype = ctypes.c_int
    kernel32.WriteFile.argtypes = [
        ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint32,
        ctypes.POINTER(ctypes.c_uint32), ctypes.c_void_p,
    ]
    kernel32.WriteFile.restype = ctypes.c_int
    kernel32.ReadFile.argtypes = [
        ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint32,
        ctypes.POINTER(ctypes.c_uint32), ctypes.c_void_p,
    ]
    kernel32.ReadFile.restype = ctypes.c_int
    kernel32.CloseHandle.argtypes = [ctypes.c_void_p]
    kernel32.CloseHandle.restype = ctypes.c_int

    deadline = time.monotonic() + timeout_s
    handle = INVALID_HANDLE_VALUE
    while time.monotonic() < deadline:
        kernel32.WaitNamedPipeW(pipe_name, 250)
        h = kernel32.CreateFileW(
            pipe_name, GENERIC_READ | GENERIC_WRITE, 0, None, OPEN_EXISTING, 0, None
        )
        if h != INVALID_HANDLE_VALUE:
            handle = h
            break
        time.sleep(0.1)
    if handle == INVALID_HANDLE_VALUE:
        raise TimeoutError(f'Timed out connecting to Windows CLI Named Pipe {pipe_name}')

    try:
        payload = b'{"protocol":1,"type":"hello"}\n'
        written = ctypes.c_uint32(0)
        ok = kernel32.WriteFile(handle, payload, len(payload), ctypes.byref(written), None)
        if not ok or written.value != len(payload):
            raise OSError(f'WriteFile failed (err={ctypes.get_last_error()})')
        chunks = bytearray()
        buf = ctypes.create_string_buffer(4096)
        while b'\n' not in chunks:
            read_n = ctypes.c_uint32(0)
            ok = kernel32.ReadFile(handle, buf, len(buf), ctypes.byref(read_n), None)
            if not ok or read_n.value == 0:
                break
            chunks.extend(buf.raw[: read_n.value])
        line = chunks.split(b'\n', 1)[0].decode('utf-8').strip()
        return json.loads(line)
    finally:
        kernel32.CloseHandle(handle)


def _build_candidate_installer(work: Path, version: str) -> Path:
    if not shutil.which('makensis'):
        raise SystemExit('makensis is required on PATH to build a candidate Windows NSIS installer')
    out_dir = work / 'candidate-rust'
    pkg_env = {
        **os.environ,
        'VITE_DESKTOP_CLOUD_API_URL': 'https://api.puppyone.ai/api/v1',
        'VITE_DESKTOP_CLOUD_WEB_URL': 'https://try.puppyone.ai',
    }
    _run(
        [
            sys.executable,
            'tools/release/package.py',
            '--target', 'windows',
            '--channel', 'stable',
            '--build-number', '900',
            '--base-version', version,
            '--update-feed-url', 'https://updates.puppyone.ai/desktop/stable/windows/x64/nsis/latest',
            '--out', str(out_dir),
        ],
        env=pkg_env,
    )
    return next((out_dir / 'stable').glob(f'puppyone-{version}-*-setup.exe'))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument(
        '--electron-installer',
        type=Path,
        default=None,
        help='Optional pre-downloaded puppyone-0.5.1-x64-setup.exe (still SHA-256/SHA-512 verified).',
    )
    parser.add_argument(
        '--candidate-installer',
        type=Path,
        default=None,
        help='Pre-built candidate Rust NSIS setup .exe. Built via tools/release/package.py if omitted.',
    )
    parser.add_argument(
        '--candidate-version',
        default=None,
        help='Expected upgraded version (defaults to filename version or package.json version).',
    )
    parser.add_argument(
        '--skip-rust-migration-probe',
        action='store_true',
        help='Skip the cargo test Electron-to-Rust data migration & re-login probe (use only without cargo).',
    )
    parser.add_argument(
        '--allow-overwrite-existing',
        action='store_true',
        help='Proceed even if %%LOCALAPPDATA%%\\Programs\\PuppyOne already exists.',
    )
    args = parser.parse_args(argv)

    if sys.platform != 'win32':
        raise SystemExit('verify-electron-to-rust-windows.py must run on Windows.')

    default_version = json.loads((ROOT / 'package.json').read_text(encoding='utf-8'))['version']
    candidate_version = args.candidate_version or infer_candidate_version(
        args.candidate_installer, default_version
    )
    default_install_dir = Path(os.environ['LOCALAPPDATA']) / 'Programs' / 'PuppyOne'
    if default_install_dir.exists() and not args.allow_overwrite_existing:
        raise SystemExit(
            f'Refusing to overwrite existing installation at {default_install_dir}; '
            'uninstall it first or pass --allow-overwrite-existing.'
        )

    work = Path(tempfile.mkdtemp(prefix='puppyone-win-electron-upgrade-'))
    appdata_electron_dir = Path(os.environ['APPDATA']) / 'puppyone'
    appdata_backup = work / 'appdata-puppyone-backup'
    had_existing_appdata = appdata_electron_dir.exists()
    electron_install_dir = default_install_dir
    electron_uninstaller: Path | None = None
    rust_uninstaller = default_install_dir / RUST_UNINSTALLER

    try:
        # 1. Acquire and verify the real untrusted Electron 0.5.1 installer.
        if args.electron_installer is not None:
            electron_installer = args.electron_installer.resolve()
        else:
            electron_installer = _download_electron_051(work / 'untrusted-electron-0.5.1')
        digests = verify_untrusted_file(electron_installer)
        print(
            f'Verified untrusted {ELECTRON_051_FILENAME}: '
            f'{digests["size"]} bytes, sha256={digests["sha256"]}',
            flush=True,
        )

        # 2. Obtain or build the candidate Rust GPUI NSIS installer.
        if args.candidate_installer is not None:
            candidate_installer = args.candidate_installer.resolve()
            if not candidate_installer.is_file():
                raise SystemExit(f'Candidate installer not found: {candidate_installer}')
        else:
            candidate_installer = _build_candidate_installer(work, candidate_version)
        print(f'Candidate Rust installer: {candidate_installer} (version {candidate_version})', flush=True)

        # 3. Silently install real Electron 0.5.1 and verify its layout.
        pre_uninstall_keys = {e['subkey'] for e in _list_hkcu_uninstall_entries()}
        _run([electron_installer, '/S'], timeout=300)

        post_electron_uninstall = [
            e for e in _list_hkcu_uninstall_entries()
            if (e.get('DisplayName') or '').strip().lower().startswith('puppyone')
            or e['subkey'] not in pre_uninstall_keys
        ]
        puppyone_electron_entries = [
            e for e in post_electron_uninstall
            if (e.get('DisplayName') or '').strip().lower().startswith('puppyone')
        ]
        if not puppyone_electron_entries:
            raise RuntimeError('Electron 0.5.1 install did not register an HKCU Uninstall entry.')
        loc = puppyone_electron_entries[0].get('InstallLocation')
        if loc:
            electron_install_dir = Path(loc)
        rust_uninstaller = electron_install_dir / RUST_UNINSTALLER

        electron_exe = electron_install_dir / 'PuppyOne.exe'
        electron_asar = electron_install_dir / 'resources' / 'app.asar'
        _wait_for_file(electron_exe, should_exist=True, timeout_s=60.0)
        assert electron_asar.is_file(), f'Expected Electron 0.5.1 app.asar at {electron_asar}'
        cand_uninst = electron_install_dir / 'Uninstall PuppyOne.exe'
        if cand_uninst.is_file():
            electron_uninstaller = cand_uninst
        print(
            f'Electron 0.5.1 installed at {electron_install_dir} '
            f'(uninstall keys: {[e["subkey"] for e in puppyone_electron_entries]})',
            flush=True,
        )

        # 4. Seed realistic Electron 0.5.1 user data into %APPDATA%\puppyone.
        if had_existing_appdata:
            shutil.move(str(appdata_electron_dir), str(appdata_backup))
        seeded = seed_electron_user_data(appdata_electron_dir, work / 'projects')
        print(f'Seeded Electron 0.5.1 userData at {appdata_electron_dir}', flush=True)

        # 5. Run the candidate Rust installer the way electron-updater runs NSIS updates.
        _run([candidate_installer, '/S', '--updated'], timeout=300)
        installed_exe = electron_install_dir / RUST_EXECUTABLE
        _wait_for_file(installed_exe, should_exist=True, timeout_s=60.0)

        # 6. Collect all post-upgrade observations and enforce EVERY 5.1 contract.
        failures: list[str] = []

        uninstall_after = _list_hkcu_uninstall_entries()
        rust_entry = next((e for e in uninstall_after if e['subkey'] == RUST_UNINSTALL_KEY), None)
        rust_registered_dir = rust_entry.get('InstallLocation', '') if rust_entry else ''

        failures.extend(
            verify_install_location(electron_install_dir, rust_registered_dir, electron_install_dir)
        )
        leftovers = find_electron_leftovers(electron_install_dir)
        if leftovers:
            failures.append(
                f'Legacy Electron 0.5.1 files left behind in {electron_install_dir}: {", ".join(leftovers)}'
            )

        start_menu_dirs = [Path(os.environ['APPDATA']) / 'Microsoft' / 'Windows' / 'Start Menu' / 'Programs']
        desktop_dirs = [Path(os.environ['USERPROFILE']) / 'Desktop']
        failures.extend(
            verify_shortcuts(
                _inspect_windows_shortcuts(start_menu_dirs),
                _inspect_windows_shortcuts(desktop_dirs),
                installed_exe,
            )
        )
        failures.extend(
            verify_registry_entries(
                uninstall_after,
                _read_hkcu_default_value(r'Software\Classes\puppyone\shell\open\command'),
                _inspect_legacy_open_with_entries(),
                expected_version=candidate_version,
                expected_install_dir=electron_install_dir,
                expected_exe=installed_exe,
            )
        )

        # 7. Verify installed Rust binary identity & CLI Named Pipe handshake.
        identity_res = _run([installed_exe, '--puppyone-build-identity'], capture=True, timeout=30)
        build_identity = json.loads(identity_res.stdout)
        print('Upgraded Rust build-identity:', build_identity, flush=True)
        if build_identity.get('runtime') != 'gpui':
            failures.append(f'Expected gpui runtime, got {build_identity!r}')
        if build_identity.get('version') != candidate_version:
            failures.append(f'Expected version {candidate_version!r}, got {build_identity!r}')
        if build_identity.get('channel') != 'stable':
            failures.append(f'Expected stable channel, got {build_identity!r}')

        cli_data_dir = work / 'cli-data'
        cli_data_dir.mkdir(parents=True, exist_ok=True)
        proc = subprocess.Popen(
            [str(installed_exe), '--puppyone-cli-launch'],
            env={**os.environ, 'PUPPYONE_RUST_DATA_DIR': str(cli_data_dir)},
        )
        try:
            hello = _named_pipe_hello(cli_data_dir)
            print('Upgraded Rust CLI Named Pipe hello reply:', hello, flush=True)
            if not hello.get('ok') or hello.get('app', {}).get('version') != candidate_version:
                failures.append(f'Unexpected CLI hello reply after upgrade: {hello!r}')
            proc.wait(timeout=20)
            if proc.returncode != 0:
                failures.append(f'Upgraded app CLI launch exited with {proc.returncode}')
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)

        # 8. Verify Electron user data survived untouched and migrates cleanly into Rust
        #    while keeping Electron credentials isolated (clean re-sign-in state).
        failures.extend(verify_electron_user_data_untouched(appdata_electron_dir, seeded['hashes']))

        if not args.skip_rust_migration_probe:
            migrated_data_dir = work / 'rust-migrated-data'
            migrated_data_dir.mkdir(parents=True, exist_ok=True)
            probe_env = {
                **os.environ,
                'PUPPYONE_ELECTRON_DATA_DIR': str(appdata_electron_dir),
                'PUPPYONE_RUST_DATA_DIR': str(migrated_data_dir),
                'PUPPYONE_MIGRATION_EXPECT_PROJECT_FIRST': str(seeded['project_beta']),
                'PUPPYONE_MIGRATION_EXPECT_PROJECT_SECOND': str(seeded['project_alpha']),
                'PUPPYONE_MIGRATION_EXPECT_LOCALE': seeded['expected_locale'],
            }
            probe = _run(
                [
                    'cargo', 'test', '--locked',
                    '-p', 'po-app',
                    '--features', 'native-probes',
                    '--bin', 'puppy-one-rust',
                    'features::settings::preferences_store::e2e_native_tests::'
                    'electron_upgrade_migrates_data_and_requires_clean_re_sign_in',
                    '--', '--exact', '--nocapture',
                ],
                env=probe_env,
                capture=True,
            )
            print(probe.stdout, flush=True)
            if probe.stderr:
                print(probe.stderr, file=sys.stderr, flush=True)
            if 'test result: ok. 1 passed' not in probe.stdout:
                failures.append('Rust Electron-to-Rust migration probe did not execute 1 passing test')
            failures.extend(verify_electron_user_data_untouched(appdata_electron_dir, seeded['hashes']))

        if failures:
            print('\nElectron 0.5.1 -> Rust Windows upgrade verification FAILED:', file=sys.stderr)
            for item in failures:
                print(f'  - {item}', file=sys.stderr)
            return 1

        print(
            f'Windows Electron {ELECTRON_051_VERSION} -> Rust {candidate_version} '
            'upgrade verification PASSED.',
            flush=True,
        )
        return 0
    finally:
        if rust_uninstaller.is_file():
            _run([rust_uninstaller, '/S'], check=False, timeout=120)
        if electron_uninstaller is not None and electron_uninstaller.is_file():
            _run([electron_uninstaller, '/S'], check=False, timeout=120)
        if appdata_electron_dir.exists():
            shutil.rmtree(appdata_electron_dir, ignore_errors=True)
        if had_existing_appdata and appdata_backup.exists():
            shutil.move(str(appdata_backup), str(appdata_electron_dir))
        shutil.rmtree(work, ignore_errors=True)


if __name__ == '__main__':
    raise SystemExit(main())
