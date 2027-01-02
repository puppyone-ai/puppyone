"""No Railway mutation is allowed for another branch, scope or database tree."""

import importlib.util
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[3] / "scripts" / "release_qubits.py"
spec = importlib.util.spec_from_file_location("qubits_release", SCRIPT)
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)


def test_staging_admission(monkeypatch):
    sha = "9" * 40
    image = release.IMAGE + "@sha256:" + "a" * 64
    config = {"services": {r: {"id": r} for r in release.ROLES | {"frontend"}}}
    monkeypatch.setenv("GITHUB_REPOSITORY", "puppyone-ai/puppyone")
    monkeypatch.setenv("GITHUB_REF", "refs/heads/qubits")
    monkeypatch.setenv("GITHUB_EVENT_NAME", "push")
    monkeypatch.setenv("VERIFIED_SUPABASE_TREE", "expected")
    monkeypatch.setattr(release.subprocess, "check_output", lambda *a, **kw: "expected")
    monkeypatch.setattr(release.web, "github", lambda path: {"sha": sha})
    release.validate(config, sha, image)
    with pytest.raises(ValueError, match="digest"):
        release.validate(config, sha, release.IMAGE + ":latest")
    with pytest.raises(RuntimeError, match="Superseded"):
        release.validate(config, "a" * 40, image)
    for key, value in [
        ("GITHUB_REF", "refs/heads/main"),
        ("GITHUB_EVENT_NAME", "pull_request"),
        ("GITHUB_REPOSITORY", "example/fork"),
        ("VERIFIED_SUPABASE_TREE", "different"),
    ]:
        with monkeypatch.context() as patch:
            patch.setenv(key, value)
            with pytest.raises(ValueError):
                release.validate(config, sha, image)
    config["services"]["api"]["id"] = "frontend"
    with pytest.raises(ValueError, match="duplicated"):
        release.validate(config, sha, image)


@pytest.mark.parametrize(
    "fault", ["none", "wrong_api", "wrong_web", "git", "fallback", "devices", "ready", "mcp"]
)
def test_qubits_live_verification(monkeypatch, fault):
    api = "https://qubits-api.puppyone.ai"
    origin = "https://qubits-try.puppyone.ai"
    responses = {
        api + "/.well-known/puppyone": {
            "apiBase": "unexpected" if fault == "wrong_api" else api + "/api/v1",
            "webOrigin": "unexpected" if fault == "wrong_web" else origin,
            "capabilities": {
                "gitHosting": fault != "git",
                "repositoryVersions": True,
                "personalComputers": True,
            },
        },
        origin + "/api/deployment": {
            "source": "fallback" if fault == "fallback" else "published",
            "capabilities": {"personalComputers": fault != "devices"},
        },
        api + "/ready": {"status": "starting" if fault == "ready" else "ready"},
        "https://mcp-qubits.up.railway.app/healthz": {
            "status": "starting" if fault == "mcp" else "healthy"
        },
    }
    monkeypatch.setattr(release.web, "get_json", responses.__getitem__)
    monkeypatch.setattr(release.time, "sleep", lambda _: None)
    if fault == "none":
        release.verify_public_services()
    else:
        with pytest.raises(RuntimeError, match="failed verification"):
            release.verify_public_services()
