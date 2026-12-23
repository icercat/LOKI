from contextlib import asynccontextmanager

import httpx
from fastapi import FastAPI
from sqlalchemy.ext.asyncio import create_async_engine

from loki.api.chat import router as chat_router
from loki.api.devices import router as devices_router
from loki.api.health import router as health_router
from loki.config import get_settings
from loki.devices.manager import DeviceManager
from loki.gateway.websocket import router as websocket_router
from loki.inference.ollama import OllamaGateway


@asynccontextmanager
async def lifespan(app: FastAPI):
    settings = get_settings()
    http_client = httpx.AsyncClient(
        base_url=settings.ollama_base_url,
        timeout=httpx.Timeout(settings.ollama_timeout_seconds),
    )
    db_engine = create_async_engine(
        settings.database_url,
        pool_pre_ping=True,
        pool_size=5,
        max_overflow=5,
    )

    app.state.settings = settings
    app.state.http_client = http_client
    app.state.ollama = OllamaGateway(http_client, settings)
    app.state.db_engine = db_engine
    app.state.device_manager = DeviceManager()

    try:
        yield
    finally:
        await http_client.aclose()
        await db_engine.dispose()


app = FastAPI(title="Loki Server", version="0.2.0", lifespan=lifespan)
app.include_router(health_router)
app.include_router(chat_router)
app.include_router(devices_router)
app.include_router(websocket_router)


@app.get("/api/v1/server", tags=["server"])
async def server_info() -> dict[str, str]:
    settings = get_settings()
    return {
        "agent": "Loki",
        "version": "0.2.0",
        "environment": settings.environment,
        "fast_model": settings.fast_model,
    }
