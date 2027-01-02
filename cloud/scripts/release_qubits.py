"""Promote a tested Cloud image and Web tree to Qubits only.

The protected environment owns the explicit service inventory and the last
verified schema tree. SQL changes require a separate reviewed migration.
"""

import json
import os
import re
import subprocess
import time

from src.infra.data_migrations.release import web
from src.infra.data_migrations.release.railway import Railway

IMAGE = "ghcr.io/puppyone-ai/puppyone-qubits-backend"
ROLES = {
    "api",
    "mcp_server",
    "agent_worker",
    "upload_worker",
    "import_worker",
    "synchronize_worker",
    "device_gateway",
    "ssh_gateway",
    "chat_gateway",
}


def validate(config, sha, image):
    if (
        os.environ["GITHUB_REPOSITORY"] != web.REPO
        or os.environ["GITHUB_REF"] != "refs/heads/qubits"
        or os.environ["GITHUB_EVENT_NAME"] != "push"
        or not re.fullmatch("[a-f0-9]{40}", sha)
        or not re.fullmatch(re.escape(IMAGE) + "@sha256:[a-f0-9]{64}", image)
    ):
        raise ValueError("Expected a Qubits push and its digest-pinned image")
    services = config["services"]
    if set(services) != ROLES | {"frontend"} or len({s["id"] for s in services.values()}) != len(
        services
    ):
        raise ValueError("Incomplete or duplicated Qubits services")
    tree = subprocess.check_output(["git", "rev-parse", "HEAD:cloud/supabase"], text=True).strip()
    if tree != os.environ["VERIFIED_SUPABASE_TREE"]:
        raise ValueError("Database changes require independent migration and verification")
    if web.github("commits/qubits")["sha"] != sha:
        raise RuntimeError("Superseded Qubits candidate")


def verify_api():
    base = "https://qubits-api.puppyone.ai"
    for _ in range(30):
        try:
            flags = web.get_json(base + "/.well-known/puppyone")["capabilities"]
            if (
                flags.get("gitHosting") is True
                and flags.get("repositoryVersions") is True
                and flags.get("personalComputers") is True
                and web.get_json(base + "/ready")["status"] == "ready"
            ):
                return
        except (OSError, KeyError, ValueError):
            pass
        time.sleep(5)
    raise RuntimeError("The public Qubits API did not confirm the required capabilities")


def main():
    sha = os.environ["GITHUB_SHA"]
    image = os.environ["BACKEND_IMAGE"]
    config = json.loads(os.environ["RAILWAY_INVENTORY"])
    validate(config, sha, image)
    revision = web.resolve("staging")
    railway = Railway(config, os.environ["RAILWAY_TOKEN"], web_revision=revision)
    env = railway.query(
        "query($id:String!){environment(id:$id){name projectId}}",
        {"id": config["environment_id"]},
    )["environment"]
    if env != {"name": "qubits", "projectId": config["project_id"]}:
        raise ValueError("Only the Qubits environment can be promoted")
    images = dict.fromkeys(ROLES, image)
    # On initial takeover only, verify each source is the exact approved
    # predecessor or already running the new package (restartable rollout).
    previous = os.getenv("CUTOVER_IMAGE")
    current = {}
    for role in sorted(ROLES):
        instance = railway.query(
            "query($e:String!,$s:String!){serviceInstance(environmentId:$e,serviceId:$s){source{image}}}",
            {"e": config["environment_id"], "s": config["services"][role]["id"]},
        )["serviceInstance"]
        source = instance["source"]["image"]
        if not source or (
            source != previous
            and not re.fullmatch(re.escape(IMAGE) + "@sha256:[a-f0-9]{64}", source)
        ):
            raise ValueError(f"Unexpected Railway source for {role}")
        current[role] = source
    railway.preflight(current)
    validate(config, sha, image)
    print(f"Deploying {image} and Web {revision}", flush=True)
    deployed = railway.deploy(sha, images)
    print("Verified Railway deployments", json.dumps(deployed, sort_keys=True), flush=True)
    web.verify(web.ORIGINS["staging"], revision)
    verify_api()


if __name__ == "__main__":
    main()
