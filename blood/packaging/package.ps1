#requires -Version 7.0
<#
.SYNOPSIS
Package an already built x64 Loki Blood desktop. Does not run the app or setup.
.EXAMPLE
pwsh -File .\blood\packaging\package.ps1 -MakeNSIS 'C:\Tools\NSIS\makensis.exe'
#>
[CmdletBinding()]
param(
    [string]$VCRuntime,
    [string]$MakeNSIS,
    [string]$ProjectRoot = (Join-Path $PSScriptRoot '..\..'),
    [string]$InputDirectory,
    [string]$BloodHome,
    [string]$OutputDirectory,
    [switch]$CheckOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw '請在 Windows 使用 PowerShell 7 打包。' }
$ProjectRoot = (Resolve-Path -LiteralPath $ProjectRoot).ProviderPath
$lab = [IO.Path]::GetFullPath((Join-Path $ProjectRoot '..\.build\blood-lab'))
if (!$InputDirectory) { $InputDirectory = Join-Path $ProjectRoot 'blood\out' }
if (!$BloodHome) { $BloodHome = Join-Path $lab 'win-0.0.28' }
if (!$OutputDirectory) { $OutputDirectory = Join-Path $InputDirectory 'installers' }
$InputDirectory = (Resolve-Path -LiteralPath $InputDirectory).ProviderPath
$BloodHome = (Resolve-Path -LiteralPath $BloodHome).ProviderPath
$OutputDirectory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)

function Assert-BloodPackagingPath([string]$Path, [bool]$Directory) {
    $full = [IO.Path]::GetFullPath($Path)
    if ($full -notmatch '^[A-Za-z]:\\' -or $full.Substring(2).Contains(':')) {
        throw "需要本機磁碟路徑。$full"
    }
    $cursor = $full
    while ($cursor) {
        $info = Get-Item -LiteralPath $cursor -Force
        if ($info.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "拒絕連結或重新導向的檔案。$cursor"
        }
        if ($cursor -eq $full -and $info.PSIsContainer -ne $Directory) { throw "路徑類型不符。$cursor" }
        $cursor = [IO.Path]::GetDirectoryName($cursor)
    }
}

function Assert-BloodX64Image([string]$Path, [switch]$Library) {
    # Parse only the PE header. Never execute a binary from the input directory.
    $stream = [IO.File]::OpenRead($Path)
    $reader = [IO.BinaryReader]::new($stream)
    try {
        if ($stream.Length -lt 128 -or $reader.ReadUInt16() -ne 0x5A4D) { throw '需要 Windows PE 執行檔。' }
        $stream.Position = 60
        $pe = $reader.ReadUInt32()
        if ($pe -lt 64 -or $pe -gt $stream.Length - 26) { throw 'PE 標頭位置無效。' }
        $stream.Position = $pe
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
            throw '只接受 AMD64 執行檔或程式庫。'
        }
        $stream.Position = $pe + 22
        $flags = $reader.ReadUInt16()
        $kind = if ($Library) { 0x2002 } else { 2 }
        if (($flags -band 0x2002) -ne $kind -or $reader.ReadUInt16() -ne 0x20B) {
            throw 'PE32+ 檔案類型不符。'
        }
    } finally {
        $reader.Dispose()
        $stream.Dispose()
    }
}

$manifest = Join-Path $ProjectRoot 'blood\package.blood'
Assert-BloodPackagingPath $manifest $false
$versionMatch = [regex]::Match([IO.File]::ReadAllText($manifest),
    '(?m)^\s*version:\s*"((\d{1,5})\.(\d{1,5})\.(\d{1,5})-blood\.(\d{1,5}))"\s*$')
if (!$versionMatch.Success) { throw '僅能打包帶有 -blood.N 版本識別的測試版。' }
$version = $versionMatch.Groups[1].Value
$numeric = (2..5 | ForEach-Object {
    $component = [int]$versionMatch.Groups[$_].Value
    if ($component -gt 65535) { throw '版本號超出 Windows 版本資源範圍。' }
    $component
}) -join '.'

