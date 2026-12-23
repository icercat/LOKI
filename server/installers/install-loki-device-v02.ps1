#requires -Version 5.1
<#
.SYNOPSIS
  Adds the Loki v0.2 WebSocket device gateway and fake Edge client.

.EXAMPLE
  .\install-loki-device-v02.ps1 -LokiRoot F:\Loki
#>

[CmdletBinding()]
param(
    [ValidateNotNullOrEmpty()]
    [string]$LokiRoot = "F:\Loki"
)

$ErrorActionPreference = "Stop"
$serverRoot = Join-Path $LokiRoot "server"
$timestamp = Get-Date -Format "yyyyMMdd-HHmmss"
$backupRoot = Join-Path $LokiRoot "backups\device-v02-$timestamp"

if (-not (Test-Path (Join-Path $serverRoot "src\loki\main.py"))) {
    throw "Loki Server v0.1 was not found at $serverRoot."
}
if (-not (Test-Path (Join-Path $serverRoot ".env"))) {
    throw "Missing $serverRoot\.env."
}
if (-not (Get-Command uv -ErrorAction SilentlyContinue)) {
    throw "uv is not available in PATH."
}

$files = [ordered]@{}

$files["src\loki\gateway\auth.py"] = @'
from datetime import datetime, timedelta, timezone
from typing import Any

import jwt


JWT_ALGORITHM = "HS256"
JWT_ISSUER = "loki-server"
JWT_AUDIENCE = "loki-edge"


def create_device_token(device_id: str, secret: str, days: int = 365) -> str:
    now = datetime.now(timezone.utc)
    payload: dict[str, Any] = {
        "sub": device_id,
        "iss": JWT_ISSUER,
        "aud": JWT_AUDIENCE,
        "iat": now,
        "exp": now + timedelta(days=days),
        "type": "device",
    }
    return jwt.encode(payload, secret, algorithm=JWT_ALGORITHM)


def verify_device_token(token: str, secret: str) -> str:
    payload = jwt.decode(
        token,
        secret,
        algorithms=[JWT_ALGORITHM],
        issuer=JWT_ISSUER,
        audience=JWT_AUDIENCE,
        options={"require": ["sub", "iss", "aud", "exp", "type"]},
    )
    if payload.get("type") != "device":
        raise jwt.InvalidTokenError("Incorrect token type")
    device_id = str(payload["sub"]).strip()
    if not device_id:
        raise jwt.InvalidTokenError("Missing device id")
    return device_id
'@

$files["src\loki\devices\manager.py"] = @'
import asyncio
from dataclasses import dataclass, field
from datetime import datetime, timezone
from typing import Any

from fastapi import WebSocket


@dataclass(slots=True)
class ConnectedDevice:
    device_id: str
    platform: str
    capabilities: dict[str, Any]
    websocket: WebSocket
    connected_at: datetime = field(default_factory=lambda: datetime.now(timezone.utc))


class DeviceManager:
    def __init__(self) -> None:
        self._devices: dict[str, ConnectedDevice] = {}
        self._lock = asyncio.Lock()

    async def register(self, device: ConnectedDevice) -> None:
        async with self._lock:
            previous = self._devices.get(device.device_id)
            self._devices[device.device_id] = device
        if previous and previous.websocket is not device.websocket:
            try:
                await previous.websocket.close(code=4001, reason="Device reconnected")
            except RuntimeError:
                pass

    async def unregister(self, device_id: str, websocket: WebSocket) -> None:
        async with self._lock:
            current = self._devices.get(device_id)
            if current and current.websocket is websocket:
                self._devices.pop(device_id, None)

    async def snapshot(self) -> list[dict[str, Any]]:
        async with self._lock:
            devices = list(self._devices.values())
        return [
            {
                "device_id": item.device_id,
                "platform": item.platform,
                "capabilities": item.capabilities,
                "connected_at": item.connected_at.isoformat(),
            }
            for item in devices
        ]
'@

$files["src\loki\gateway\websocket.py"] = @'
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
    try:
        authenticated_id = verify_device_token(token, settings.device_token_secret)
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
'@

$files["src\loki\api\devices.py"] = @'
from typing import Any

from fastapi import APIRouter, Request

router = APIRouter(prefix="/api/v1", tags=["devices"])


