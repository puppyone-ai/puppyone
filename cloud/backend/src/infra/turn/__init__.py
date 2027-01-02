"""Configured TURN transports. Only the caller decides whether STUN is allowed."""

import json
import time

import httpx

from src.config import settings

from .cloudflare import clear_cloudflare_turn_cache, fetch_cloudflare_ice_servers
from .coturn import mint_turn_credentials

__all__ = [
    "build_ice_servers",
    "clear_cloudflare_turn_cache",
    "fetch_cloudflare_ice_servers",
    "mint_turn_credentials",
    "resolve_ice_servers",
]


def _parse_csv(raw: str) -> list[str]:
    return [item.strip() for item in (raw or "").split(",") if item.strip()]


def _parse_json_map(raw: str) -> dict:
    if not (raw or "").strip():
        return {}
    try:
        parsed = json.loads(raw)
    except json.JSONDecodeError:
        return {}
    return parsed if isinstance(parsed, dict) else {}


def _regional_turn_urls(region: str | None) -> list[str]:
    regional = _parse_json_map(settings.CLOUD_SCREEN_TURN_REGIONAL_URLS)
    if region:
        entry = regional.get(region.lower())
        if isinstance(entry, str) and entry.strip():
            return _parse_csv(entry)
        if isinstance(entry, list):
            urls = [str(u).strip() for u in entry if str(u).strip()]
            if urls:
                return urls
    return _parse_csv(settings.CLOUD_SCREEN_TURN_URLS)


def build_ice_servers(
    *,
    user_id: str,
    region: str | None = None,
    clock=time.time,
) -> list[dict]:
    """Build WebRTC `iceServers` entries with STUN + optional regional ephemeral TURN."""
    servers: list[dict] = []
    stun_urls = _parse_csv(settings.CLOUD_SCREEN_STUN_URLS)
    if stun_urls:
        servers.append({"urls": stun_urls})

    turn_urls = _regional_turn_urls(region)
    secret = (settings.CLOUD_SCREEN_TURN_SECRET or "").strip()
    if turn_urls and secret:
        username, credential = mint_turn_credentials(user_id, secret, clock=clock)
        servers.append(
            {
                "urls": turn_urls,
                "username": username,
                "credential": credential,
            }
        )
    elif turn_urls:
        servers.append({"urls": turn_urls})

    return servers


async def resolve_ice_servers(
    *,
    user_id: str,
    region: str | None = None,
    clock=time.time,
    http_client: httpx.AsyncClient | None = None,
) -> list[dict]:
    """Resolve active ICE servers: Cloudflare Realtime TURN (if configured) else STUN/coturn."""
    cf_key = (settings.CLOUD_SCREEN_CF_TURN_KEY_ID or "").strip()
    cf_token = (settings.CLOUD_SCREEN_CF_TURN_API_TOKEN or "").strip()
    if cf_key and cf_token:
        cf_servers = await fetch_cloudflare_ice_servers(
            cf_key,
            cf_token,
            clock=clock,
            http_client=http_client,
        )
        if cf_servers:
            # Append any configured self-hosted TURN fallback servers after Cloudflare.
            static_turn = _regional_turn_urls(region)
            if static_turn:
                secret = (settings.CLOUD_SCREEN_TURN_SECRET or "").strip()
                if secret:
                    username, credential = mint_turn_credentials(user_id, secret, clock=clock)
                    cf_servers.append(
                        {"urls": static_turn, "username": username, "credential": credential}
                    )
                else:
                    cf_servers.append({"urls": static_turn})
            return cf_servers
    return build_ice_servers(user_id=user_id, region=region, clock=clock)