# No directory glob. In particular, out\verify, personal data, credentials,
# other executables and update manifests cannot enter the archive.
$files = [ordered]@{}
foreach ($relative in @(
    'Loki-Blood.exe',
    'themes\loki\theme.json', 'themes\loki\sheet-complete.png',
    'themes\classic\theme.json', 'themes\classic\sheet-complete.png',
    'assets\games\star-rail.md', 'assets\games\star-rail-portraits.md', 'assets\games\genshin-impact.md'
)) { $files[$relative] = Join-Path $InputDirectory $relative }
# Blood links the x64 MSVC runtime dynamically. Prefer the Visual Studio
# redistributable, never a copy taken from System32 or a PATH search.
if (!$VCRuntime) {
    $redist = Join-Path $env:ProgramFiles 'Microsoft Visual Studio\*\*\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT\vcruntime140.dll'
    $VCRuntime = Get-ChildItem -Path $redist -File -ErrorAction SilentlyContinue |
        Sort-Object { $_.VersionInfo.FileVersionRaw } -Descending |
        Select-Object -First 1 -ExpandProperty FullName
}
if (!$VCRuntime) { throw '請以 -VCRuntime 指定 Visual Studio Redist 的 x64 vcruntime140.dll。' }
$VCRuntime = (Resolve-Path -LiteralPath $VCRuntime).ProviderPath
Assert-BloodPackagingPath $VCRuntime $false
Assert-BloodX64Image $VCRuntime -Library
$signature = Get-AuthenticodeSignature -LiteralPath $VCRuntime
if ([IO.Path]::GetFileName($VCRuntime) -ine 'vcruntime140.dll' -or $signature.Status -ne 'Valid' -or
    $signature.SignerCertificate.Subject -notmatch '(^|, )O=Microsoft Corporation(,|$)' -or
    [Diagnostics.FileVersionInfo]::GetVersionInfo($VCRuntime).OriginalFilename -ine 'vcruntime140.dll') {
    throw '無法確認 Microsoft x64 vcruntime140.dll 的檔名或簽章。'
}
$files['vcruntime140.dll'] = $VCRuntime
$obs = Join-Path $ProjectRoot 'tools\obs\loki.lua'
if (Test-Path -LiteralPath $obs) { $files['tools\obs\loki.lua'] = $obs }
$files['notices\Blood-LICENSE.txt'] = Join-Path $BloodHome 'LICENSE'
$files['notices\THIRD-PARTY-NOTICES.md'] = Join-Path $BloodHome 'THIRD-PARTY-NOTICES.md'
$files['notices\UNICODE-LICENSE.txt'] = Join-Path $BloodHome 'UNICODE-LICENSE.txt'
$files['notices\AUDIO-NOTICES.txt'] = Join-Path $ProjectRoot 'apps\desktop\src-tauri\AUDIO-NOTICES.txt'

$payload = foreach ($relative in $files.Keys) {
    $file = $files[$relative]
    Assert-BloodPackagingPath $file $false
    $size = (Get-Item -LiteralPath $file).Length
    if ($size -lt 1 -or $size -gt 536870912) { throw "檔案大小不符。$relative" }
    [pscustomobject]@{ Path = $relative; Source = $file; SHA256 = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash }
}
Assert-BloodX64Image $files['Loki-Blood.exe']
if ($CheckOnly) {
    $payload | Select-Object Path, SHA256
    return
}

if (!$MakeNSIS) {
    foreach ($candidate in @(
        (Join-Path $lab 'nsis\makensis.exe'), (Join-Path $lab 'NSIS-3.13\makensis.exe'),
        (Join-Path $env:LOCALAPPDATA 'tauri\NSIS-3.13\makensis.exe'),
        (Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'), (Join-Path $env:ProgramFiles 'NSIS\makensis.exe')
    )) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) { $MakeNSIS = $candidate; break }
    }
}
if (!$MakeNSIS) { throw '找不到 NSIS 3，請使用 -MakeNSIS 指定既有的 makensis.exe。' }
$MakeNSIS = (Resolve-Path -LiteralPath $MakeNSIS).ProviderPath
Assert-BloodPackagingPath $MakeNSIS $false
if ([IO.Path]::GetFileName($MakeNSIS) -ine 'makensis.exe') { throw '請指定 makensis.exe。' }
$parent = $OutputDirectory
while (!(Test-Path -LiteralPath $parent)) { $parent = [IO.Path]::GetDirectoryName($parent) }
Assert-BloodPackagingPath $parent $true
[void][IO.Directory]::CreateDirectory($OutputDirectory)
Assert-BloodPackagingPath $OutputDirectory $true
$final = Join-Path $OutputDirectory "Loki-Blood-$version-windows-x64-setup.exe"
if (Test-Path -LiteralPath $final) { throw "已存在同名安裝檔，請指定另一個輸出資料夾。$final" }

