# Run on the Windows desktop host under the account that will run Omni.
[CmdletBinding()]
param(
    [ValidateSet('Check', 'Install', 'Start')]
    [string]$Action = 'Check'
)
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:LOCALAPPDATA 'LOKI-Omni'
$venv = Join-Path $root 'venv'
$python = Join-Path $venv 'Scripts\python.exe'
$modelDir = Join-Path $root 'models\3B'
$requirements = Join-Path $PSScriptRoot 'requirements.txt'
$server = Join-Path $PSScriptRoot 'server.py'
$health = 'http://127.0.0.1:18094/health'
$embedding = 'qwen3-embedding:0.6b'
$uv = Get-Command uv.exe -CommandType Application -ErrorAction SilentlyContinue
$launcher = Get-Command py.exe -CommandType Application -ErrorAction SilentlyContinue
$ollama = Get-Command ollama.exe -CommandType Application -ErrorAction SilentlyContinue

# Qwen/Qwen2.5-Omni-3B: exact file list, byte lengths and all published LFS SHA-256 values.
$revision = 'f75b40e3da2003cdd6e1829b1f420ca70797c34e'
$sizes = [ordered]@{
    'added_tokens.json' = 579
    'chat_template.json' = 1313
    'config.json' = 13183
    'generation_config.json' = 74
    'merges.txt' = 1671853
    'model-00001-of-00003.safetensors' = 4994850880
    'model-00002-of-00003.safetensors' = 4999787448
    'model-00003-of-00003.safetensors' = 1978024880
    'model.safetensors.index.json' = 241817
    'preprocessor_config.json' = 667
    'special_tokens_map.json' = 832
    'spk_dict.pt' = 259544
    'tokenizer.json' = 11421870
    'tokenizer_config.json' = 6469
    'vocab.json' = 2776833
}
$hashes = @{
    'model-00001-of-00003.safetensors' = '349972cebff443030e9e96e1e930d7230979c6961cf046fa29fc580e4bcf49a6'
    'model-00002-of-00003.safetensors' = 'b29a76dfefb3aa33a5bd0faa19c681d039a44de57223653ea0e933df728c6d8c'
    'model-00003-of-00003.safetensors' = '8f2138170a87ec604b53232491a96d6dcf19e0724aca37e69aace143e508b170'
    'spk_dict.pt' = '6a05609b28f5d42b7b748f0f07592545c8f1f6885b9ae8fff64baf56e86b2a18'
    'tokenizer.json' = '8441917e39ae0244e06d704b95b3124795cec478e297f9afac39ba670d7e9d99'
}

