#!/usr/bin/env python3
"""Release gate for Windows Authenticode signing policy in Stable releases.

An unsigned Rust Windows build stamps no trusted update publisher
(`PUPPYONE_WIN_EXPECTED_PUBLISHERS` in `tools/release/targets/windows.py`),
and the Windows updater refuses updates when the running binary is unsigned or
has an empty publisher allowlist (`shared/rust/platform/src/platform/updates/installer/windows.rs`,
`shared/rust/platform/src/platform/updates/mod.rs`).

Therefore, shipping `windows_signing=unsigned` in `desktop-stable-release.yml`
means users who install that Windows release will NEVER auto-update and must
download future releases manually. This gate:
  1. Always writes a clear notice into `$GITHUB_STEP_SUMMARY` when
     `windows_signing=unsigned` is selected.
  2. Fails closed (exits non-zero) unless `confirm_unsigned_windows_no_auto_update`
     is explicitly set to `UNSIGNED-NO-AUTO-UPDATE`.
"""
import argparse
import os
import re
import sys
from pathlib import Path

VALID_SIGNING_MODES = ('unsigned', 'authenticode')
REQUIRED_UNSIGNED_CONFIRMATION = 'UNSIGNED-NO-AUTO-UPDATE'

UNSIGNED_WARNING_ZH = '这批 Windows 用户以后不会自动更新'
UNSIGNED_WARNING_EN = (
    'Users who install this unsigned Windows build will NOT receive automatic updates'
)


def evaluate(signing_mode: str, confirm_unsigned: str | None = None) -> dict:
    """Evaluate Windows signing policy and confirmation for a Stable release run."""
    mode = (signing_mode or '').strip()
    if mode not in VALID_SIGNING_MODES:
        raise ValueError(
            f'Unsupported windows_signing mode {signing_mode!r}; '
            f'expected one of {", ".join(VALID_SIGNING_MODES)}.'
        )
    confirmation = (confirm_unsigned or '').strip()

    if mode == 'authenticode':
        summary = '\n'.join([
            '### Windows Stable Signing Policy: `authenticode`',
            '',
            '- Windows binaries and the NSIS installer will be Authenticode-signed with a trusted timestamp.',
            '- `PUPPYONE_WIN_EXPECTED_PUBLISHERS` will be stamped from `WINDOWS_SIGNER_SUBJECT`, so Windows auto-updates remain enabled.',
            '',
        ])
        return {
            'allowed': True,
            'mode': mode,
            'confirmed': True,
            'error': None,
            'summary': summary,
        }

    confirmed = confirmation == REQUIRED_UNSIGNED_CONFIRMATION
    status_line = (
        f'- **Acknowledgement:** Confirmed (`confirm_unsigned_windows_no_auto_update={REQUIRED_UNSIGNED_CONFIRMATION}`). Proceeding with unsigned Windows build.'
        if confirmed
        else (
            f'- **BLOCKED:** Missing required acknowledgement. Set `confirm_unsigned_windows_no_auto_update` '
            f'to `{REQUIRED_UNSIGNED_CONFIRMATION}` to confirm before releasing an unsigned Windows build.'
        )
    )
    summary = '\n'.join([
        '### ⚠️ Windows Stable Signing Policy: `unsigned` (Auto-Updates Disabled)',
        '',
        f'> **警告：{UNSIGNED_WARNING_ZH}。** 装上该未签名版本的 Windows 用户以后必须手动到官网下载新版安装。',
        f'> **Warning:** {UNSIGNED_WARNING_EN}. They will have to download and install future versions manually.',
        '',
        '- **Technical reason:** Without Authenticode signing, `tools/release/targets/windows.py` leaves `PUPPYONE_WIN_EXPECTED_PUBLISHERS` empty and `shared/rust/platform/src/platform/updates/installer/windows.rs` + `shared/rust/platform/src/platform/updates/mod.rs` keep auto-updates permanently disabled for that build.',
        status_line,
        '',
    ])
    error = None if confirmed else (
        f'Refusing to run Desktop Stable Release with windows_signing=unsigned: '
        f'{UNSIGNED_WARNING_ZH} ({UNSIGNED_WARNING_EN}). '
        f'To proceed deliberately, set input `confirm_unsigned_windows_no_auto_update` '
        f'to `{REQUIRED_UNSIGNED_CONFIRMATION}`.'
    )
    return {
        'allowed': confirmed,
        'mode': mode,
        'confirmed': confirmed,
        'error': error,
        'summary': summary,
    }


def write_summary(markdown: str, summary_path: str | Path | None = None) -> Path | None:
    """Append `markdown` to the GitHub Actions step summary file when configured."""
    target = summary_path if summary_path is not None else os.environ.get('GITHUB_STEP_SUMMARY')
    if not target:
        return None
    path = Path(target)
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open('a', encoding='utf-8') as handle:
        handle.write(markdown)
        if not markdown.endswith('\n'):
            handle.write('\n')
    return path


