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
