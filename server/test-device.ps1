$ErrorActionPreference = "Stop"
$env:PYTHONUTF8 = "1"
Set-Location $PSScriptRoot
uv run python tests\fake_device.py
if ($LASTEXITCODE -ne 0) { throw "Fake Edge test failed." }
