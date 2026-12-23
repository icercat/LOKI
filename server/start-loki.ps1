$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
uv run uvicorn loki.main:app --app-dir src --host 0.0.0.0 --port 8765
