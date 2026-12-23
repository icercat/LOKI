#requires -Version 5.1
<#
.SYNOPSIS
  Installs the first real Windows Loki Edge runtime.

.EXAMPLE
  .\install-loki-edge-v01.ps1 -LokiRoot F:\Loki -DeviceId frostey-pc
#>

[CmdletBinding()]
param(
    [ValidateNotNullOrEmpty()]
    [string]$LokiRoot = "F:\Loki",

    [ValidatePattern("^[a-zA-Z0-9._-]+$")]
    [string]$DeviceId = "frostey-pc"
)

$ErrorActionPreference = "Stop"
$serverRoot = Join-Path $LokiRoot "server"
$edgeRoot = Join-Path $LokiRoot "edge"
$timestamp = Get-Date -Format "yyyyMMdd-HHmmss"
$backupRoot = Join-Path $LokiRoot "backups\edge-v01-$timestamp"

if (-not (Test-Path (Join-Path $serverRoot "src\loki\gateway\auth.py"))) {
    throw "Loki Device Gateway v0.2 was not found. Install it first."
}
if (-not (Test-Path (Join-Path $serverRoot ".env"))) {
    throw "Missing Loki Server .env file."
}
if (-not (Get-Command uv -ErrorAction SilentlyContinue)) {
    throw "uv is not available in PATH."
}

New-Item -ItemType Directory -Force -Path $edgeRoot | Out-Null

$serverGateway = Join-Path $serverRoot "src\loki\gateway\websocket.py"
if (Test-Path $serverGateway) {
    $gatewayBackup = Join-Path $backupRoot "server\src\loki\gateway\websocket.py"
    New-Item -ItemType Directory -Force -Path (Split-Path $gatewayBackup -Parent) | Out-Null
    Copy-Item $serverGateway $gatewayBackup -Force

    $gatewayText = Get-Content $serverGateway -Raw
    $oldAuth = @'
    settings = websocket.app.state.settings
    try:
        authenticated_id = verify_device_token(token, settings.device_token_secret)
'@
    $newAuth = @'
    settings = websocket.app.state.settings
    authorization = websocket.headers.get("authorization", "")
    header_token = authorization[7:].strip() if authorization.lower().startswith("bearer ") else ""
    credential = header_token or token
    try:
        authenticated_id = verify_device_token(credential, settings.device_token_secret)
'@
    if ($gatewayText.Contains($oldAuth)) {
        $gatewayText = $gatewayText.Replace($oldAuth, $newAuth)
        $gatewayText | Set-Content $serverGateway -Encoding UTF8
        Write-Host "Updated Server gateway to accept Authorization headers."
    } elseif (-not $gatewayText.Contains('authorization = websocket.headers.get')) {
        throw "Could not safely update websocket authentication. Restore from $gatewayBackup if needed."
    }
}

$files = [ordered]@{}

$files["edge.py"] = @'
import asyncio
import json
import os
import platform
import sys
from contextlib import suppress
from datetime import datetime, timezone
from pathlib import Path
from typing import Any
from uuid import uuid4

import websockets
from dotenv import load_dotenv


ROOT = Path(__file__).resolve().parent
load_dotenv(ROOT / ".env")

SERVER_WS = os.getenv("LOKI_SERVER_WS", "ws://127.0.0.1:8765/ws/device")
DEVICE_ID = os.getenv("LOKI_DEVICE_ID", "frostey-pc")
DEVICE_TOKEN = os.getenv("LOKI_DEVICE_TOKEN", "")
ENABLE_TTS = os.getenv("LOKI_ENABLE_TTS", "true").lower() in {"1", "true", "yes", "on"}
HEARTBEAT_SECONDS = 15


def configure_console() -> None:
    with suppress(Exception):
        sys.stdout.reconfigure(encoding="utf-8")
    with suppress(Exception):
        sys.stderr.reconfigure(encoding="utf-8")