@router.get("/devices")
async def devices(request: Request) -> dict[str, Any]:
    items = await request.app.state.device_manager.snapshot()
    return {"count": len(items), "devices": items}
'@

$files["src\loki\main.py"] = @'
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
'@

$files["tests\fake_device.py"] = @'
import asyncio
import json
import sys
from pathlib import Path
from urllib.parse import quote
from uuid import uuid4

import websockets

SERVER_ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SERVER_ROOT / "src"))

from loki.config import get_settings
from loki.gateway.auth import create_device_token


DEVICE_ID = "frostey-pc-test"


def make_event(event_type: str, data: dict) -> dict:
    return {
        "type": event_type,
        "event_id": str(uuid4()),
        "request_id": str(uuid4()),
        "data": data,
    }


async def main() -> None:
    settings = get_settings()
    token = create_device_token(DEVICE_ID, settings.device_token_secret)
    uri = f"ws://127.0.0.1:{settings.port}/ws/device?token={quote(token)}"

    print(f"Connecting fake device: {DEVICE_ID}")
    async with websockets.connect(uri, open_timeout=10) as websocket:
        hello = make_event(
            "device.hello",
            {
                "device_id": DEVICE_ID,
                "platform": "windows-test",
                "capabilities": {
                    "stt": True,
                    "tts": True,
                    "screen.capture": False,
                },
            },
        )
        await websocket.send(json.dumps(hello))
        welcome = json.loads(await websocket.recv())
        print(json.dumps(welcome, ensure_ascii=False, indent=2))
        if welcome.get("type") != "device.welcome":
            raise RuntimeError("Expected device.welcome")

        ping = make_event("ping", {})
        await websocket.send(json.dumps(ping))
        pong = json.loads(await websocket.recv())
        print(json.dumps(pong, ensure_ascii=False, indent=2))
        if pong.get("type") != "pong":
            raise RuntimeError("Expected pong")

        speech = make_event(
            "speech.final",
            {"speaker": "frostey", "text": "Reply with exactly: Loki Edge v0.2 OK"},
        )
        await websocket.send(json.dumps(speech))
        reply = json.loads(await websocket.recv())
        print(json.dumps(reply, ensure_ascii=False, indent=2))
        if reply.get("type") != "speech.say":
            raise RuntimeError("Expected speech.say")

        print("Fake Edge test completed successfully.")


if __name__ == "__main__":
    asyncio.run(main())
'@

$files["test-device.ps1"] = @'
$ErrorActionPreference = "Stop"
$env:PYTHONUTF8 = "1"
Set-Location $PSScriptRoot
uv run python tests\fake_device.py
if ($LASTEXITCODE -ne 0) { throw "Fake Edge test failed." }
'@

Write-Host "Installing Loki Device Gateway v0.2 into $serverRoot" -ForegroundColor Cyan
foreach ($relativePath in $files.Keys) {
    $destination = Join-Path $serverRoot $relativePath
    New-Item -ItemType Directory -Force -Path (Split-Path $destination -Parent) | Out-Null
    if (Test-Path $destination) {
        $backup = Join-Path $backupRoot $relativePath
        New-Item -ItemType Directory -Force -Path (Split-Path $backup -Parent) | Out-Null
        Copy-Item $destination $backup -Force
    }
    $files[$relativePath] | Set-Content -Path $destination -Encoding UTF8
    Write-Host "  wrote $relativePath"
}

Push-Location $serverRoot
try {
    Write-Host "`nSynchronizing dependencies..." -ForegroundColor Cyan
    & uv sync
    if ($LASTEXITCODE -ne 0) { throw "uv sync failed." }

    Write-Host "Checking Loki v0.2 imports..." -ForegroundColor Cyan
    & uv run python -c "import sys; sys.path.insert(0, 'src'); from loki.main import app; print(app.title, app.version)"
    if ($LASTEXITCODE -ne 0) { throw "Loki v0.2 import test failed." }
} finally {
    Pop-Location
}

Write-Host "`nLoki Device Gateway v0.2 installed." -ForegroundColor Green
Write-Host "Restart Loki Server, then run:"
Write-Host "  & '$serverRoot\test-device.ps1'" -ForegroundColor Yellow
if (Test-Path $backupRoot) {
    Write-Host "Previous files backed up to: $backupRoot"
}