function Get-InvalidOmniFile {
    foreach ($name in $sizes.Keys) {
        $path = Join-Path $modelDir $name
        if (!(Test-Path -LiteralPath $path -PathType Leaf) -or
            (Get-Item -LiteralPath $path).Length -ne $sizes[$name] -or
            ($hashes.ContainsKey($name) -and
                (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $hashes[$name])) {
            $name
        }
    }
}

function Invoke-OmniStep {
    param([string]$Program, [string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Command failed ($LASTEXITCODE) in $Program" }
}

function Test-OmniPython {
    if (!(Test-Path -LiteralPath $python -PathType Leaf) -or
        !(Test-Path -LiteralPath (Join-Path $venv 'pyvenv.cfg') -PathType Leaf)) { return $false }
    $probe = @'
import os, sys
ok = (sys.version_info[:2] == (3, 11) and sys.maxsize > 2**32
      and sys.prefix != sys.base_prefix and os.path.samefile(sys.prefix, sys.argv[1]))
sys.exit(0 if ok else 1)
'@
    & $python -I -B -c $probe $venv
    return ($LASTEXITCODE -eq 0)
}

$wheels = @('torch==2.8.0+cu128', 'torchaudio==2.8.0+cu128', 'torchvision==0.23.0+cu128')
function Test-OmniWheels {
    $probe = @'
import sys
from importlib.metadata import version, PackageNotFoundError
try:
    for package in sys.argv[1:]:
        name, expected = package.split('==')
        if version(name) != expected:
            sys.exit(1)
except PackageNotFoundError:
    sys.exit(1)
'@
    & $python -I -B -c $probe @wheels
    return ($LASTEXITCODE -eq 0)
}

function Get-OmniLocalStatus {
    param([string]$Uri)
    try { Invoke-RestMethod -Uri $Uri -Method Get -TimeoutSec 3 -MaximumRedirection 0 }
    catch { return $null }
}

if ($Action -eq 'Check') {
    $validPython = Test-OmniPython
    $invalid = @(Get-InvalidOmniFile)
    $tags = Get-OmniLocalStatus 'http://127.0.0.1:11434/api/tags'
    [pscustomobject]@{
        Root = $root
        Uv = [bool]$uv
        PythonLauncher = [bool]$launcher
        PrivatePython311x64 = $validPython
        PyTorchCu128 = ($validPython -and (Test-OmniWheels))
        RequirementsFile = Test-Path -LiteralPath $requirements -PathType Leaf
        ServerFile = Test-Path -LiteralPath $server -PathType Leaf
        ModelRevision = $revision
        ModelVerified = ($invalid.Count -eq 0)
        MissingOrInvalid = ($invalid -join ', ')
        OllamaCli = [bool]$ollama
        OllamaRunning = ($null -ne $tags)
        EmbeddingInstalled = ($tags.models.name -contains $embedding)
        OmniHealth = Get-OmniLocalStatus $health
    }
    return
}

if ($Action -eq 'Install') {
    if (!(Test-Path -LiteralPath $requirements -PathType Leaf)) { throw "Missing $requirements" }
    if (!(Test-Path -LiteralPath $venv)) {
        [void][System.IO.Directory]::CreateDirectory($root)
        if ($uv) {
            Invoke-OmniStep $uv.Source @('--no-config', 'venv', '--python', '3.11', $venv)
        } elseif ($launcher) {
            Invoke-OmniStep $launcher.Source @('-3.11', '-I', '-m', 'venv', $venv)
        } else { throw 'Install uv or Python 3.11 x64 with the Windows Python launcher.' }
    }
}
if (!(Test-OmniPython)) {
    throw "Expected a private Python 3.11 x64 environment at $venv. Check the directory before running Install. Existing environments are never cleared."
}

if ($Action -eq 'Install') {
    if ($uv) {
        $program = $uv.Source
        $install = @('--no-config', 'pip', 'install', '--python', $python)
        $check = @('--no-config', 'pip', 'check', '--python', $python)
    } else {
        # A pre-existing uv environment may have no pip.
        if (!(Test-Path -LiteralPath (Join-Path $venv 'Lib\site-packages\pip\__init__.py'))) {
            Invoke-OmniStep $python @('-I', '-m', 'ensurepip')
        }
        $program = $python
        $install = @('-I', '-m', 'pip', '--isolated', 'install')
        $check = @('-I', '-m', 'pip', '--isolated', 'check')
    }
    Invoke-OmniStep $program ($install + @('--index-url', 'https://download.pytorch.org/whl/cu128') + $wheels)
    Invoke-OmniStep $program ($install + @('--index-url', 'https://pypi.org/simple', '-r', $requirements))
    Invoke-OmniStep $program $check
}
if (!(Test-OmniWheels)) { throw 'Expected the pinned PyTorch cu128 wheels. Run OmniHost.ps1 Install.' }

$invalid = @(Get-InvalidOmniFile)
if ($Action -eq 'Install' -and $invalid.Count) {
    # Only repair failed entries. Bypass cached metadata for a damaged local file.
    $download = @'
import sys
from pathlib import Path
from huggingface_hub import hf_hub_download
folder, revision, *files = sys.argv[1:]
for name in files:
    hf_hub_download('Qwen/Qwen2.5-Omni-3B', filename=name, revision=revision,
                    endpoint='https://huggingface.co', token=False, local_dir=folder,
                    force_download=(Path(folder) / name).is_file())
'@
    Invoke-OmniStep $python (@('-I', '-B', '-c', $download, $modelDir, $revision) + $invalid)
    $invalid = @(Get-InvalidOmniFile)
}
if ($invalid.Count) { throw "Run OmniHost.ps1 Install. Missing or invalid files: $($invalid -join ', ')" }

if ($Action -eq 'Install') {
    $tags = Get-OmniLocalStatus 'http://127.0.0.1:11434/api/tags'
    if ($tags.models.name -notcontains $embedding) {
        if (!$ollama -or !$tags) { throw 'Start Ollama locally on port 11434 with ollama.exe on PATH, then rerun Install.' }
        $previousHost = $env:OLLAMA_HOST
        try {
            $env:OLLAMA_HOST = '127.0.0.1:11434'
            Invoke-OmniStep $ollama.Source @('pull', $embedding)
        } finally { $env:OLLAMA_HOST = $previousHost }
    }
    Write-Output 'Omni model verified and dependencies installed. Run OmniHost.ps1 Start.'
    return
}

if (!(Test-Path -LiteralPath $server -PathType Leaf)) { throw "Missing $server" }
$previousOffline = $env:HF_HUB_OFFLINE
try {
    $env:HF_HUB_OFFLINE = '1'
    Write-Output "Starting Omni. Check $health in another window. Press Ctrl+C to stop."
    # Keep the script directory importable for inference.py, ignoring PYTHONPATH and user packages.
    Invoke-OmniStep $python @('-E', '-s', '-B', $server)
} finally { $env:HF_HUB_OFFLINE = $previousOffline }
