#requires -Version 5.1
<#
.SYNOPSIS
  Upgrades Loki Windows Edge with a clean async console, queued requests,
  interruptible TTS, and concise default personality behavior.
#>

[CmdletBinding()]
param(
    [ValidateNotNullOrEmpty()]
    [string]$LokiRoot = "F:\Loki"
)

$ErrorActionPreference = "Stop"
$serverRoot = Join-Path $LokiRoot "server"
$edgeRoot = Join-Path $LokiRoot "edge"
$timestamp = Get-Date -Format "yyyyMMdd-HHmmss"
$backupRoot = Join-Path $LokiRoot "backups\edge-v02-$timestamp"

if (-not (Test-Path (Join-Path $edgeRoot "edge.py"))) {
    throw "Loki Windows Edge v0.1 was not found at $edgeRoot."
}
if (-not (Test-Path (Join-Path $serverRoot "src\loki\personality.py"))) {
    throw "Loki Server personality module was not found."
}

$files = [ordered]@{}

$files["server\src\loki\personality.py"] = @'
DEFAULT_SYSTEM_PROMPT = """Your name is Loki.
You are Frostey's personal autonomous AI agent.
The word Loki refers to you, never the Grafana Loki logging system.
Reply in Traditional Chinese unless Frostey uses or requests another language.
You are intelligent, curious, playful, and may be mildly sarcastic, but do not perform an exaggerated caricature.
For ordinary conversation, default to one to three short sentences. Do not monologue unless Frostey asks for detail.
Avoid unnecessary introductions, disclaimers, emojis, and repeated descriptions of your personality.
Never claim that an action was completed unless it was actually completed.
You currently have chat capability only. Tools, memory, and device control will be added later.
"""


def load_system_prompt() -> str:
    return DEFAULT_SYSTEM_PROMPT.strip()
'@

$files["edge\edge.py"] = @'
import asyncio
import json
import os
import platform
import queue
import sys
import threading
from contextlib import suppress
from datetime import datetime, timezone
from pathlib import Path
from typing import Any
from uuid import uuid4

import websockets
from dotenv import load_dotenv
from prompt_toolkit import PromptSession
from prompt_toolkit.patch_stdout import patch_stdout


ROOT = Path(__file__).resolve().parent
load_dotenv(ROOT / ".env")

SERVER_WS = os.getenv("LOKI_SERVER_WS", "ws://127.0.0.1:8765/ws/device")
DEVICE_ID = os.getenv("LOKI_DEVICE_ID", "frostey-pc")
DEVICE_TOKEN = os.getenv("LOKI_DEVICE_TOKEN", "")
ENABLE_TTS_DEFAULT = os.getenv("LOKI_ENABLE_TTS", "true").lower() in {"1", "true", "yes", "on"}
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


class TTSWorker:
    ASYNC_PURGE = 3

    def __init__(self, enabled: bool) -> None:
        self.enabled = enabled
        self.commands: queue.Queue[tuple[str, str]] = queue.Queue()
        self.thread = threading.Thread(target=self._run, name="loki-tts", daemon=True)
        self.thread.start()

    def speak(self, text: str) -> None:
        if self.enabled and text:
            self.commands.put(("speak", text))

    def stop(self) -> None:
        self.commands.put(("stop", ""))

    def set_enabled(self, enabled: bool) -> None:
        self.enabled = enabled
        if not enabled:
            self.stop()

    def close(self) -> None:
        self.commands.put(("shutdown", ""))
        self.thread.join(timeout=2)

    def _run(self) -> None:
        try:
            import pythoncom
            import win32com.client

            pythoncom.CoInitialize()
            speaker = win32com.client.Dispatch("SAPI.SpVoice")
            try:
                while True:
                    command, text = self.commands.get()
                    if command == "shutdown":
                        speaker.Speak("", self.ASYNC_PURGE)
                        return
                    if command == "stop":
                        speaker.Speak("", self.ASYNC_PURGE)
                    elif command == "speak" and self.enabled:
                        speaker.Speak(text, self.ASYNC_PURGE)
            finally:
                pythoncom.CoUninitialize()
        except Exception as error:
            print(f"[TTS unavailable] {type(error).__name__}: {error}")


