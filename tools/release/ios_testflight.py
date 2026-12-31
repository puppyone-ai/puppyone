"""Build the iPhone app and its Widget from the desktop release coordinates."""
import argparse
import base64
import json
import os
from pathlib import Path
import plistlib
import re
import subprocess
import tempfile

import identity

ROOT = Path(__file__).resolve().parents[2]
IOS = ROOT / 'mobile' / 'ios'
CLOUD = {
    'internal': ('https://qubits-api.puppyone.ai/api/v1', 'https://qubits-try.puppyone.ai'),
    'stable': ('https://api.puppyone.ai/api/v1', 'https://try.puppyone.ai'),
}


def base_version():
    version = json.loads((ROOT / 'package.json').read_text())['version']
    if not identity.BASE_VERSION.fullmatch(version):
        raise ValueError('Expected a numeric three-part version in package.json')
    return version


def build_number(version, channel, env):
    """Namespace reruns and promoted builds under the tested Internal run."""
    if channel not in CLOUD:
        raise ValueError('Unknown iOS release channel')
    internal = re.fullmatch(r'v' + re.escape(version) + r'-internal\.([1-9][0-9]{0,3})',
                            env.get('IOS_INTERNAL_TAG', ''))
    attempt = env.get('GITHUB_RUN_ATTEMPT', '')
    if not internal or not re.fullmatch(r'[1-9][0-9]?', attempt):
        raise ValueError('Invalid Internal tag, version or workflow attempt')
    number = internal.group(1)
    ref = env.get('GITHUB_REF')
    if channel == 'internal':
        if ref not in ('refs/heads/qubits', 'refs/heads/main') or number != env.get('GITHUB_RUN_NUMBER'):
            raise ValueError('Internal upload must match the published Internal run')
    elif ref != f'refs/tags/v{version}':
        raise ValueError('Stable upload must match the approved desktop tag')
    return f'{number}.{int(channel == "stable")}.{attempt}'


def export_options(channel, team):
    if channel not in CLOUD or not team:
        raise ValueError('Missing release channel or team')
    return {
        'method': 'app-store-connect',
        'destination': 'upload',
        'teamID': team,
        'signingStyle': 'automatic',
        'manageAppVersionAndBuildNumber': False,
        'testFlightInternalTestingOnly': channel == 'internal',
        'uploadSymbols': True,
    }


def verify_archive(archive, version, build, channel):
    app = archive / 'Products' / 'Applications' / 'PuppyOne.app'
    widget = app / 'PlugIns' / 'PuppyOneWidgets.appex'
    for bundle, identifier in [(app, 'ai.puppyone.mobile'), (widget, 'ai.puppyone.mobile.widgets')]:
        info = plistlib.loads((bundle / 'Info.plist').read_bytes())
        expected = {
            'CFBundleIdentifier': identifier,
            'CFBundleShortVersionString': version,
            'CFBundleVersion': build,
            'CFBundleSupportedPlatforms': ['iPhoneOS'],
        }
        for key, value in expected.items():
            if info.get(key) != value:
                raise ValueError(f'{bundle.name}: expected {key} = {value}, found {info.get(key)}')
    api, web = CLOUD[channel]
    if json.loads((app / 'desktop-cloud.json').read_text()) != identity.cloud_configuration(api, web):
        raise ValueError('Archived cloud endpoints do not match the release channel')
    privacy = plistlib.loads((app / 'PrivacyInfo.xcprivacy').read_bytes())
    # App preferences and metadata for drafts and state in the app container.
    for category, reason in [('UserDefaults', 'CA92.1'), ('FileTimestamp', 'C617.1')]:
        if not any(entry.get('NSPrivacyAccessedAPIType') == 'NSPrivacyAccessedAPICategory' + category
                   and reason in entry.get('NSPrivacyAccessedAPITypeReasons', [])
                   for entry in privacy.get('NSPrivacyAccessedAPITypes', [])):
            raise ValueError(f'Missing {category} privacy declaration')


