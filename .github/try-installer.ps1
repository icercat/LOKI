# Install only in a disposable Windows runner. Reuse the tested NSIS file as the artifact.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'The Windows install test requires a GitHub-hosted Windows runner.'
}
$expected = (Get-Content -Raw -LiteralPath apps/desktop/package.json | ConvertFrom-Json).version
$setup = Get-Item -LiteralPath "target/release/bundle/nsis/Loki_$($expected)_x64-setup.exe"
$folder = Join-Path $env:LOCALAPPDATA 'Loki'
$exe = Join-Path $folder 'loki-desktop.exe'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Loki'

if ((Test-Path -LiteralPath $exe) -or (Test-Path -LiteralPath $uninstallKey) -or
    (Get-Process -Name loki-desktop -ErrorAction SilentlyContinue)) {
    throw 'A previous Loki installation or process was found. Refusing to overwrite it.'
}
if ($setup.VersionInfo.ProductVersion -ne $expected) { throw 'Unexpected installer version' }
$install = Start-Process -FilePath $setup.FullName -ArgumentList '/S' -WindowStyle Hidden -PassThru
if (-not $install.WaitForExit(180000)) { throw 'Silent installer timed out' }
if ($install.ExitCode -ne 0) { throw "Installer failed with code $($install.ExitCode)" }

$registration = Get-ItemProperty -LiteralPath $uninstallKey
if ((Get-Item -LiteralPath $exe).VersionInfo.ProductVersion -ne $expected -or
    $registration.DisplayVersion -ne $expected -or
    $registration.MainBinaryName -ne 'loki-desktop.exe' -or
    $registration.Publisher -ne 'icercat' -or
    $registration.InstallLocation.Trim('"') -ne $folder -or
    $registration.UninstallString.Trim('"') -ne (Join-Path $folder 'uninstall.exe')) {
    throw "Installed application or updater registration does not match Loki $expected"
}
foreach ($file in 'AUDIO-NOTICES.txt', 'uninstall.exe') {
    if (-not (Test-Path -LiteralPath (Join-Path $folder $file) -PathType Leaf)) { throw "Missing $file" }
}
foreach ($file in 'loki-server.exe', 'loki-tray.exe') {
    if (Test-Path -LiteralPath (Join-Path $folder $file)) { throw "Unexpected standalone binary $file" }
}
Write-Host "Installed Loki $expected. Testing the packaged application."
python .github/try-desktop.py $exe
if ($LASTEXITCODE -ne 0) { throw 'Installed Windows desktop smoke test failed' }
