# Sets up the host as a person would: installs it, adds a device, takes it away.
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true

$server = Get-Item target/release/loki-server.exe
$env:LOKI_DATA_DIR = Join-Path $env:RUNNER_TEMP "loki server data"

& $server service install --listen 0.0.0.0:8799
if ((Invoke-RestMethod http://127.0.0.1:8799/health) -ne "ok") { throw "It does not answer" }
Get-Process loki-server | Format-Table Id, SessionId, Path
netsh advfirewall firewall show rule name="Loki host"
& $server device add laptop
if (-not (& $server device list | Select-String laptop)) { throw "The device is missing" }

# Installing again replaces the running one.
& $server service install --listen 127.0.0.1:8799
if ((Invoke-RestMethod http://127.0.0.1:8799/health) -ne "ok") { throw "It does not answer any more" }
Get-Content (Join-Path $env:LOKI_DATA_DIR "server.log")

& $server service uninstall
Start-Sleep 1
if (Get-Process loki-server -ErrorAction Ignore) { throw "It still runs" }
if (-not (Test-Path (Join-Path $env:LOKI_DATA_DIR "config.toml"))) { throw "The settings are gone" }
Write-Host "Installed, updated and removed"
