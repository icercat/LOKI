from typing import Any

from fastapi import APIRouter, Request
from sqlalchemy import text

router = APIRouter(tags=["health"])


@router.get("/health")
async def health(request: Request) -> dict[str, Any]:
    checks: dict[str, Any] = {}

    try:
        ollama = await request.app.state.ollama.health()
        expected_model = request.app.state.settings.fast_model
        checks["ollama"] = {
            "status": "ok" if expected_model in ollama["models"] else "degraded",
            "model": expected_model,
            "model_available": expected_model in ollama["models"],
        }
    except Exception as error:
        checks["ollama"] = {"status": "error", "error": type(error).__name__}

    try:
        async with request.app.state.db_engine.connect() as connection:
            await connection.execute(text("SELECT 1"))
        checks["postgresql"] = {"status": "ok"}
    except Exception as error:
        checks["postgresql"] = {"status": "error", "error": type(error).__name__}

    healthy = all(check.get("status") == "ok" for check in checks.values())
    return {
        "status": "ok" if healthy else "degraded",
        "agent": "Loki",
        "version": "0.1.0",
        "checks": checks,
    }
