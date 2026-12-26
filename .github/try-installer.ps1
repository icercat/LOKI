# Installs the app like a person would, opens it, and checks that its window
# reached the host. Leaves a picture of the screen in target/loki-window.png.
$ErrorActionPreference = "Stop"

$setup = Get-Item target/release/bundle/nsis/*-setup.exe
$install = Start-Process $setup -ArgumentList "/S" -Wait -PassThru
if ($install.ExitCode -ne 0) { throw "Installer failed with code $($install.ExitCode)" }
$exe = Get-ChildItem "$env:LOCALAPPDATA\Loki" -Filter *.exe | Where-Object Name -ne "uninstall.exe"
$expected = (Get-Content -Raw -LiteralPath apps/desktop/package.json | ConvertFrom-Json).version
if ($setup.VersionInfo.ProductVersion -ne $expected -or $exe.VersionInfo.ProductVersion -ne $expected) {
    throw "Expected installer and installed app version $expected"
}
Write-Host "Installed $($exe.FullName) ($expected)"

$env:LOKI_DATA_DIR = Join-Path $env:RUNNER_TEMP "loki-data"
$app = Start-Process $exe.FullName -PassThru
$isReady = $false
foreach ($second in 1..60) {
    Start-Sleep 1
    if ($app.HasExited) { throw "The app closed by itself with code $($app.ExitCode)" }
    # The page asks for the host, and the host makes its database.
    if (Get-ChildItem $env:LOKI_DATA_DIR -Recurse -File -ErrorAction Ignore | Where-Object Name -Match "sqlite|\.db") {
        $isReady = $true
        break
    }
}
Start-Sleep 5

./.github/screenshot.ps1 target/loki-window.png

if (-not $isReady) { throw "The window never reached the host" }
if ($app.HasExited) { throw "The app closed by itself with code $($app.ExitCode)" }
Stop-Process $app
Write-Host "Opened after $second s"