def make_event(event_type: str, data: dict[str, Any]) -> dict[str, Any]:
    return {
        "type": event_type,
        "event_id": str(uuid4()),
        "request_id": str(uuid4()),
        "timestamp": datetime.now(timezone.utc).isoformat(),
        "data": data,
    }


def speak_windows(text: str) -> None:
    if not ENABLE_TTS or not text:
        return
    try:
        import win32com.client

        speaker = win32com.client.Dispatch("SAPI.SpVoice")
        speaker.Speak(text)
    except Exception as error:
        print(f"[TTS error] {type(error).__name__}: {error}")


class EdgeRuntime:
    def __init__(self) -> None:
        self.shutdown = asyncio.Event()
        self.send_lock = asyncio.Lock()

    async def send(self, websocket: Any, event_type: str, data: dict[str, Any]) -> None:
        payload = json.dumps(make_event(event_type, data), ensure_ascii=False)
        async with self.send_lock:
            await websocket.send(payload)

    async def heartbeat(self, websocket: Any) -> None:
        while not self.shutdown.is_set():
            await asyncio.sleep(HEARTBEAT_SECONDS)
            await self.send(websocket, "ping", {})

    async def receive(self, websocket: Any) -> None:
        async for raw in websocket:
            message = json.loads(raw)
            event_type = message.get("type")
            data = message.get("data") or {}

            if event_type == "pong":
                continue
            if event_type == "speech.say":
                text = str(data.get("text", ""))
                print(f"\nLoki> {text}\n")
                await asyncio.to_thread(speak_windows, text)
                continue
            if event_type == "error":
                print(f"\n[Server error] {data.get('message', 'unknown error')}\n")
                continue

            print(f"\n[Event] {json.dumps(message, ensure_ascii=False)}\n")

    async def console_input(self, websocket: Any) -> None:
        print("Type a message for Loki. Commands: /quit, /tts on, /tts off")
        global ENABLE_TTS
        while not self.shutdown.is_set():
            text = (await asyncio.to_thread(input, "Frostey> ")).strip()
            if not text:
                continue
            if text.lower() == "/quit":
                self.shutdown.set()
                await websocket.close(code=1000, reason="User requested shutdown")
                return
            if text.lower() == "/tts on":
                ENABLE_TTS = True
                print("TTS enabled.")
                continue
            if text.lower() == "/tts off":
                ENABLE_TTS = False
                print("TTS disabled.")
                continue

            await self.send(
                websocket,
                "speech.final",
                {"speaker": "frostey", "text": text, "input": "console"},
            )

    async def connection(self) -> None:
        headers = {"Authorization": f"Bearer {DEVICE_TOKEN}"}
        async with websockets.connect(
            SERVER_WS,
            additional_headers=headers,
            ping_interval=None,
            open_timeout=10,
            close_timeout=5,
        ) as websocket:
            await self.send(
                websocket,
                "device.hello",
                {
                    "device_id": DEVICE_ID,
                    "platform": f"windows-{platform.release()}",
                    "capabilities": {
                        "text.input": True,
                        "tts": ENABLE_TTS,
                        "stt": False,
                        "screen.capture": False,
                    },
                },
            )
            welcome = json.loads(await asyncio.wait_for(websocket.recv(), timeout=10))
            if welcome.get("type") != "device.welcome":
                raise RuntimeError(f"Expected device.welcome, got {welcome.get('type')}")
            session_id = welcome.get("data", {}).get("session_id")
            print(f"Connected to Loki Core as {DEVICE_ID} (session {session_id})")

            tasks = [
                asyncio.create_task(self.receive(websocket)),
                asyncio.create_task(self.heartbeat(websocket)),
                asyncio.create_task(self.console_input(websocket)),
            ]
            done, pending = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
            for task in pending:
                task.cancel()
            await asyncio.gather(*pending, return_exceptions=True)
            for task in done:
                exception = task.exception()
                if exception:
                    raise exception

    async def run(self) -> None:
        if not DEVICE_TOKEN:
            raise RuntimeError("LOKI_DEVICE_TOKEN is missing from .env")

        delay = 1
        while not self.shutdown.is_set():
            try:
                await self.connection()
                delay = 1
            except (OSError, websockets.WebSocketException, asyncio.TimeoutError) as error:
                if self.shutdown.is_set():
                    break
                print(f"Disconnected: {type(error).__name__}. Reconnecting in {delay}s...")
                await asyncio.sleep(delay)
                delay = min(delay * 2, 30)