def build_archive(output, version, build, channel, team='', auth=()):
    archive = output / 'PuppyOne.xcarchive'
    subprocess.run(['xcodegen', 'generate'], cwd=IOS, check=True)
    signing = ['CODE_SIGNING_ALLOWED=NO']
    if team:
        signing = [f'DEVELOPMENT_TEAM={team}', 'CODE_SIGN_STYLE=Automatic', *auth]
    subprocess.run([
        'xcodebuild', '-quiet', '-project', 'PuppyOne.xcodeproj', '-scheme', 'PuppyOne',
        '-configuration', 'Release', '-destination', 'generic/platform=iOS',
        '-derivedDataPath', str(output / 'DerivedData'), '-archivePath', str(archive),
        f'CURRENT_PROJECT_VERSION={build}', *signing, 'archive',
    ], cwd=IOS, check=True)
    verify_archive(archive, version, build, channel)
    if team:
        subprocess.run(['codesign', '--verify', '--deep', '--strict',
                        str(archive / 'Products/Applications/PuppyOne.app')], check=True)
    return archive


def upload(output, version, channel):
    if (os.environ.get('GITHUB_REPOSITORY') != 'puppyone-ai/puppyone'
            or os.environ.get('GITHUB_EVENT_NAME') != 'workflow_dispatch'
            or os.environ.get('IOS_TESTFLIGHT_ENABLED') != 'true'):
        raise ValueError('TestFlight upload requires the enabled release workflow')
    build = build_number(version, channel, os.environ)
    key_data = os.environ.pop('APPLE_API_KEY_BASE64', '')
    team = os.environ.get('APPLE_TEAM_ID', '')
    key_id = os.environ.get('APPLE_API_KEY_ID', '')
    issuer = os.environ.get('APPLE_API_ISSUER', '')
    if not (key_data and team and issuer and re.fullmatch('[A-Z0-9]+', key_id)):
        raise ValueError('Missing Apple team or App Store Connect credentials in ios-testflight')
    with tempfile.TemporaryDirectory() as scratch:
        key = Path(scratch) / f'AuthKey_{key_id}.p8'
        key.write_bytes(base64.b64decode(''.join(key_data.split()), validate=True))
        key.chmod(0o600)
        auth = ['-allowProvisioningUpdates', '-authenticationKeyPath', str(key),
                '-authenticationKeyID', key_id, '-authenticationKeyIssuerID', issuer]
        archive = build_archive(output, version, build, channel, team, auth)
        options = Path(scratch) / 'ExportOptions.plist'
        options.write_bytes(plistlib.dumps(export_options(channel, team)))
        subprocess.run(['xcodebuild', '-exportArchive', '-archivePath', str(archive),
                        '-exportPath', str(output / 'export'), '-exportOptionsPlist', str(options),
                        *auth], cwd=IOS, check=True)
    return build


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices=['version', 'configure', 'rehearse', 'upload'])
    args = parser.parse_args()
    version = base_version()
    channel = os.environ.get('IOS_CHANNEL', 'internal')
    if args.action == 'version':
        print(f'MARKETING_VERSION = {version}')
        return
    if args.action == 'configure':
        if os.environ.get('IOS_INTERNAL_TAG'):
            build_number(version, channel, os.environ)
        api, web = CLOUD[channel]
        print(f'VITE_DESKTOP_CLOUD_API_URL={api}')
        print(f'VITE_DESKTOP_CLOUD_WEB_URL={web}')
        return
    root = IOS / 'build'
    root.mkdir(exist_ok=True)
    output = Path(tempfile.mkdtemp(prefix='testflight-', dir=root))
    if args.action == 'rehearse':
        build = '1.0.1'
        archive = build_archive(output, version, build, channel)
        print(f'Verified unsigned device archive {archive}')
        result = 'Unsigned rehearsal (no upload)'
    else:
        build = upload(output, version, channel)
        result = 'Uploaded to App Store Connect (Apple processing pending)'
    message = f'{result} · iOS {version} ({build}) · {channel}'
    print(message)
    if os.environ.get('GITHUB_STEP_SUMMARY'):
        with open(os.environ['GITHUB_STEP_SUMMARY'], 'a') as summary:
            print(message, file=summary)


if __name__ == '__main__':
    main()
