"""Guard issuance independently of protocol routes. Revocation stays available."""

from fastapi import HTTPException

from src.config import settings

from .service import RepositoryServices


def require_git_hosting() -> None:
    if not RepositoryServices.from_settings(settings).hosting:
        raise HTTPException(status_code=404, detail="Git hosting is disabled")
