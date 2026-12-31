"""Release-time system packages. End users never run an installer from the network."""
import hashlib
import io
import json
import os
import shutil
import tarfile
import urllib.request
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
DRIVER = json.loads((HERE.parents[1] / "shared/rust/packages/cua-driver.json").read_text())
MAX_BYTES = 128 * 1024 * 1024


def archive(suffix):
    version = DRIVER["version"]
    name = f"cua-driver-rs-{version}-{suffix}"
    cache = os.environ.get("PUPPYONE_PACKAGE_CACHE")
    if cache:
        source = (Path(cache) / name).open("rb")
    else:
        url = f"https://github.com/trycua/cua/releases/download/cua-driver-rs-v{version}/{name}"
        source = urllib.request.urlopen(url, timeout=90)
    with source:
        data = source.read(MAX_BYTES + 1)
    if len(data) > MAX_BYTES or hashlib.sha256(data).hexdigest() != DRIVER["archives"][suffix]:
        raise ValueError(f"Invalid PuppyOne system package {name}")
    return io.BytesIO(data)


def stage_driver(directory, resources, target):
    """Extract only fixed regular executables from the reviewed release."""
    suffix = {
        "macos": "darwin-universal-binary.tar.gz",
        "win-x64": "windows-x86_64-binary.zip",
        "win-arm64": "windows-arm64-binary.zip",
    }[target]
    data = archive(suffix)
    if target == "macos":
        with tarfile.open(fileobj=data, mode="r:gz") as tar:
            member = tar.getmember("cua-driver")
            if not member.isfile() or not 0 < member.size <= MAX_BYTES:
                raise ValueError("Invalid driver executable")
            files = {member.name: tar.extractfile(member).read()}
    else:
        with zipfile.ZipFile(data) as package:
            files = {name: package.read(name) for name in ("cua-driver.exe", "cua-driver-uia.exe")}
    binaries = []
    for name, payload in files.items():
        if not 0 < len(payload) <= MAX_BYTES:
            raise ValueError("Invalid driver size")
        dest = Path(directory) / name
        dest.write_bytes(payload)
        dest.chmod(0o755)
        binaries.append(dest)
    shutil.copyfile(HERE / "cua-driver-LICENSE.txt", Path(resources) / "cua-driver-LICENSE.txt")
    return binaries


def receipt(binaries, resources):
    """Record final bytes after nested signing. Cover this file with the outer signature."""
    hashes = {path.name: hashlib.sha256(path.read_bytes()).hexdigest() for path in binaries}
    entry = {"id": "cua-driver", "version": DRIVER["version"], "files": hashes}
    (Path(resources) / "cua-driver.json").write_text(json.dumps(entry, sort_keys=True) + "\n", encoding="utf-8")
