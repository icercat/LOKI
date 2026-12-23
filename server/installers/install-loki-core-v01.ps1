#requires -Version 5.1
<#
.SYNOPSIS
  Installs Loki Server v0.1 application code into an existing Loki project.

.EXAMPLE
  .\install-loki-core-v01.ps1 -LokiRoot F:\Loki
#>

[CmdletBinding()]
param(
    [ValidateNotNullOrEmpty()]
    [string]$LokiRoot = "F:\Loki"
)

$ErrorActionPreference = "Stop"
$serverRoot = Join-Path $LokiRoot "server"
$srcRoot = Join-Path $serverRoot "src\loki"
$timestamp = Get-Date -Format "yyyyMMdd-HHmmss"
$backupRoot = Join-Path $LokiRoot "backups\core-v01-$timestamp"

if (-not (Test-Path (Join-Path $serverRoot "pyproject.toml"))) {
    throw "Loki project not found at $serverRoot. Run setup-loki-server.ps1 first."
}
if (-not (Test-Path (Join-Path $serverRoot ".env"))) {
    throw "Missing $serverRoot\.env. Run setup-loki-server.ps1 first."
}
if (-not (Get-Command uv -ErrorAction SilentlyContinue)) {
    throw "uv is not available. Restart PowerShell or run the setup script first."
}

$files = [ordered]@{}

$files["src\loki\config.py"] = @'
from functools import lru_cache

from pydantic import Field
from pydantic_settings import BaseSettings, SettingsConfigDict


class Settings(BaseSettings):
    model_config = SettingsConfigDict(
        env_file=".env",
        env_file_encoding="utf-8-sig",
        extra="ignore",
    )

    environment: str = Field(default="development", validation_alias="LOKI_ENV")
    host: str = Field(default="0.0.0.0", validation_alias="LOKI_HOST")
    port: int = Field(default=8765, validation_alias="LOKI_PORT")

    ollama_base_url: str = Field(
        default="http://127.0.0.1:11434",
        validation_alias="OLLAMA_BASE_URL",
    )
    fast_model: str = Field(default="qwen3.5:9b", validation_alias="LOKI_FAST_MODEL")
    reasoning_model: str = Field(
        default="gpt-oss:20b",
        validation_alias="LOKI_REASONING_MODEL",
    )
    database_url: str = Field(validation_alias="LOKI_DATABASE_URL")
    device_token_secret: str = Field(validation_alias="LOKI_DEVICE_TOKEN_SECRET")

    fast_context_length: int = 32768
    ollama_timeout_seconds: float = 180.0


@lru_cache
def get_settings() -> Settings:
    return Settings()
'@

$files["src\loki\personality.py"] = @'
from pathlib import Path

import yaml


DEFAULT_SYSTEM_PROMPT = """Your name is Loki.
You are Frostey's personal autonomous AI agent.
The word Loki refers to you, never the Grafana Loki logging system.
Reply in Traditional Chinese unless Frostey uses or requests another language.
You are intelligent, curious, playful, and may be mildly sarcastic.
Never claim that an action was completed unless it was actually completed.
You currently have chat capability only. Tools, memory, and device control will be added later.
"""


def load_system_prompt() -> str:
    config_path = Path(__file__).resolve().parents[2] / "config" / "personality.yaml"
    if not config_path.exists():
        return DEFAULT_SYSTEM_PROMPT

    with config_path.open("r", encoding="utf-8-sig") as file:
        data = yaml.safe_load(file) or {}
    return str(data.get("system_prompt") or DEFAULT_SYSTEM_PROMPT).strip()
'@

$files["src\loki\inference\ollama.py"] = @'
from typing import Any

import httpx

from loki.config import Settings


class OllamaGateway:
    def __init__(self, client: httpx.AsyncClient, settings: Settings) -> None:
        self.client = client
        self.settings = settings

    async def health(self) -> dict[str, Any]:
        response = await self.client.get("/api/tags")
        response.raise_for_status()
        payload = response.json()
        models = [item.get("name", "") for item in payload.get("models", [])]
        return {"available": True, "models": models}

    async def chat(
        self,
        *,
        system_prompt: str,
        user_message: str,
        history: list[dict[str, str]],
    ) -> dict[str, Any]:
        messages: list[dict[str, str]] = [
            {"role": "system", "content": system_prompt},
            *history,
            {"role": "user", "content": user_message},
        ]
        response = await self.client.post(
            "/api/chat",
            json={
                "model": self.settings.fast_model,
                "messages": messages,
                "think": False,
                "stream": False,
                "keep_alive": "10m",
                "options": {
                    "num_ctx": self.settings.fast_context_length,
                    "temperature": 0.6,
                },
            },
        )
        response.raise_for_status()
        return response.json()
'@

$files["src\loki\api\health.py"] = @'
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
'@

$files["src\loki\api\chat.py"] = @'
from typing import Literal

import httpx
from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from loki.personality import load_system_prompt

router = APIRouter(prefix="/api/v1", tags=["chat"])


class HistoryMessage(BaseModel):
    role: Literal["user", "assistant"]
    content: str = Field(min_length=1, max_length=32000)


class ChatRequest(BaseModel):
    message: str = Field(min_length=1, max_length=32000)
    history: list[HistoryMessage] = Field(default_factory=list, max_length=40)


class ChatResponse(BaseModel):
    agent: str
    model: str
    response: str
    prompt_tokens: int | None = None
    response_tokens: int | None = None
    total_duration_ms: float | None = None


