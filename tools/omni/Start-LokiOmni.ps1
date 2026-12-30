# Installed host launcher. Manual invocation only; never changes Windows startup.
[CmdletBinding()]
param([switch]$Check)
$ErrorActionPreference = 'Stop'
$install = Split-Path -Parent $PSScriptRoot
$desktop = Join-Path $install 'loki-omni.exe'
$root = Join-Path $env:LOCALAPPDATA 'LOKI-Omni'
$runtime = Join-Path $root 'venv\Scripts\python.exe'
$old = Join-Path $env:LOCALAPPDATA 'LOKI-Qwen-Audio'
$voice = Join-Path $old 'tts\Scripts\python.exe'
$settings = if ($env:LOKI_OMNI_DATA_DIR) { $env:LOKI_OMNI_DATA_DIR } else { Join-Path $env:APPDATA 'Loki Omni' }
$prefsPath = Join-Path $settings 'app.json'
$remote = (Test-Path -LiteralPath $prefsPath) -and
          ((Get-Content -LiteralPath $prefsPath -Raw -Encoding UTF8 | ConvertFrom-Json).mode -eq 'remote')
function Get-LocalVoiceStatus([int]$Port) {
    try { Invoke-RestMethod -Uri "http://127.0.0.1:$Port/health" -TimeoutSec 2 -MaximumRedirection 0 }
    catch { return $null }
}
function Start-LokiLocalVoice([int]$Port, [string]$PythonPath, [string]$ScriptPath) {
    if (Get-LocalVoiceStatus $Port) { return }
    if (!(Test-Path -LiteralPath $ScriptPath -PathType Leaf)) { throw "Missing $ScriptPath" }
    if (Get-NetTCPConnection -State Listen -LocalPort $Port -ErrorAction SilentlyContinue) {
        throw "Port $Port is already in use."
    }
    $child = Start-Process -FilePath $PythonPath -WindowStyle Hidden -PassThru -WorkingDirectory (Split-Path -Parent $ScriptPath) -ArgumentList @('-E', '-s', '-B', ('"' + $ScriptPath + '"'))
    for ($i = 0; $i -lt 12; $i++) {
        Start-Sleep -Milliseconds 350
        if ($child.HasExited) { break }
        if ((Get-LocalVoiceStatus $Port).status -eq 'ok') { return }
    }
    throw "Could not start local audio service on $Port."
}
$hasVoice = (Test-Path -LiteralPath $voice) -and (Test-Path -LiteralPath (Join-Path $old 'models\tts\model.safetensors'))
if ($Check) {
    [pscustomobject]@{
        Installed = Test-Path -LiteralPath $desktop
        Remote = $remote
        OmniPython = Test-Path -LiteralPath $runtime
        OptionalJapanese = $hasVoice
        OmniRunning = (Get-LocalVoiceStatus 18094).model -eq 'Qwen/Qwen2.5-Omni-3B'
        JapaneseRunning = (Get-LocalVoiceStatus 18093).status -eq 'ok'
    }
    return
}
if (!(Test-Path -LiteralPath $desktop)) { throw 'Run this launcher from the installed OmniHost folder.' }
if (!$remote) {
    if (!(Test-Path -LiteralPath $runtime)) { throw 'Run OmniHost.ps1 Install first.' }
    Start-LokiLocalVoice 18094 $runtime (Join-Path $PSScriptRoot 'server.py')
    if ((Get-LocalVoiceStatus 18094).model -ne 'Qwen/Qwen2.5-Omni-3B') { throw 'Unexpected service on port 18094.' }
    if ($hasVoice) {
        try { Start-LokiLocalVoice 18093 $voice (Join-Path $install 'QwenHost\adapter.py') }
        catch { Write-Warning 'The optional Japanese voice is unavailable.' }
    }
}
Start-Process -FilePath $desktop -WorkingDirectory $install -WindowStyle Normal
