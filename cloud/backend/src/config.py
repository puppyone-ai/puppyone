"""One environment reader, with settings and validators owned by their modules."""

import os

from pydantic import model_validator
from pydantic_settings import BaseSettings, SettingsConfigDict

from src.configuration.access import AccessSettings
from src.configuration.billing import BillingSettings
from src.configuration.chat import CHAT_APP_ROLES as CHAT_APP_ROLES
from src.configuration.chat import ChatSettings
from src.configuration.compute import WORKSPACE_ROLES as WORKSPACE_ROLES
from src.configuration.compute import ComputeSettings
from src.configuration.connectors import ConnectorsSettings
from src.configuration.devices import DevicesSettings
from src.configuration.inference import InferenceSettings
from src.configuration.jobs import JobsSettings
from src.configuration.repository import RepositorySettings
from src.configuration.runtime import RuntimeSettings
from src.configuration.screen import ScreenSettings
from src.configuration.storage import StorageSettings


# Base models own domain fields and validation. Runtime fields are collected
# first by Pydantic so dependent defaults can observe the deployment environment.
class Settings(
    JobsSettings,
    ConnectorsSettings,
    ChatSettings,
    RepositorySettings,
    AccessSettings,
    ComputeSettings,
    StorageSettings,
    DevicesSettings,
    ScreenSettings,
    BillingSettings,
    InferenceSettings,
    RuntimeSettings,
    BaseSettings,
):
    """Read flat environment variables exactly once, preserving existing launchers."""

    model_config = SettingsConfigDict(
        # Pydantic reads dotenv values separately from load_dotenv in main.
        env_file=None if os.environ.get("PYTHON_DOTENV_DISABLED") == "1" else ".env",
        case_sensitive=True, extra="ignore", env_file_encoding="utf-8",
    )

    @model_validator(mode="after")
    def validate_repository_services(self):
        if not self.VERSION_ENGINE_ENABLED:
            if self.GIT_HOSTING_ENABLED or self.CLOUD_COMPUTE_ENABLED:
                raise ValueError("Git hosting and cloud compute require VERSION_ENGINE_ENABLED")
            if self.SERVICE_ROLE not in {"api", "device_gateway"}:
                raise ValueError("Device-only installations support API and device gateway roles")
        return self

    @classmethod
    def settings_customise_sources(
        cls,
        settings_cls,
        init_settings,
        env_settings,
        dotenv_settings,
        file_secret_settings,
    ):
        # Explicit constructor/launch settings win; .env supplies local defaults.
        return (
            init_settings,
            env_settings,
            dotenv_settings,
            file_secret_settings,
        )


settings = Settings()