# The NSIS parser only sees fixed relative names and validated numeric / hex
# defines. Paths containing spaces or preprocessor characters never become code.
$stage = Join-Path $OutputDirectory ('.blood-nsis-' + [Guid]::NewGuid().ToString('N'))
if (Test-Path -LiteralPath $stage) { throw '暫存目錄已存在。' }
[void][IO.Directory]::CreateDirectory($stage)
$owned = [Collections.Generic.List[string]]::new()
try {
    $encoding = [Text.UTF8Encoding]::new($true)
    $defines = [Collections.Generic.List[string]]::new()
    $defines.Add('!define BLOOD_VERSION "' + $version + '"')
    $defines.Add('!define BLOOD_QUAD "' + $numeric + '"')
    $defines.Add('!define IMAGE_HASH "' + $payload[0].SHA256 + '"')
    $identity = @($version)
    foreach ($sourceName in 'LokiBlood.nsi','Ownership.nsh') {
        $source = Join-Path $PSScriptRoot $sourceName
        Assert-BloodPackagingPath $source $false
        $destination = Join-Path $stage $sourceName
        $owned.Add($destination)
        [IO.File]::WriteAllText($destination, [IO.File]::ReadAllText($source), $encoding)
        $identity += (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash
    }
    $defines.Add('!macro BloodFiles Action')
    for ($i = 0; $i -lt $payload.Count; $i++) {
        $item = $payload[$i]
        $name = 'file{0:D2}.bin' -f $i
        $copy = Join-Path $stage $name
        $owned.Add($copy)
        [IO.File]::Copy($item.Source, $copy, $false)
        if ((Get-FileHash -LiteralPath $copy -Algorithm SHA256).Hash -cne $item.SHA256) {
            throw "打包時檔案已變更。$($item.Path)"
        }
        $identity += $item.Path + '=' + $item.SHA256
        $directory = [IO.Path]::GetDirectoryName($item.Path)
        if ($directory) { $directory = '\' + $directory }
        $defines.Add(('  !insertmacro ${{Action}} "{0}" "{1}" "{2}" "{3}"' -f
            $name, $directory, [IO.Path]::GetFileName($item.Path), $item.SHA256))
    }
    $defines.Add('!macroend')
    $id = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes(($identity -join '|'))))
    $defines.Add('!define BLOOD_PACKAGE "' + $id + '"')
    $include = Join-Path $stage 'Contents.nsh'
    $owned.Add($include)
    [IO.File]::WriteAllLines($include, $defines, $encoding)
    $compiled = Join-Path $stage 'LokiBloodPackage.exe'
    $owned.Add($compiled)
    Push-Location -LiteralPath $stage
    try {
        & $MakeNSIS /NOCONFIG /V2 /WX 'LokiBlood.nsi' | ForEach-Object { Write-Host $_ }
        if ($LASTEXITCODE -ne 0) { throw "NSIS 編譯失敗，代碼 $LASTEXITCODE。" }
    } finally { Pop-Location }
    Assert-BloodPackagingPath $compiled $false
    if ((Get-Item -LiteralPath $compiled).Length -eq 0) { throw '安裝檔是空檔案。' }
    [IO.File]::Move($compiled, $final, $false)
    Get-FileHash -LiteralPath $final -Algorithm SHA256
} finally {
    # No recursive cleanup. Only the exact files created in this private stage.
    Assert-BloodPackagingPath $stage $true
    foreach ($path in $owned) {
        if ([IO.Path]::GetDirectoryName($path) -cne $stage) { throw '暫存路徑不符。' }
        if ([IO.File]::Exists($path)) { [IO.File]::Delete($path) }
    }
    [IO.Directory]::Delete($stage, $false)
}
