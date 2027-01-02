"""Screen region and ordered relay policy, independent of the TURN API clients."""

import json

from src.config import settings
from src.infra.turn import resolve_ice_servers

from .relay import turn_servers

# Sensible Asia/US/EU fallback map used when CLOUD_SCREEN_REGION_MAP is unset.
_DEFAULT_COUNTRY_TO_SCREEN_REGION: dict[str, str] = {
    "CN": "hkg",
    "HK": "hkg",
    "MO": "hkg",
    "TW": "hkg",
    "JP": "nrt",
    "KR": "nrt",
    "SG": "sin",
    "MY": "sin",
    "ID": "sin",
    "TH": "sin",
    "VN": "sin",
    "AU": "syd",
    "NZ": "syd",
    "IN": "bom",
    "US": "sjc",
    "CA": "sjc",
    "GB": "lhr",
    "DE": "fra",
    "FR": "cdg",
    "NL": "ams",
}


def _parse_json_map(raw: str) -> dict:
    if not (raw or "").strip():
        return {}
    try:
        parsed = json.loads(raw)
    except json.JSONDecodeError:
        return {}
    return parsed if isinstance(parsed, dict) else {}


def choose_screen_region(
    *,
    country_code: str | None = None,
    preferred_region: str | None = None,
) -> str:
    """Pick the nearest relay region for a new sandbox or regional TURN relay."""
    if preferred_region and preferred_region.strip():
        return preferred_region.strip().lower()
    if country_code and country_code.strip():
        code = country_code.strip().upper()
        custom = _parse_json_map(settings.CLOUD_SCREEN_REGION_MAP)
        mapped = custom.get(code) or custom.get(code.lower())
        if isinstance(mapped, str) and mapped.strip():
            return mapped.strip().lower()
        if code in _DEFAULT_COUNTRY_TO_SCREEN_REGION:
            return _DEFAULT_COUNTRY_TO_SCREEN_REGION[code]
    return (settings.CLOUD_SCREEN_DEFAULT_REGION or "sin").strip().lower()


def resolve_region(
    row: dict,
    *,
    client_country: str | None = None,
    client_region: str | None = None,
) -> str:
    """Resolve the active screen region: running machine region wins over client hint."""
    binding = row.get("binding") or {}
    resource = row.get("resource") or {}
    for candidate in (binding.get("region"), resource.get("region")):
        if isinstance(candidate, str) and candidate.strip():
            return candidate.strip().lower()
    return choose_screen_region(country_code=client_country, preferred_region=client_region)


async def resolve_screen_relays(*, user_id: str, region: str | None = None) -> list[dict]:
    """The personal and project gateways use the same relay-only media policy."""
    servers = await resolve_ice_servers(user_id=user_id, region=region)
    return turn_servers(servers)
