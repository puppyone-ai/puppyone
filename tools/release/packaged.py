"""`packaged-desktop-build-verifier.mjs` for a GPUI macOS release directory:
the packaged app's metadata, the identity its executable reports, its update
feed, its icon, the artifact names and the release tag all name one build.
An Internal app carrying the Stable feed, another channel's artwork or a
DMG named after another version is refused before anything is published.
"""
import json
import plistlib
import re
import subprocess
from pathlib import Path

import feed
import icon
import identity

EXECUTABLE = 'puppy-one-rust'
# What the executable reports and build-info.json records alike.
SHARED = ('runtime', 'channel', 'version', 'buildId', 'commitSha', 'builtAt', 'sourceDirty')


def read_identity(app):
    """What the packaged executable says it is (`--puppyone-build-identity`)."""
    executable = Path(app) / 'Contents/MacOS' / EXECUTABLE
    result = subprocess.run([str(executable), '--puppyone-build-identity'],
                            capture_output=True, text=True, timeout=60)
    if result.returncode != 0:
        raise ValueError(f'{app} does not report its build identity')
    return json.loads(result.stdout)


def verify_macos(directory, channel, *, report=read_identity, verify_icon=icon.verify_app,
                 tag=None, update_feed=None):
    """Raises `ValueError` (or `FileNotFoundError`) for the first thing that
    does not agree; returns the verified app and its distributables."""
    directory = Path(directory)
    policy = identity.policy(channel)
    app = directory / f'{policy["name"]}.app'
    others = [p.name for p in directory.glob('*.app') if p != app]
    if not app.is_dir() or others:
        raise ValueError(f'The release must hold exactly {app.name}; found {others or "none"}')
    contents = app / 'Contents'
    build_info = json.loads((contents / 'Resources/build-info.json').read_text())
    version = build_info.get('version')
    if build_info.get('channel') != channel or build_info.get('runtime') != 'gpui':
        raise ValueError(f'build-info.json is not a GPUI {channel} build')
    if tag is not None:
        identity.check_release_tag(build_info, tag)

    computer = contents / 'MacOS/puppyone'
    if not computer.is_file() or not computer.stat().st_mode & 0o111:
        raise ValueError('Missing executable PuppyOne CLI')
    cli = subprocess.run([str(computer), '--version'], capture_output=True, text=True, timeout=15)
    manifest = Path(__file__).resolve().parents[2] / 'cli/package.json'
    cli_version = json.loads(manifest.read_text(encoding='utf-8'))['version']
    if cli.returncode or cli.stdout.strip() != f'puppyone {cli_version}':
        raise ValueError('PuppyOne CLI version does not match the CLI manifest')
    metadata = subprocess.run([str(computer), 'version', '--json'], capture_output=True, text=True, timeout=15)
    details = json.loads(metadata.stdout) if metadata.returncode == 0 else {}
    if details.get('build') != version or details.get('cli') != cli_version or details.get('distribution') != 'native':
        raise ValueError('PuppyOne CLI build does not match Desktop')

    info = plistlib.loads((contents / 'Info.plist').read_bytes())
    expected = {
        'CFBundleIdentifier': policy['id'],
        'CFBundleName': policy['name'],
        'CFBundleDisplayName': policy['name'],
        'CFBundleExecutable': EXECUTABLE,
        'CFBundleShortVersionString': build_info.get('baseVersion'),
        'CFBundleVersion': build_info.get('buildId') if channel != 'dev' else build_info.get('baseVersion'),
    }
    for key, value in expected.items():
        if info.get(key) != value:
            raise ValueError(f'Info.plist {key} is {info.get(key)!r}, not {value!r}')

    embedded = report(app)
    if ('personalComputersEnabled' in build_info
            and (not isinstance(build_info['personalComputersEnabled'], bool)
                 or embedded.get('personalComputersEnabled') is not build_info['personalComputersEnabled'])):
        raise ValueError('Executable personal computer availability differs from build-info.json')
    for key in SHARED:
        if embedded.get(key) != build_info.get(key):
            raise ValueError(f'The packaged executable reports {key} {embedded.get(key)!r}, '
                             f'but build-info.json records {build_info.get(key)!r}')
    canonical = update_feed or identity.platform_feed(channel, 'mac')
    if embedded.get('updateFeedUrl') != canonical:
        raise ValueError(f'The {channel} app embeds the update feed {embedded.get("updateFeedUrl")!r}, '
                         f'not its canonical update feed {canonical!r}')

    verify_icon(app, channel)

    # Verify `desktop-cloud.json` is bundled and valid for published channels:
    # a missing or malformed file silently disables accounts and all billing.
    if channel in ('stable', 'internal'):
        resources = contents / 'Resources'
        if (resources / 'native-ui-sdk.tar.gz').exists() or not all(
                (resources / name).is_file() for name in
                ('native-ui-sdk.parts', 'native-ui-sdk.sha256', 'native-ui-rustc.txt')):
            raise ValueError('Expected only Creative SDK pins in packaged app')
        cloud_path = contents / 'Resources/desktop-cloud.json'
        if not cloud_path.is_file():
            raise ValueError(f'{app.name} is missing Resources/desktop-cloud.json')
        cloud = json.loads(cloud_path.read_text(encoding='utf-8'))
        validated = identity.cloud_configuration(cloud.get('apiBase', ''), cloud.get('webOrigin', ''))
        if cloud.get('schemaVersion') != 1 or validated != cloud:
            raise ValueError(f'Resources/desktop-cloud.json has invalid schema: {cloud!r}')
        from urllib.parse import urlparse
        expected_api_host = 'api.puppyone.ai' if channel == 'stable' else 'qubits-api.puppyone.ai'
        actual_api_host = urlparse(cloud['apiBase']).hostname
        if actual_api_host != expected_api_host:
            raise ValueError(
                f'Resources/desktop-cloud.json apiBase host {actual_api_host!r} does not match '
                f'{channel} host {expected_api_host!r}'
            )
        expected_web_host = 'try.puppyone.ai' if channel == 'stable' else 'qubits-try.puppyone.ai'
        actual_web_host = urlparse(cloud['webOrigin']).hostname
        if actual_web_host != expected_web_host:
            raise ValueError(
                f'Resources/desktop-cloud.json webOrigin host {actual_web_host!r} does not match '
                f'{channel} host {expected_web_host!r}'
            )

    stem = re.compile(rf'^puppyone-{re.escape(version)}-(arm64|x64)\.(dmg|zip)$')
    dmgs = sorted(directory.glob('*.dmg'))
    zips = sorted(directory.glob('*.zip'))
    for artifact in dmgs + zips:
        if not stem.match(artifact.name):
            raise ValueError(f'{artifact.name} is not named after {version}')
    if len(dmgs) != 1 or len(zips) != 1:
        raise ValueError('The release must hold one DMG and one update ZIP')
    metadata = directory / feed.filename(channel)
    parsed = feed.parse(metadata.read_text())
    if parsed['version'] != version or parsed['path'] != zips[0].name:
        raise ValueError(f'{metadata.name} names {parsed["version"]} {parsed["path"]}, '
                         f'not {version} {zips[0].name}')
    for file in parsed['files']:
        archive = directory / file['url']
        if not archive.is_file() or archive.stat().st_size != file['size'] or feed.sha512(archive) != file['sha512']:
            raise ValueError(f'{file["url"]} does not match {metadata.name}')
    return {'application': app, 'distributables': [dmgs[0], zips[0]], 'metadata': metadata}
