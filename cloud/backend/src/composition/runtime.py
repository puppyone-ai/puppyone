"""Process-scoped dependency factories. Never select a host or a tenant here."""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import TYPE_CHECKING

from src.config import Settings
from src.platform.repository.hosting.service import RepositoryServices

if TYPE_CHECKING:
    from fastapi import FastAPI


@dataclass(frozen=True, slots=True)
class Runtime:
    repository: RepositoryServices
    compute: bool
    probe_storage: bool
    _config: Settings = field(repr=False)

    def build_version_engine(self):
        if not self.repository.versions:
            raise RuntimeError("Version storage is disabled")
        from src.version_engine.bootstrap.container import build_version_engine_container

        return build_version_engine_container(probe=self.probe_storage)

    def install_api_dependencies(self, app: FastAPI) -> None:
        from src.platform.managed_ai.dependencies import get_provider_registry
        from src.platform.managed_ai.providers.factory import build_registry

        # Lazily construct per-request clients, including recovery routes for
        # existing reservations. Never contact vendors during application startup.
        def configured_registry():
            return build_registry(self._config)

        app.dependency_overrides[get_provider_registry] = configured_registry


def build_runtime(config: Settings) -> Runtime:
    return Runtime(
        _config=config,
        repository=RepositoryServices.from_settings(config),
        compute=config.CLOUD_COMPUTE_ENABLED,
        probe_storage=config.APP_ENV not in {"test", "development"},
    )
