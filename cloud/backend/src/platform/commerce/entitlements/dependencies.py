from src.platform.commerce.entitlements.service import EntitlementService


def get_entitlement_service() -> EntitlementService:
    return EntitlementService()
