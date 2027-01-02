"""Installation policy only. Project grants and repository write policies still apply."""

from dataclasses import dataclass

from src.config import Settings


@dataclass(frozen=True, slots=True)
class RepositoryServices:
    versions: bool
    hosting: bool

    @classmethod
    def from_settings(cls, config: Settings):
        return cls(
            versions=config.VERSION_ENGINE_ENABLED,
            hosting=config.VERSION_ENGINE_ENABLED and config.GIT_HOSTING_ENABLED,
        )

    def capabilities(self) -> dict[str, bool]:
        return {"repositoryVersions": self.versions, "gitHosting": self.hosting}
