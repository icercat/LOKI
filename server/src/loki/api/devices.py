from typing import Any

from fastapi import APIRouter, Request

router = APIRouter(prefix="/api/v1", tags=["devices"])


@router.get("/devices")
async def devices(request: Request) -> dict[str, Any]:
    items = await request.app.state.device_manager.snapshot()
    return {"count": len(items), "devices": items}
