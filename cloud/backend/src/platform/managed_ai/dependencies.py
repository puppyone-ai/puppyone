"""FastAPI dependencies. The API composition root injects the registry factory."""

from fastapi import Depends

from src.config import settings
from src.platform.commerce.billing.gateway import PuppyPayGateway, get_billing_gateway
from src.platform.managed_ai.operator import OperatorInference
from src.platform.managed_ai.providers.factory import build_registry
from src.platform.managed_ai.providers.registry import ProviderRegistry
from src.platform.managed_ai.service import ManagedAIService


def get_provider_registry() -> ProviderRegistry:
    # Also support standalone FastAPI routers and worker-side consumers.
    return build_registry(settings)


def get_inference_service(
    gateway: PuppyPayGateway = Depends(get_billing_gateway),
    providers: ProviderRegistry = Depends(get_provider_registry),
) -> ManagedAIService | OperatorInference:
    if settings.OPERATOR_AI_MODEL:
        return OperatorInference(
            settings.OPERATOR_AI_MODEL, providers.resolve(*settings.operator_profile().route)
        )
    return ManagedAIService(gateway, providers=providers)
