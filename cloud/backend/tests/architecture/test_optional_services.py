"""The same API image can serve devices, version storage and public Git independently."""

from types import SimpleNamespace
from unittest.mock import Mock

import httpx
import pytest
from fastapi import HTTPException
from pydantic import ValidationError

from src.composition.deployment import describe_deployment
from src.config import Settings, settings
from src.file_operations.engine_dependencies import get_version_engine_container
from src.platform.access.composition import build_git_transport
from src.platform.devices.hosts.router import get_host_service
from src.platform.identity.auth.dependencies import get_current_user

CREDENTIAL = "/api/v1/projects/{project_id}/git-credentials"
CONTEXT = "/api/v1/projects/{project_id}/repository-context"
PUBLISH = "/api/v1/hosts/devices/{device_id}/publish"
WORKBENCH = "/api/v1/projects/{project_id}/workbench"


def configured_app(monkeypatch, *, hosting, versions, compute):
    from src.main import create_app

    monkeypatch.setattr(settings, "HOST_DEVICES_ENABLED", True)
    monkeypatch.setattr(settings, "VERSION_ENGINE_ENABLED", versions)
    monkeypatch.setattr(settings, "GIT_HOSTING_ENABLED", hosting)
    monkeypatch.setattr(settings, "CLOUD_COMPUTE_ENABLED", compute)
    app = create_app()
    paths = {route.path for route in app.routes}
    capabilities = describe_deployment(settings)["capabilities"]
    assert capabilities["personalComputers"] is True
    assert capabilities["repositoryVersions"] is versions
    assert capabilities["gitHosting"] is hosting
    assert capabilities["cloudComputers"] is compute
    assert "/api/v1/hosts" in paths and "/api/v1/host-directory" in paths
    assert (PUBLISH in paths) is versions
    assert (CONTEXT in paths) is versions
    assert (CREDENTIAL in paths) is hosting
    assert (CREDENTIAL + "/{credential_id}" in paths) is versions
    assert any(path.startswith("/git/") for path in paths) is hosting
    assert (WORKBENCH in paths) is compute
    return app


def test_public_git_can_be_unmounted_without_disabling_workspace_transport(monkeypatch):
    configured_app(monkeypatch, hosting=False, versions=True, compute=True)
    manager = Mock()
    transport = build_git_transport(SimpleNamespace(repo_manager=manager))
    manager.get_native_ref_metadata.side_effect = PermissionError("grant required")
    with pytest.raises(PermissionError, match="grant required"):
        transport.describe("project", "grant")
    manager.get_native_ref_metadata.assert_called_once_with("project", "grant")
    # Rebuilding in the same interpreter must not mutate shared routers.
    configured_app(monkeypatch, hosting=True, versions=True, compute=True)


async def test_personal_directory_needs_no_repository_or_compute(monkeypatch):
    app = configured_app(monkeypatch, hosting=False, versions=False, compute=False)
    with pytest.raises(RuntimeError, match="storage is disabled"):
        app.state.runtime.build_version_engine()
    with pytest.raises(HTTPException) as error:
        get_version_engine_container(SimpleNamespace(app=app))
    assert error.value.status_code == 503
    catalog = Mock(return_value=[{"id": "mac", "name": "First computer"}])
    app.dependency_overrides[get_current_user] = lambda: SimpleNamespace(user_id="owner")
    app.dependency_overrides[get_host_service] = lambda: SimpleNamespace(catalog=catalog)
    async with httpx.AsyncClient(
        transport=httpx.ASGITransport(app=app), base_url="http://test"
    ) as client:
        response = await client.get("/api/v1/host-directory")
    assert response.status_code == 200
    assert response.json()["hosts"][0]["id"] == "device:mac"
    assert response.headers["cache-control"] == "no-store"
    catalog.assert_called_once_with("owner")
    assert not hasattr(app.state, "version_engine")


@pytest.mark.parametrize("role", ["api", "device_gateway"])
def test_device_only_processes(role):
    Settings(
        _env_file=None,
        SERVICE_ROLE=role,
        VERSION_ENGINE_ENABLED=False,
        GIT_HOSTING_ENABLED=False,
        CLOUD_COMPUTE_ENABLED=False,
    )


@pytest.mark.parametrize(
    "options, reason",
    [
        ({"GIT_HOSTING_ENABLED": True}, "require VERSION_ENGINE_ENABLED"),
        ({"CLOUD_COMPUTE_ENABLED": True}, "require VERSION_ENGINE_ENABLED"),
        ({"SERVICE_ROLE": "upload_worker"}, "API and device gateway"),
    ],
)
def test_invalid_installation_fails_before_serving_requests(options, reason):
    base = dict(
        VERSION_ENGINE_ENABLED=False, GIT_HOSTING_ENABLED=False, CLOUD_COMPUTE_ENABLED=False
    )
    with pytest.raises(ValidationError, match=reason):
        Settings(_env_file=None, **(base | options))