async def main() -> None:
    configure_console()
    runtime = EdgeRuntime()
    await runtime.run()


if __name__ == "__main__":
    try:
        asyncio.run(main())
    except KeyboardInterrupt:
        print("\nLoki Edge stopped.")
'@

$files["start-edge.ps1"] = @'
$ErrorActionPreference = "Stop"
$env:PYTHONUTF8 = "1"
Set-Location $PSScriptRoot
uv run python edge.py
'@

$files[".gitignore"] = @'
.env
.venv/
__pycache__/
*.py[cod]
'@

foreach ($relativePath in $files.Keys) {
    $destination = Join-Path $edgeRoot $relativePath
    if (Test-Path $destination) {
        $backup = Join-Path $backupRoot "edge\$relativePath"
        New-Item -ItemType Directory -Force -Path (Split-Path $backup -Parent) | Out-Null
        Copy-Item $destination $backup -Force
    }
    $files[$relativePath] | Set-Content -Path $destination -Encoding UTF8
    Write-Host "  wrote edge\$relativePath"
}

Push-Location $edgeRoot
try {
    if (-not (Test-Path "pyproject.toml")) {
        & uv init --bare --python 3.12
        if ($LASTEXITCODE -ne 0) { throw "uv init failed for Loki Edge." }
    }
    & uv add websockets python-dotenv pywin32
    if ($LASTEXITCODE -ne 0) { throw "Installing Edge dependencies failed." }
} finally {
    Pop-Location
}

$edgeEnv = Join-Path $edgeRoot ".env"
if (-not (Test-Path $edgeEnv)) {
    Push-Location $serverRoot
    try {
        $tokenOutput = & uv run python -c "import sys; sys.path.insert(0, 'src'); from loki.config import get_settings; from loki.gateway.auth import create_device_token; s=get_settings(); print(create_device_token('$DeviceId', s.device_token_secret))"
        if ($LASTEXITCODE -ne 0) { throw "Could not provision the Edge device token." }
        $token = ([string]::Concat($tokenOutput)).Trim()
        if (-not $token) { throw "Device token generator returned an empty value." }
    } finally {
        Pop-Location
    }

    $envLines = @(
        "LOKI_SERVER_WS=ws://127.0.0.1:8765/ws/device",
        "LOKI_DEVICE_ID=$DeviceId",
        "LOKI_DEVICE_TOKEN=$token",
        "LOKI_ENABLE_TTS=true"
    )
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [IO.File]::WriteAllLines($edgeEnv, $envLines, $utf8NoBom)
    Write-Host "Provisioned device token for $DeviceId."
} else {
    Write-Host "Existing Edge .env preserved."
}

Push-Location $edgeRoot
try {
    & uv run python -m py_compile edge.py
    if ($LASTEXITCODE -ne 0) { throw "Loki Edge syntax validation failed." }
} finally {
    Pop-Location
}

Write-Host "`nLoki Windows Edge v0.1 installed." -ForegroundColor Green
Write-Host "Restart Loki Server because its authentication handler was updated."
Write-Host "Then start Edge with:"
Write-Host "  & '$edgeRoot\start-edge.ps1'" -ForegroundColor Yellow
if (Test-Path $backupRoot) {
    Write-Host "Previous files backed up to: $backupRoot"
}
