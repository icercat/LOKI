# Uses the host as people do: single commands, the icon in the taskbar, and
# the service with a device. Leaves a picture of the screen in target/loki-tray.png.
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true

$server = Get-Item target/release/loki-server.exe
$tray = Get-Item target/release/loki-tray.exe
$env:LOKI_DATA_DIR = Join-Path $env:RUNNER_TEMP "loki server data"
$log = Join-Path $env:LOKI_DATA_DIR "server.log"
$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$installed = Join-Path $env:LOCALAPPDATA "Programs\Loki Server"

function Wait-Status([string]$line) {
    foreach ($second in 1..60) {
        if ((& $server status) -contains $line) { return }
        Start-Sleep 1
    }
    & $server status
    if (Test-Path $log) { Get-Content $log }
    throw "It never said: $line"
}

function Test-Refused([scriptblock]$command) {
    try { & $command | Out-Null; return $false } catch { return $true }
}

# Settings
& $server status
& $server config set server.listen 127.0.0.1:8799
if ((& $server config get server.listen) -ne "127.0.0.1:8799") { throw "The address was not kept" }
if (-not (Test-Refused { & $server config set memory.kind magic })) { throw "It took a broken setting" }
if (-not (Test-Refused { & $server config set model.api_key secret })) { throw "It took a key" }

# A host in another process
$running = Start-Process $server -ArgumentList "run", "--log", "`"$log`"" -WindowStyle Hidden -PassThru
Wait-Status "running: yes"
& $server config set memory.recall 7
& $server restart
if ($running.HasExited) { throw "It ended instead of starting anew" }
if ((Invoke-RestMethod http://127.0.0.1:8799/health) -ne "ok") { throw "It does not answer after a restart" }
& $server stop
if (-not $running.WaitForExit(5000)) { throw "It still runs" }
& $server status

# The icon, which starts a host by itself
$icon = Start-Process $tray -PassThru
Wait-Status "running: yes"
$second = Start-Process $tray -PassThru
if (-not $second.WaitForExit(15000)) { throw "There are two icons" }
if ($second.ExitCode -ne 0) { throw "The second tray process failed with code $($second.ExitCode)" }
Start-Sleep 3
./.github/screenshot.ps1 target/loki-tray.png
& $server stop
Start-Sleep 5
if ($icon.HasExited) { throw "The icon went away with code $($icon.ExitCode)" }
if ((& $server status) -notcontains "running: no") { throw "It started again although it was stopped" }

# The service
& $server service install --listen 0.0.0.0:8799
Wait-Status "address: 0.0.0.0:8799"
if ((Invoke-RestMethod http://127.0.0.1:8799/health) -ne "ok") { throw "It does not answer" }
if (-not $icon.WaitForExit(5000)) { throw "The icon from before is still there" }
Get-Process loki-server | Format-Table Id, SessionId, Path
$rules = netsh advfirewall firewall show rule name="Loki host"
$rules
foreach ($protocol in "TCP", "UDP") {
    if (-not ($rules | Select-String $protocol)) { throw "No rule for $protocol" }
}
Get-ItemPropertyValue $runKey -Name Loki
if (-not (Test-Path (Join-Path $installed "loki-tray.exe"))) { throw "The icon was not installed" }
# Device creation prints a one-time token. Keep it out of the public log.
& $server device add laptop | Out-Null
if (-not (& $server device list | Select-String laptop)) { throw "The device is missing" }
& $server restart
Wait-Status "running: yes"

# Installing again replaces the running one.
& $server service install --listen 127.0.0.1:8799
Wait-Status "address: 127.0.0.1:8799"
if ((Invoke-RestMethod http://127.0.0.1:8799/health) -ne "ok") { throw "It does not answer any more" }
Get-Content $log

& $server service uninstall
Start-Sleep 1
if (Get-Process loki-server -ErrorAction Ignore) { throw "It still runs" }
if (Test-Path (Join-Path $installed "*.exe")) { throw "Programs were left behind" }
if ((Get-Item $runKey).Property -contains "Loki") { throw "It would still start at sign-in" }
if (-not (Test-Path (Join-Path $env:LOKI_DATA_DIR "config.toml"))) { throw "The settings are gone" }
Write-Host "Used, installed, updated and removed"
