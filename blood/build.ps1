# Windows x64. Run from a PowerShell 7 session. No global installation or PATH edits.
[CmdletBinding()]
param([switch]$Verify)

$ErrorActionPreference = 'Stop'
$tools = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\.build'))
$lab = Join-Path $tools 'blood-lab'
$oldPath = $env:PATH
$oldCache = $env:BLOOD_CACHE_DIR
$oldLegacy = $env:BLOOD_CACHE
$oldCC = $env:BLOOD_CC
$oldCPU = $env:BLOOD_CPU
Push-Location -LiteralPath $PSScriptRoot
try {
    $bin = Join-Path $lab 'win-0.0.28\bin'
    if (Test-Path -LiteralPath (Join-Path $bin 'blood.exe')) {
        $env:PATH = "$bin;$env:PATH"
        $env:BLOOD_CACHE_DIR = Join-Path $lab 'cache'
        $env:BLOOD_CACHE = $env:BLOOD_CACHE_DIR
    }
    $llvm = Join-Path $lab 'llvm\bin'
    if (Test-Path -LiteralPath (Join-Path $llvm 'clang.exe')) {
        $env:BLOOD_CC = (Resolve-Path -LiteralPath (Join-Path $llvm 'clang.exe')).Path
        $env:PATH = "$llvm;$env:PATH"
    }
    $env:BLOOD_CPU = 'generic'
    $version = blood --version
    if ($LASTEXITCODE -or $version -notmatch '^blood 0\.0\.28\b') { throw 'Expected Blood 0.0.28' }
    $version
    [void][System.IO.Directory]::CreateDirectory((Join-Path $PSScriptRoot 'out'))
    $app = Join-Path $PSScriptRoot 'out\Loki-Blood.exe'
    blood --frozen check
    if ($LASTEXITCODE) { throw 'Blood check failed' }
    blood --frozen lint
    if ($LASTEXITCODE) { throw 'Blood lint failed' }
    blood --frozen test --engine native --release
    if ($LASTEXITCODE) { throw 'Blood tests failed' }
    blood --frozen build loki.main --release -o $app
    if ($LASTEXITCODE) { throw 'Desktop build failed' }
    foreach ($theme in 'loki','classic') {
        $from = Join-Path $PSScriptRoot "..\apps\desktop\src-tauri\themes\$theme"
        $to = Join-Path $PSScriptRoot "out\themes\$theme"
        [void][System.IO.Directory]::CreateDirectory($to)
        foreach ($file in 'sheet-complete.png','theme.json') {
            $source = Join-Path $from $file
            Copy-Item -LiteralPath $source -Destination $to
            if ((Get-FileHash -LiteralPath $source).Hash -ne (Get-FileHash -LiteralPath (Join-Path $to $file)).Hash) {
                throw "Theme mismatch for $theme"
            }
        }
    }
    $games = Join-Path $PSScriptRoot 'out\assets\games'
    $obs = Join-Path $PSScriptRoot 'out\tools\obs'
    [void][IO.Directory]::CreateDirectory($obs)
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\tools\obs\loki.lua') -Destination $obs
    [void][IO.Directory]::CreateDirectory($games)
    foreach ($file in 'star-rail.md','star-rail-portraits.md','genshin-impact.md') {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot "..\crates\core\src\games\$file") -Destination $games
    }
    & $app --version
    if ($LASTEXITCODE) { throw 'Version check failed' }
    Get-FileHash -Algorithm SHA256 -LiteralPath $app | Format-List
    if ($Verify) {
        # Equivalence tests only. Keep performance comparisons separate until
        # both desktops have passed the same functional acceptance scenarios.
        node verify\host.mjs $app
        if ($LASTEXITCODE) { throw 'Host integration failed' }
    }
} finally {
    Pop-Location
    $env:PATH = $oldPath
    $env:BLOOD_CACHE_DIR = $oldCache
    $env:BLOOD_CACHE = $oldLegacy
    $env:BLOOD_CC = $oldCC
    $env:BLOOD_CPU = $oldCPU
}
