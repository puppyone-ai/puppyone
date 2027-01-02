"""Short-lived coturn REST credentials."""

from __future__ import annotations

import base64
import hashlib
import hmac
import time

from src.config import settings


def mint_turn_credentials(
    user_id: str,
    secret: str,
    *,
    ttl_seconds: int | None = None,
    clock=time.time,
) -> tuple[str, str]:
    """Mint RFC 5389 / coturn REST ephemeral TURN `(username, credential)` via HMAC-SHA1."""
    ttl = ttl_seconds if ttl_seconds is not None else settings.CLOUD_SCREEN_TURN_TTL_SECONDS
    expiry = int(clock()) + max(60, int(ttl))
    safe_user = (
        "".join(ch for ch in (user_id or "viewer") if ch.isalnum() or ch in "-_")[:64] or "viewer"
    )
    username = f"{expiry}:{safe_user}"
    digest = hmac.new(secret.encode("utf-8"), username.encode("utf-8"), hashlib.sha1).digest()
    credential = base64.b64encode(digest).decode("ascii")
    return username, credential
