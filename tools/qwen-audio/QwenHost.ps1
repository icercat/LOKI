# Run on the machine hosting Loki Qwen, never on a playback-only client.
[CmdletBinding()]
param(
    [ValidateSet('Check', 'Install', 'Start')]
    [string]$Action = 'Check',
    [switch]$Cpu
)
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:LOCALAPPDATA 'LOKI-Qwen-Audio'
$env:HF_HUB_DISABLE_TELEMETRY = '1'
$env:DO_NOT_TRACK = '1'
$env:GRADIO_ANALYTICS_ENABLED = 'False'

function Invoke-QwenStep {
    param([string]$Program, [string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Command failed ($LASTEXITCODE) in $Program" }
}

if ($Action -eq 'Check') {
    [pscustomobject]@{
        Ollama = [bool](Get-Command ollama.exe -ErrorAction SilentlyContinue)
        PythonLauncher = [bool](Get-Command py.exe -ErrorAction SilentlyContinue)
        TtsWeights = Test-Path -LiteralPath (Join-Path $root 'models\tts\model.safetensors')
        AsrWeights = Test-Path -LiteralPath (Join-Path $root 'models\asr\model.safetensors')
    }
    return
}

if ($Action -eq 'Install') {
    $launcher = (Get-Command py.exe).Source
    $ollama = (Get-Command ollama.exe).Source
    Invoke-QwenStep $launcher @('-3.11', '-I', '--version')
    # Always address the same local daemon as the desktop host.
    $env:OLLAMA_HOST = '127.0.0.1:11434'
    foreach ($model in 'qwen3.5:9b','qwen3-embedding:0.6b') {
        Invoke-QwenStep $ollama @('pull', $model)
    }
    $wheel = if ($Cpu) { 'cpu' } else { 'cu128' }
    foreach ($kind in 'tts','asr') {
        $venv = Join-Path $root $kind
        Invoke-QwenStep $launcher @('-3.11', '-I', '-m', 'venv', $venv)
        $python = Join-Path $venv 'Scripts\python.exe'
        Invoke-QwenStep $python @('-I', '-m', 'pip', 'install', '--index-url',
            "https://download.pytorch.org/whl/$wheel", 'torch==2.8.0', 'torchaudio==2.8.0', 'torchvision==0.23.0')
        Invoke-QwenStep $python @('-I', '-m', 'pip', 'install', '-r', (Join-Path $PSScriptRoot "requirements-$kind.txt"))
        Invoke-QwenStep $python @('-I', '-m', 'pip', 'check')
    }
    $hf = Join-Path $root 'tts\Scripts\hf.exe'
    Invoke-QwenStep $hf @('download', 'Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice', '--revision',
        '85e237c12c027371202489a0ec509ded67b5e4b5', '--local-dir', (Join-Path $root 'models\tts'),
        '--include', '*.json', '*.txt', '*.safetensors')
    Invoke-QwenStep $hf @('download', 'Qwen/Qwen3-ASR-0.6B', '--revision',
        '5eb144179a02acc5e5ba31e748d22b0cf3e303b0', '--local-dir', (Join-Path $root 'models\asr'),
        '--include', '*.json', '*.txt', '*.safetensors')
    Write-Output 'Models installed. Run QwenHost.ps1 Start to serve audio.'
    return
}

foreach ($kind in 'tts','asr') {
    foreach ($item in "$kind\Scripts\python.exe","models\$kind\model.safetensors") {
        if (!(Test-Path -LiteralPath (Join-Path $root $item))) {
            throw 'Missing Python environment or weights. Run QwenHost.ps1 Install first.'
        }
    }
}
$options = @('-I','-B',(Join-Path $PSScriptRoot 'adapter.py'))
if ($Cpu) { $options += '--cpu' }
Write-Output 'Serving Qwen speech only at http://127.0.0.1:18093. Press Ctrl+C to stop.'
Invoke-QwenStep (Join-Path $root 'tts\Scripts\python.exe') $options