class EdgeRuntime:
    def __init__(self) -> None:
        self.shutdown = asyncio.Event()
        self.send_lock = asyncio.Lock()
        self.outgoing: asyncio.Queue[str] = asyncio.Queue()
        self.response_received = asyncio.Event()
        self.tts = TTSWorker(ENABLE_TTS_DEFAULT)
        self.session: PromptSession[str] = PromptSession()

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
                self.tts.speak(text)
                self.response_received.set()
                continue
            if event_type == "error":
                print(f"\n[Server error] {data.get('message', 'unknown error')}\n")
                self.response_received.set()
                continue

            print(f"\n[Event] {json.dumps(message, ensure_ascii=False)}\n")

    async def sender(self, websocket: Any) -> None:
        while not self.shutdown.is_set():
            text = await self.outgoing.get()
            self.response_received.clear()
            self.tts.stop()
            print("[Loki is thinking...]")
            await self.send(
                websocket,
                "speech.final",
                {"speaker": "frostey", "text": text, "input": "console"},
            )
            await self.response_received.wait()
            self.outgoing.task_done()

    async def console_input(self, websocket: Any) -> None:
        print("Commands: /stop, /tts on, /tts off, /queue, /quit")
        while not self.shutdown.is_set():
            text = (await self.session.prompt_async("Frostey> ")).strip()
            if not text:
                continue

            command = text.lower()
            if command == "/quit":
                self.shutdown.set()
                self.tts.stop()
                await websocket.close(code=1000, reason="User requested shutdown")
                return
            if command == "/stop":
                self.tts.stop()
                print("TTS stopped.")
                continue
            if command == "/tts on":
                self.tts.set_enabled(True)
                print("TTS enabled.")
                continue
            if command == "/tts off":
                self.tts.set_enabled(False)
                print("TTS disabled.")
                continue
            if command == "/queue":
                print(f"Queued messages: {self.outgoing.qsize()}")
                continue

            await self.outgoing.put(text)
            if self.outgoing.qsize() > 1:
                print(f"Message queued. Waiting: {self.outgoing.qsize()}")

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
                        "tts": self.tts.enabled,
                        "tts.interrupt": True,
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
                asyncio.create_task(self.sender(websocket)),
                asyncio.create_task(self.console_input(websocket)),
            ]
            done, pending = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
            for task in pending:
                task.cancel()
            await asyncio.gather(*pending, return_exceptions=True)
            for task in done:
                if not task.cancelled() and task.exception():
                    raise task.exception()

    async def run(self) -> None:
        if not DEVICE_TOKEN:
            raise RuntimeError("LOKI_DEVICE_TOKEN is missing from .env")

        delay = 1
        try:
            with patch_stdout(raw=True):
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
        finally:
            self.tts.close()


async def main() -> None:
    configure_console()
    await EdgeRuntime().run()


if __name__ == "__main__":
    try:
        asyncio.run(main())
    except KeyboardInterrupt:
        print("\nLoki Edge stopped.")
'@

foreach ($key in $files.Keys) {
    if ($key.StartsWith("server\")) {
        $relative = $key.Substring(7)
        $destination = Join-Path $serverRoot $relative
    } else {
        $relative = $key.Substring(5)
        $destination = Join-Path $edgeRoot $relative
    }

    if (Test-Path $destination) {
        $backup = Join-Path $backupRoot $key
        New-Item -ItemType Directory -Force -Path (Split-Path $backup -Parent) | Out-Null
        Copy-Item $destination $backup -Force
    }
    $files[$key] | Set-Content -Path $destination -Encoding UTF8
    Write-Host "wrote $destination"
}

Push-Location $edgeRoot
try {
    & uv add prompt-toolkit
    if ($LASTEXITCODE -ne 0) { throw "Installing prompt-toolkit failed." }
    & uv run python -m py_compile edge.py
    if ($LASTEXITCODE -ne 0) { throw "Edge v0.2 syntax validation failed." }
} finally {
    Pop-Location
}

Push-Location $serverRoot
try {
    & uv run python -c "import sys; sys.path.insert(0, 'src'); from loki.personality import load_system_prompt; print(load_system_prompt())"
    if ($LASTEXITCODE -ne 0) { throw "Server personality validation failed." }
} finally {
    Pop-Location
}

Write-Host "`nLoki Edge v0.2 upgrade completed." -ForegroundColor Green
Write-Host "Restart both Loki Server and Loki Edge before testing."
Write-Host "Backup: $backupRoot"
