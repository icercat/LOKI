from datetime import datetime, timezone
from typing import Any
from uuid import uuid4

import jwt
from fastapi import APIRouter, WebSocket, WebSocketDisconnect

from loki.devices.manager import ConnectedDevice
from loki.gateway.auth import verify_device_token
from loki.personality import load_system_prompt

router = APIRouter(tags=["devices"])


def event(event_type: str, data: dict[str, Any], request_id: str | None = None) -> dict[str, Any]:
    return {
        "type": event_type,
        "event_id": str(uuid4()),
        "request_id": request_id,
        "timestamp": datetime.now(timezone.utc).isoformat(),
        "data": data,
    }


async def send_error(websocket: WebSocket, message: str, request_id: str | None = None) -> None:
    await websocket.send_json(event("error", {"message": message}, request_id))


@router.websocket("/ws/device")
async def device_websocket(websocket: WebSocket, token: str = "") -> None:
    settings = websocket.app.state.settings
    authorization = websocket.headers.get("authorization", "")
    header_token = authorization[7:].strip() if authorization.lower().startswith("bearer ") else ""
    credential = header_token or token
    try:
        authenticated_id = verify_device_token(credential, settings.device_token_secret)
    except jwt.PyJWTError:
        await websocket.close(code=1008, reason="Invalid device token")
        return

    await websocket.accept()
    registered = False
    try:
        hello = await websocket.receive_json()
        if hello.get("type") != "device.hello":
            await send_error(websocket, "First event must be device.hello", hello.get("request_id"))
            await websocket.close(code=1008, reason="Missing device hello")
            return

        hello_data = hello.get("data") or {}
        claimed_id = str(hello_data.get("device_id", ""))
        if claimed_id != authenticated_id:
            await send_error(websocket, "Token and device id do not match", hello.get("request_id"))
            await websocket.close(code=1008, reason="Device id mismatch")
            return

        device = ConnectedDevice(
            device_id=authenticated_id,
            platform=str(hello_data.get("platform", "unknown")),
            capabilities=dict(hello_data.get("capabilities") or {}),
            websocket=websocket,
        )
        await websocket.app.state.device_manager.register(device)
        registered = True
        await websocket.send_json(
            event(
                "device.welcome",
                {
                    "agent": "Loki",
                    "version": "0.2.0",
                    "device_id": authenticated_id,
                    "session_id": str(uuid4()),
                },
                hello.get("request_id"),
            )
        )

        while True:
            incoming = await websocket.receive_json()
            event_type = incoming.get("type")
            request_id = incoming.get("request_id")
            data = incoming.get("data") or {}

            if event_type == "ping":
                await websocket.send_json(event("pong", {}, request_id))
                continue

            if event_type == "speech.final":
                text = str(data.get("text", "")).strip()
                if not text:
                    await send_error(websocket, "speech.final requires text", request_id)
                    continue

                result = await websocket.app.state.ollama.chat(
                    system_prompt=load_system_prompt(),
                    user_message=text,
                    history=[],
                )
                response_text = str(result.get("message", {}).get("content", "")).strip()
                if not response_text:
                    await send_error(websocket, "Ollama returned an empty response", request_id)
                    continue

                await websocket.send_json(
                    event(
                        "speech.say",
                        {
                            "text": response_text,
                            "model": result.get("model", settings.fast_model),
                            "source_event_id": incoming.get("event_id"),
                        },
                        request_id,
                    )
                )
                continue

            await send_error(websocket, f"Unsupported event type: {event_type}", request_id)

    except WebSocketDisconnect:
        pass
    except ValueError:
        try:
            await send_error(websocket, "Invalid JSON event")
        except RuntimeError:
            pass
    finally:
        if registered:
            await websocket.app.state.device_manager.unregister(authenticated_id, websocket)
