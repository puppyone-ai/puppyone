"""Composed ``SERVICE_ROLE=device_gateway`` app hosting both user hosts and Cloud Computer tunnels.

Lives in ``src.composition`` so ``src.platform.devices.hosts`` and ``src.platform.compute.sandbox``
remain strictly decoupled sibling layers:
- User host routes (`/api/v1/hosts/*`) and DB tables stay untouched inside `platform/devices/hosts/`.
- Cloud Computer reverse-tunnel routes (`/api/v1/computers/tunnel/*`,
  `/internal/computers/tunnel/*`) stay inside `platform/compute/sandbox/transport/`.
- Both run inside the single-worker `device_gateway` process so outbound sockets
  have one owner and share the same private-network forwarding architecture.
"""

from __future__ import annotations

import asyncio
from contextlib import asynccontextmanager, suppress

from fastapi import FastAPI

from src.composition.runtime import build_runtime
from src.config import settings
from src.platform.compute.sandbox.transport.tunnel_gateway import get_computer_tunnel_gateway
from src.platform.compute.sandbox.transport.tunnel_routing import listen_for_computer_revocations
from src.platform.devices.connection import gateway_service as hosts_gateway_service
from src.platform.devices.connection.routing import listen_for_revocations
from src.platform.project.write_lease import install_storage_write_admission
from src.platform.repository.policy import load_repository_policy

runtime = build_runtime(settings)
if runtime.repository.versions:
    install_storage_write_admission()
    load_repository_policy()


@asynccontextmanager
async def lifespan(_app: FastAPI):
    listeners = [asyncio.create_task(listen_for_revocations(hosts_gateway_service.gateway()))]
    if runtime.compute:
        listeners.append(
            asyncio.create_task(listen_for_computer_revocations(get_computer_tunnel_gateway()))
        )
    try:
        yield
    finally:
        if runtime.compute:
            await get_computer_tunnel_gateway().close_all(code=1012)
        for task in listeners:
            task.cancel()
            with suppress(asyncio.CancelledError):
                await task


app = FastAPI(
    title="PuppyOne device & computer tunnel gateway",
    docs_url=None,
    redoc_url=None,
    openapi_url=None,
    lifespan=lifespan,
)

# Mount untouched hosts routes + dedicated Cloud Computer reverse-tunnel routes.
for route in hosts_gateway_service.app.routes:
    app.router.routes.append(route)
if runtime.compute:
    from src.composition.computer_tunnel_router import gateway_router as computer_tunnel_router

    app.include_router(computer_tunnel_router)
