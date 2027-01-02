"""Build the allowed model routes without selecting a payer for a request."""

import os

from src.config import Settings
from src.platform.managed_ai.providers.openai_compatible import OpenAICompatibleProvider
from src.platform.managed_ai.providers.openrouter import OPENROUTER, OpenRouterProvider
from src.platform.managed_ai.providers.registry import ProviderRegistry


def build_registry(config: Settings) -> ProviderRegistry:
    if config.OPERATOR_AI_MODEL:
        profile = config.operator_profile()
        return ProviderRegistry(
            {profile.route: OpenAICompatibleProvider(profile, key=config.OPERATOR_AI_KEY)}
        )
    # OpenRouter stays registered: held reservations recover against their locked route.
    providers = {
        OPENROUTER.route: OpenRouterProvider(
            key=config.MANAGED_AI_OPENROUTER_KEY or os.environ.get("OPENROUTER_API_KEY", "")
        ),
    }
    for profile in config.MANAGED_AI_PROVIDERS:
        providers[profile.route] = OpenAICompatibleProvider(
            profile, key=os.environ.get(profile.api_key_env, "")
        )
    return ProviderRegistry(providers)
