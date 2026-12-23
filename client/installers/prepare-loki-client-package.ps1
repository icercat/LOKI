#requires -Version 5.1
<#
.SYNOPSIS
  Creates a portable Loki Edge package for another Windows client.

.EXAMPLE
  .\prepare-loki-client-package.ps1 -LokiRoot F:\Loki `
    -ServerAddress 192.168.0.111 -DeviceId frostey-client
#>

[CmdletBinding()]
param(
    [ValidateNotNullOrEmpty()]
    [string]$LokiRoot = "F:\Loki",

    [ValidatePattern("^[a-zA-Z0-9.-]+$")]
    [string]$ServerAddress = "192.168.0.111",

    [ValidatePattern("^[a-zA-Z0-9._-]+$")]
    [string]$DeviceId = "frostey-client"
)

$ErrorActionPreference = "Stop"
$serverRoot = Join-Path $LokiRoot "server"
$edgeRoot = Join-Path $LokiRoot "edge"
$packageRoot = Join-Path $LokiRoot "packages"
$timestamp = Get-Date -Format "yyyyMMdd-HHmmss"
$packageName = "loki-edge-$DeviceId-$timestamp"
$stagingRoot = Join-Path $packageRoot $packageName
$zipPath = Join-Path $packageRoot "$packageName.zip"

foreach ($required in @(
    (Join-Path $edgeRoot "edge.py"),
    (Join-Path $edgeRoot "start-edge.ps1"),
    (Join-Path $edgeRoot "pyproject.toml"),
    (Join-Path $edgeRoot "uv.lock"),
    (Join-Path $serverRoot "src\loki\gateway\auth.py")
)) {
    if (-not (Test-Path $required)) { throw "Required file not found: $required" }
}

New-Item -ItemType Directory -Force -Path $stagingRoot | Out-Null
foreach ($file in @("edge.py", "start-edge.ps1", "pyproject.toml", "uv.lock", ".gitignore")) {
    $source = Join-Path $edgeRoot $file
    if (Test-Path $source) { Copy-Item $source (Join-Path $stagingRoot $file) -Force }
}

Push-Location $serverRoot
try {
    $tokenOutput = & uv run python -c "import sys; sys.path.insert(0, 'src'); from loki.config import get_settings; from loki.gateway.auth import create_device_token; s=get_settings(); print(create_device_token('$DeviceId', s.device_token_secret))"
    if ($LASTEXITCODE -ne 0) { throw "Could not create a device token." }
    $token = ([string]::Concat($tokenOutput)).Trim()
    if (-not $token) { throw "Device token generator returned an empty value." }
} finally {
    Pop-Location
}

$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$envLines = @(
    "LOKI_SERVER_WS=ws://$ServerAddress`:8765/ws/device",
    "LOKI_DEVICE_ID=$DeviceId",
    "LOKI_DEVICE_TOKEN=$token",
    "LOKI_ENABLE_TTS=true"
)
[IO.File]::WriteAllLines((Join-Path $stagingRoot ".env"), $envLines, $utf8NoBom)

$installClient = @'
#requires -Version 5.1
$ErrorActionPreference = "Stop"

function Refresh-Path {
    $machinePath = [Environment]::GetEnvironmentVariable("Path", "Machine")
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $env:Path = "$machinePath;$userPath"
}

if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
    throw "winget was not found. Install Microsoft App Installer first."
}

if (-not (Get-Command uv -ErrorAction SilentlyContinue)) {
    winget install --id astral-sh.uv -e --source winget `
        --accept-source-agreements --accept-package-agreements --silent
    if ($LASTEXITCODE -ne 0) { throw "uv installation failed." }
    Refresh-Path
}

uv python install 3.12
if ($LASTEXITCODE -ne 0) { throw "Python 3.12 installation failed." }

Set-Location $PSScriptRoot
uv sync
if ($LASTEXITCODE -ne 0) { throw "Installing Loki Edge dependencies failed." }

uv run python -m py_compile edge.py
if ($LASTEXITCODE -ne 0) { throw "Loki Edge validation failed." }

Write-Host "Loki Edge client installation completed." -ForegroundColor Green
Write-Host "Test the server connection with:"
Write-Host "  & '$PSScriptRoot\test-connection.ps1'" -ForegroundColor Yellow
Write-Host "Start Loki Edge with:"
Write-Host "  & '$PSScriptRoot\start-edge.ps1'" -ForegroundColor Yellow
'@
[IO.File]::WriteAllText((Join-Path $stagingRoot "install-client.ps1"), $installClient, $utf8NoBom)

$testConnection = @"
`$ErrorActionPreference = "Stop"
`$server = "$ServerAddress"
`$port = 8765

Write-Host "Testing TCP `${server}:`$port..." -ForegroundColor Cyan
`$tcp = Test-NetConnection -ComputerName `$server -Port `$port -WarningAction SilentlyContinue
if (-not `$tcp.TcpTestSucceeded) {
    throw "Cannot reach Loki Server at `${server}:`$port. Check the Server firewall and network profile."
}

Write-Host "Testing Loki health endpoint..." -ForegroundColor Cyan
`$health = Invoke-RestMethod -Uri "http://`${server}:`$port/health"
`$health | ConvertTo-Json -Depth 10
if (`$health.status -ne "ok") {
    throw "Loki Server is reachable but reports degraded health."
}

Write-Host "Client-to-Server network test passed." -ForegroundColor Green
"@
[IO.File]::WriteAllText((Join-Path $stagingRoot "test-connection.ps1"), $testConnection, $utf8NoBom)

$readme = @"
Loki Windows Edge Client
========================

Device ID: $DeviceId
Server: ws://$ServerAddress`:8765/ws/device

1. Extract this ZIP to C:\Loki\edge on the client PC.
2. Open PowerShell in that folder.
3. Run: Set-ExecutionPolicy -Scope Process Bypass
4. Run: .\install-client.ps1
5. Run: .\test-connection.ps1
6. Run: .\start-edge.ps1

Security: .env contains this device's private JWT. Do not share the package.
"@
[IO.File]::WriteAllText((Join-Path $stagingRoot "README.txt"), $readme, $utf8NoBom)

Compress-Archive -Path (Join-Path $stagingRoot "*") -DestinationPath $zipPath -CompressionLevel Optimal

$rule = Get-NetFirewallRule -DisplayName "Loki Server API - LAN" -ErrorAction SilentlyContinue
if (-not $rule) {
    Write-Warning "The Loki LAN firewall rule was not found. Run setup-loki-server.ps1 or create a Private-profile TCP 8765 rule."
}

Write-Host "`nClient package created." -ForegroundColor Green
Write-Host "ZIP: $zipPath" -ForegroundColor Yellow
Write-Host "Device: $DeviceId"
Write-Host "Server: $ServerAddress`:8765"
Write-Warning "The ZIP contains a private device token. Transfer it securely and do not share it."
