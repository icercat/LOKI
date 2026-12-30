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
$oldCargo = $env:CARGO_HOME
$oldRustup = $env:RUSTUP_HOME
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
    & $app --version
    if ($LASTEXITCODE) { throw 'Version check failed' }
    Get-FileHash -Algorithm SHA256 -LiteralPath $app | Format-List
    if ($Verify) {
        if (Test-Path -LiteralPath (Join-Path $tools 'cargo\bin\rustc.exe')) {
            $env:CARGO_HOME = (Resolve-Path -LiteralPath (Join-Path $tools 'cargo')).Path
            $env:RUSTUP_HOME = (Resolve-Path -LiteralPath (Join-Path $tools 'rustup')).Path
            $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
        }
        blood --frozen build loki.verify.main --release -o out\attention.exe
        if ($LASTEXITCODE) { throw 'Blood baseline build failed' }
        rustc --edition=2024 -O verify\reference.rs -o out\reference.exe
        if ($LASTEXITCODE) { throw 'Rust reference build failed' }
        node verify\compare.mjs out\reference.exe out\attention.exe
        if ($LASTEXITCODE) { throw 'Attention mismatch' }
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
    $env:CARGO_HOME = $oldCargo
    $env:RUSTUP_HOME = $oldRustup
}
