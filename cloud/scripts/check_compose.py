"""Validate the monorepo Compose configurations without starting any services."""

import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

CLOUD = Path(__file__).resolve().parents[1]
GROUPS = ("base", "devices", "screen", "compute", "microvm", "compute+screen", "microvm+screen")


def check(group: str, env: dict, env_file: Path) -> None:
    compose = ["docker-compose"] if shutil.which("docker-compose") else ["docker", "compose"]
    args = [*compose, "--env-file", str(env_file), "-f", "docker-compose.yml"]
    if group != "base":
        for tag in group.split("+"):
            args.extend(["-f", f"compose.{tag}.yml"])
    config = subprocess.check_output(
        [*args, "config", "--format", "json"], cwd=CLOUD / "docker", env=env
    )
    services = json.loads(config)["services"]
    for name, expected in (("web", CLOUD.parent / "web"), ("api", CLOUD / "backend")):
        build = services[name]["build"]
        assert Path(build["context"]).resolve() == expected
        assert (expected / build["dockerfile"]).is_file()

    api = services["api"]["environment"]
    if group == "devices":
        assert set(services) == {
            "api",
            "web",
            "device-gateway",
            "db",
            "redis",
            "auth",
            "rest",
            "kong",
            "migrate",
        }
        for name in ("device-gateway", "api"):
            service = services[name]
            assert {"kong", "migrate", "redis"} <= set(service["depends_on"])
            for flag in ("GIT_HOSTING_ENABLED", "VERSION_ENGINE_ENABLED", "CLOUD_COMPUTE_ENABLED"):
                assert service["environment"][flag] == "false"
    else:
        assert api["GIT_HOSTING_ENABLED"] == "true"
        assert {"minio", "storage-init", "mcp"} <= set(services)

    compute = "microvm" if "microvm" in group else "docker" if "compute" in group else None
    assert api["CLOUD_COMPUTE_ENABLED"] == ("true" if compute else "false")
    if compute:
        assert api["CLOUD_AGENT_SANDBOX_PROVIDER"] == compute
    assert bool(api.get("CLOUD_SCREEN_TURN_URLS")) == ("screen" in group)
    print(f"{group}: validated")


def main() -> None:
    with tempfile.TemporaryDirectory() as directory:
        env = {k: os.environ[k] for k in ("PATH", "LANG", "TMPDIR") if k in os.environ}
        env.update(HOME=directory, DOCKER_CONFIG=directory)
        env_file = Path(directory) / "example-env"
        subprocess.run(
            [sys.executable, str(CLOUD / "scripts/init_self_hosted.py"), "--output", str(env_file)],
            env=env,
            check=True,
            stdout=subprocess.DEVNULL,
        )
        env.update(
            TURN_PUBLIC_IP="192.0.2.1",
            CLOUD_SCREEN_TURN_SECRET="t" * 48,
            MICROVM_IMAGE="worker@sha256:" + "0" * 64,
            MICROVM_TARGET_ID="layout-review",
            MICROVM_ENGINE_HOST="engine.invalid",
            MICROVM_TLS_DIR=directory,
        )
        for group in GROUPS:
            check(group, env, env_file)


if __name__ == "__main__":
    main()