def _extract_job_block(workflow_text: str, job_name: str) -> str | None:
    normalized = workflow_text.replace('\r\n', '\n').replace('\r', '\n')
    matches = list(re.finditer(r'^  ([A-Za-z0-9_-]+):\s*$', normalized, flags=re.MULTILINE))
    for idx, match in enumerate(matches):
        if match.group(1) == job_name:
            end = matches[idx + 1].start() if idx + 1 < len(matches) else len(normalized)
            return normalized[match.start():end]
    return None


def _extract_input_block(workflow_text: str, input_name: str) -> str | None:
    normalized = workflow_text.replace('\r\n', '\n').replace('\r', '\n')
    matches = list(re.finditer(r'^      ([A-Za-z0-9_-]+):\s*$', normalized, flags=re.MULTILINE))
    for idx, match in enumerate(matches):
        if match.group(1) == input_name:
            end = matches[idx + 1].start() if idx + 1 < len(matches) else len(normalized)
            # Stop if indentation drops before next input (e.g. `permissions:` or `jobs:`).
            segment = normalized[match.start():end]
            stop = re.search(r'^\S|^  \S|^    \S', segment[len(match.group(0)):], flags=re.MULTILINE)
            if stop:
                segment = segment[:len(match.group(0)) + stop.start()]
            return segment
    return None


def inspect_stable_release_workflow(workflow_text: str) -> list[str]:
    """Static contract verification for `.github/workflows/desktop-stable-release.yml`."""
    errors: list[str] = []
    if not workflow_text or not workflow_text.strip():
        return ['desktop-stable-release.yml is empty']

    confirm_input = _extract_input_block(workflow_text, 'confirm_unsigned_windows_no_auto_update')
    if confirm_input is None:
        errors.append('missing workflow_dispatch input `confirm_unsigned_windows_no_auto_update`')
    else:
        if 'required: false' not in confirm_input:
            errors.append('`confirm_unsigned_windows_no_auto_update` must have `required: false` so authenticode runs stay unblocked')
        if REQUIRED_UNSIGNED_CONFIRMATION in re.findall(r'default:\s*(.+)', confirm_input):
            errors.append('`confirm_unsigned_windows_no_auto_update` default must NOT pre-confirm unsigned releases')
        if not re.search(r'default:\s*(""|' + r"''" + r')\s*$', confirm_input, flags=re.MULTILINE):
            errors.append('`confirm_unsigned_windows_no_auto_update` must default to an empty string ("")')

    resolve_job = _extract_job_block(workflow_text, 'resolve')
    if resolve_job is None:
        errors.append('missing `resolve` job in desktop-stable-release.yml')
    else:
        if 'tools/release/windows_signing_policy.py' not in resolve_job:
            errors.append('`resolve` job must invoke `tools/release/windows_signing_policy.py`')
        if '${{ inputs.windows_signing }}' not in resolve_job:
            errors.append('`resolve` job must pass `${{ inputs.windows_signing }}` to the signing policy gate')
        if '${{ inputs.confirm_unsigned_windows_no_auto_update }}' not in resolve_job:
            errors.append('`resolve` job must pass `${{ inputs.confirm_unsigned_windows_no_auto_update }}` to the signing policy gate')

    for job_name in ('mac-app', 'mac-sdk', 'win-app', 'win-sdk', 'build-macos', 'build-windows'):
        job = _extract_job_block(workflow_text, job_name)
        if job is None:
            errors.append(f'missing `{job_name}` job in desktop-stable-release.yml')
            continue
        required = {'build-macos': '[resolve, mac-app, mac-sdk]',
                    'build-windows': '[resolve, win-app, win-sdk]'}.get(job_name, 'resolve')
        if not re.search(r'^    needs: ' + re.escape(required) + r'$', job, re.MULTILINE):
            errors.append(f'`{job_name}` must depend on `resolve` so unsigned confirmation blocks before building')
        if job_name == 'build-windows' and "needs.resolve.result == 'success'" not in job:
            errors.append('Windows signing requires explicit success of the policy gate')

    return errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument(
        '--signing-mode',
        required=True,
        help='Selected `windows_signing` workflow input (`unsigned` or `authenticode`).',
    )
    parser.add_argument(
        '--confirm-unsigned',
        default='',
        help=(
            'Selected `confirm_unsigned_windows_no_auto_update` input; '
            f'must equal `{REQUIRED_UNSIGNED_CONFIRMATION}` when `--signing-mode unsigned`.'
        ),
    )
    parser.add_argument(
        '--summary-file',
        default=None,
        help='Path to append the Markdown run summary (defaults to $GITHUB_STEP_SUMMARY).',
    )
    args = parser.parse_args(argv)

    try:
        decision = evaluate(args.signing_mode, args.confirm_unsigned)
    except ValueError as exc:
        print(f'ERROR: {exc}', file=sys.stderr)
        return 2

    write_summary(decision['summary'], args.summary_file)
    if not decision['allowed']:
        print(f"ERROR: {decision['error']}", file=sys.stderr)
        return 1

    if decision['mode'] == 'unsigned':
        print(
            f'WARNING: {UNSIGNED_WARNING_ZH} ({UNSIGNED_WARNING_EN}). '
            f'Explicit confirmation ({REQUIRED_UNSIGNED_CONFIRMATION}) received.'
        )
    else:
        print('Windows signing mode: authenticode (auto-updates enabled).')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