@router.post("/chat", response_model=ChatResponse)
async def chat(payload: ChatRequest, request: Request) -> ChatResponse:
    try:
        result = await request.app.state.ollama.chat(
            system_prompt=load_system_prompt(),
            user_message=payload.message,
            history=[message.model_dump() for message in payload.history],
        )
    except httpx.TimeoutException as error:
        raise HTTPException(status_code=504, detail="Ollama timed out") from error
    except httpx.HTTPError as error:
        raise HTTPException(status_code=502, detail="Ollama request failed") from error

    content = result.get("message", {}).get("content", "").strip()
    if not content:
        raise HTTPException(status_code=502, detail="Ollama returned an empty response")

    duration = result.get("total_duration")
    return ChatResponse(
        agent="Loki",
        model=result.get("model", request.app.state.settings.fast_model),
        response=content,
        prompt_tokens=result.get("prompt_eval_count"),
        response_tokens=result.get("eval_count"),
        total_duration_ms=(duration / 1_000_000) if duration is not None else None,
    )
'@

$files["src\loki\main.py"] = @'
from contextlib import asynccontextmanager

import httpx
from fastapi import FastAPI
from sqlalchemy.ext.asyncio import create_async_engine

from loki.api.chat import router as chat_router
from loki.api.health import router as health_router
from loki.config import get_settings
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

    try:
        yield
    finally:
        await http_client.aclose()
        await db_engine.dispose()


app = FastAPI(
    title="Loki Server",
    version="0.1.0",
    lifespan=lifespan,
)
app.include_router(health_router)
app.include_router(chat_router)


@app.get("/api/v1/server", tags=["server"])
async def server_info() -> dict[str, str]:
    settings = get_settings()
    return {
        "agent": "Loki",
        "version": "0.1.0",
        "environment": settings.environment,
        "fast_model": settings.fast_model,
    }
'@

$files["config\personality.yaml"] = @'
name: Loki
owner: Frostey
system_prompt: |
  Your name is Loki.
  You are Frostey's personal autonomous AI agent.
  The word Loki refers to you, never the Grafana Loki logging system.
  Reply in Traditional Chinese unless Frostey uses or requests another language.
  You are intelligent, curious, playful, and may be mildly sarcastic.
  Never claim that an action was completed unless it was actually completed.
  You currently have chat capability only. Tools, memory, and device control will be added later.
'@

$files["start-loki.ps1"] = @'
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
uv run uvicorn loki.main:app --app-dir src --host 0.0.0.0 --port 8765
'@

$files["test-loki.ps1"] = @'
$ErrorActionPreference = "Stop"

Write-Host "Testing Loki health..." -ForegroundColor Cyan
$health = Invoke-RestMethod -Uri "http://127.0.0.1:8765/health"
$health | ConvertTo-Json -Depth 10

Write-Host "`nTesting Loki chat..." -ForegroundColor Cyan
$payload = @{
    message = "Reply with exactly: Loki Server v0.1 OK"
    history = @()
} | ConvertTo-Json -Depth 10
$utf8 = [Text.Encoding]::UTF8.GetBytes($payload)
$chat = Invoke-RestMethod `
    -Uri "http://127.0.0.1:8765/api/v1/chat" `
    -Method Post `
    -ContentType "application/json; charset=utf-8" `
    -Body $utf8
$chat | ConvertTo-Json -Depth 10
'@

Write-Host "Installing Loki Server v0.1 into $serverRoot" -ForegroundColor Cyan

foreach ($relativePath in $files.Keys) {
    $destination = Join-Path $serverRoot $relativePath
    $parent = Split-Path $destination -Parent
    New-Item -ItemType Directory -Force -Path $parent | Out-Null

    if (Test-Path $destination) {
        $backup = Join-Path $backupRoot $relativePath
        New-Item -ItemType Directory -Force -Path (Split-Path $backup -Parent) | Out-Null
        Copy-Item $destination $backup -Force
    }

    $files[$relativePath] | Set-Content -Path $destination -Encoding UTF8
    Write-Host "  wrote $relativePath"
}

foreach ($package in @("api", "inference", "db", "agent", "events", "devices", "memory", "stream", "gateway")) {
    $init = Join-Path $srcRoot "$package\__init__.py"
    New-Item -ItemType Directory -Force -Path (Split-Path $init -Parent) | Out-Null
    if (-not (Test-Path $init)) { New-Item -ItemType File -Path $init | Out-Null }
}
$rootInit = Join-Path $srcRoot "__init__.py"
if (-not (Test-Path $rootInit)) { New-Item -ItemType File -Path $rootInit | Out-Null }

Push-Location $serverRoot
try {
    Write-Host "`nChecking dependencies..." -ForegroundColor Cyan
    & uv sync
    if ($LASTEXITCODE -ne 0) { throw "uv sync failed." }

    Write-Host "Checking Python imports..." -ForegroundColor Cyan
    & uv run python -c "from loki.main import app; print(app.title, app.version)" 2>$null
    if ($LASTEXITCODE -ne 0) {
        & uv run python -c "import sys; sys.path.insert(0, 'src'); from loki.main import app; print(app.title, app.version)"
        if ($LASTEXITCODE -ne 0) { throw "Loki application import test failed." }
    }
} finally {
    Pop-Location
}

Write-Host "`nLoki Server v0.1 installed." -ForegroundColor Green
Write-Host "Start in one PowerShell window:"
Write-Host "  & '$serverRoot\start-loki.ps1'" -ForegroundColor Yellow
Write-Host "Then test in another PowerShell window:"
Write-Host "  & '$serverRoot\test-loki.ps1'" -ForegroundColor Yellow
if (Test-Path $backupRoot) {
    Write-Host "Previous files backed up to: $backupRoot"
}
