"""
Profile Dependency Injection

Provides FastAPI dependency injection functions
"""

from functools import lru_cache

from src.platform.identity.auth.dependencies import get_initialization_service
from src.platform.identity.profile.repository import ProfileRepositorySupabase
from src.platform.identity.profile.service import ProfileService
from src.platform.project.dependencies import build_project_service


@lru_cache
def get_profile_repository() -> ProfileRepositorySupabase:
    return ProfileRepositorySupabase()


def get_profile_service() -> ProfileService:
    return ProfileService(
        profile_repository=get_profile_repository(),
        initialization_service=get_initialization_service(),
        project_service=build_project_service(),
    )
