"""
Profile Module

Manages user Profile information and Onboarding flow
"""

from src.platform.identity.profile.models import Profile
from src.platform.identity.profile.service import ProfileService

__all__ = ["Profile", "ProfileService"]



