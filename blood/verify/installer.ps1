#requires -Version 7.0
<#
.SYNOPSIS
Test a packaged Loki Blood installer in a new, offline Windows Sandbox.
.EXAMPLE
pwsh -NoProfile -File .\blood\verify\installer.ps1
.EXAMPLE
pwsh -NoProfile -File .\blood\verify\installer.ps1 -Installer .\blood\out\installers\Loki-Blood-0.3.25-blood.2-windows-x64-setup.exe
.NOTES
Requires the Windows Sandbox CLI with dynamic folder sharing. Leaves each
run's isolated input and results under .build\blood-lab\installer-qa.
Only the embedded guest script runs setup, the version probe or uninstall.
#>
[CmdletBinding()]
param(
    [Alias('InstallerPath')][string]$Installer,
    [ValidatePattern('^[0-9a-fA-F]{64}$')][string]$ExpectedSHA256,
    [ValidateRange(30, 900)][int]$TimeoutSeconds = 180
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw '需要 Windows Sandbox 和 PowerShell 7。' }

# Guest code is data on the host. Keep it compatible with Windows PowerShell 5.1.
$guestScript = @'
#requires -Version 5.1
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($PSCommandPath -ine 'C:\LokiQA\guest.ps1' -or
    [Environment]::UserName -ine 'WDAGUtilityAccount' -or
    -not [Environment]::Is64BitProcess -or
    -not [IO.Directory]::Exists('C:\Results')) {
    throw 'This script belongs inside the disposable x64 sandbox only.'
}

$case = [IO.File]::ReadAllText('C:\LokiQA\case.json') | ConvertFrom-Json
if ($case.run -cnotmatch '^[a-f0-9]{32}$' -or $case.sha256 -notmatch '^[A-F0-9]{64}$' -or
    $case.version -cnotmatch '^\d+\.\d+\.\d+-blood\.\d+$') { throw 'Invalid sandbox test metadata.' }

$checks = New-Object 'System.Collections.Generic.List[string]'
$report = [ordered]@{
    run = $case.run
    version = $case.version
    sha256 = $case.sha256
    passed = $false
    phase = 'safety'
    checks = $checks
    failure = ''
}
function Assert-GuestCheck([bool]$Condition, [string]$Name) {
    if (-not $Condition) { throw "Failed check $Name" }
    $checks.Add($Name)
}
function Get-GuestDigest([string]$File) {
    $item = Get-Item -LiteralPath $File -Force
    if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Expected a regular guest file.'
    }
    (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash
}
function Write-GuestFixture([string]$Path) {
    if (Test-Path -LiteralPath $Path) { throw 'Synthetic fixture path already occupied.' }
    [IO.File]::WriteAllText($Path, ('Synthetic Loki Blood test ' + $case.run))
    Get-GuestDigest $Path
}
function Test-GuestLoginAbsent {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Run')
    if ($null -eq $key) { return $true }
    try { return $key.GetValueNames() -notcontains 'Loki Blood' }
    finally { $key.Dispose() }
}

try {
    $source = 'C:\LokiQA\setup.exe'
    $program = Join-Path $env:LOCALAPPDATA 'Programs\Loki Blood'
    $homeDir = Join-Path $env:LOCALAPPDATA 'Loki Blood'
    $exe = Join-Path $program 'Loki-Blood.exe'
    $uninstaller = Join-Path $program 'Uninstall-Loki-Blood.exe'
    $keyPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\LokiBlood.LocalTest.x64'
    $desktop = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'Loki Blood.lnk'
    $menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Loki Blood.lnk'
    $work = 'C:\LokiGuestTest'
    foreach ($path in @($work, $program, $homeDir, $keyPath, $desktop, $menu)) {
        if (Test-Path -LiteralPath $path) { throw 'The sandbox is not clean.' }
    }
    Assert-GuestCheck (Test-GuestLoginAbsent) 'clean-login'

    # Only the Windows guest's own disk receives fixtures or installed files.
    [void][IO.Directory]::CreateDirectory($work)
    Set-Location -LiteralPath $work
    $setup = Join-Path $work 'setup.exe'
    [IO.File]::Copy($source, $setup, $false)
    Assert-GuestCheck ((Get-GuestDigest $setup) -eq $case.sha256) 'installer-sha256'
    $env:LOKI_BLOOD_HOME = Join-Path $homeDir 'profiles\blood'
    [void][IO.Directory]::CreateDirectory($env:LOKI_BLOOD_HOME)
    $profileMarker = Join-Path $env:LOKI_BLOOD_HOME 'synthetic.keep'
    $profileDigest = Write-GuestFixture $profileMarker
    $desktopDigest = Write-GuestFixture $desktop

    $report.phase = 'install'
    $install = Start-Process -FilePath $setup -ArgumentList '/S' -WorkingDirectory $work -WindowStyle Hidden -Wait -PassThru
    Assert-GuestCheck ($install.ExitCode -eq 0) 'silent-install'
    $registration = Get-ItemProperty -LiteralPath $keyPath
    Assert-GuestCheck ($registration.InstallLocation -ieq $program) 'per-user-location'
    Assert-GuestCheck ($registration.DisplayVersion -ceq $case.version) 'registered-version'
    Assert-GuestCheck ($registration.UninstallString -ieq ('"' + $uninstaller + '"')) 'uninstall-command'
    Assert-GuestCheck ($registration.Package -match '^[a-fA-F0-9]{64}$') 'package-identity'
    Assert-GuestCheck ((Get-GuestDigest $uninstaller) -eq $registration.UninstallerSHA256) 'uninstaller-sha256'
    Assert-GuestCheck ((Get-GuestDigest $menu) -eq $registration.MenuSHA256) 'owned-menu-shortcut'
    Assert-GuestCheck ((Get-GuestDigest $desktop) -eq $desktopDigest) 'preexisting-desktop-shortcut'
    Assert-GuestCheck ($null -eq $registration.PSObject.Properties['DesktopSHA256']) 'no-shortcut-claim'
    Assert-GuestCheck (Test-GuestLoginAbsent) 'no-startup-entry'

    $report.phase = 'payload'
    $appDigest = Get-GuestDigest $exe
    $changed = Join-Path $program 'themes\classic\theme.json'
    $unchanged = @(
        'vcruntime140.dll',
        'themes\loki\theme.json', 'themes\loki\sheet-complete.png',
        'themes\classic\sheet-complete.png', 'assets\games\genshin-impact.md',
        'assets\games\star-rail.md', 'assets\games\star-rail-portraits.md',
        'notices\Blood-LICENSE.txt', 'notices\THIRD-PARTY-NOTICES.md',
        'notices\UNICODE-LICENSE.txt', 'notices\AUDIO-NOTICES.txt'
    )
    foreach ($relative in $unchanged) {
        $item = Get-Item -LiteralPath (Join-Path $program $relative) -Force
        if ($item.PSIsContainer -or $item.Length -lt 1 -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Missing or invalid installed payload.'
        }
    }
    Assert-GuestCheck ((Get-GuestDigest $changed).Length -eq 64) 'desktop-payload'
    $versionFile = Join-Path $work 'version.txt'
    $probe = Start-Process -FilePath $exe -ArgumentList '--version' -WorkingDirectory $homeDir -WindowStyle Hidden -Wait -PassThru -RedirectStandardOutput $versionFile
    $expected = 'Loki Blood ' + $case.version + ' (base 0.3.24)'
    if ($probe.ExitCode -ne 0) {
        $runtime = (Test-Path -LiteralPath (Join-Path $program 'vcruntime140.dll')) -or
            (Test-Path -LiteralPath (Join-Path $env:SystemRoot 'System32\vcruntime140.dll'))
        throw ("Version probe failed with exit {0:X8}. VC runtime present = {1}." -f $probe.ExitCode, $runtime)
    }
    if ([IO.File]::ReadAllText($versionFile).Trim() -cne $expected) {
        throw ("Unexpected version report. Output length = {0} bytes." -f (Get-Item -LiteralPath $versionFile).Length)
    }
    Assert-GuestCheck ($probe.ExitCode -eq 0 -and [IO.File]::ReadAllText($versionFile).Trim() -ceq $expected) 'installed-version'
    $env:LOKI_BLOOD_SEED = 'off'
    $env:LOKI_BLOOD_PORT = '1'
    $env:LOKI_BLOOD_HOME = Join-Path $work 'smoke'
    $both = Join-Path $work 'versions.txt'
    $probe = Start-Process -FilePath $exe -ArgumentList 'status','--versions' -WorkingDirectory $homeDir -WindowStyle Hidden -Wait -PassThru -RedirectStandardOutput $both
    Assert-GuestCheck ($probe.ExitCode -eq 0) 'installed-cli'
    $versions = [IO.File]::ReadAllText($both) | ConvertFrom-Json
    Assert-GuestCheck ($versions.client -ceq $case.version -and $versions.server -ceq $case.version) 'embedded-host-version'
    $report.phase = 'desktop'
    foreach ($mode in '--smoke', '--quick-smoke', '--pet-smoke') {
        $smoke = Start-Process -FilePath $exe -ArgumentList $mode -WorkingDirectory $homeDir -WindowStyle Hidden -PassThru
        if (!$smoke.WaitForExit(30000)) { throw "Desktop test timed out $mode" }
        Assert-GuestCheck ($smoke.ExitCode -eq 0) ("installed" + $mode + " exit " + $smoke.ExitCode)
    }

    $report.phase = 'preservation'
    $keep = Join-Path $program 'unrelated.keep'
    $nested = Join-Path $program 'themes\classic\unrelated.keep'
    $keepDigest = Write-GuestFixture $keep
    $nestedDigest = Write-GuestFixture $nested
    [IO.File]::AppendAllText($changed, [Environment]::NewLine)
    $changedDigest = Get-GuestDigest $changed
    $again = Start-Process -FilePath $setup -ArgumentList '/S' -WorkingDirectory $work -WindowStyle Hidden -Wait -PassThru
    Assert-GuestCheck ($again.ExitCode -ne 0) 'occupied-directory-refused'
    Assert-GuestCheck ((Get-GuestDigest $exe) -eq $appDigest) 'existing-executable-intact'
    Assert-GuestCheck ((Get-GuestDigest $uninstaller) -eq $registration.UninstallerSHA256) 'verified-before-uninstall'

    $report.phase = 'uninstall'
    # NSIS normally re-launches its uninstaller in the guest TEMP. Do not
    # use _?= or execute the command string read from the registry.
    $remove = Start-Process -FilePath $uninstaller -ArgumentList '/S' -WorkingDirectory $work -WindowStyle Hidden -Wait -PassThru
    Assert-GuestCheck ($remove.ExitCode -eq 0) 'silent-uninstall'
    $until = [DateTime]::UtcNow.AddSeconds(30)
    while ((Test-Path -LiteralPath $keyPath) -and [DateTime]::UtcNow -lt $until) {
        Start-Sleep -Milliseconds 250
    }
    foreach ($path in @($exe, $uninstaller, $menu, $keyPath)) {
        if (Test-Path -LiteralPath $path) { throw 'Owned program, shortcut or registration remains.' }
    }
    foreach ($relative in $unchanged) {
        if (Test-Path -LiteralPath (Join-Path $program $relative)) { throw 'Unchanged package file remains.' }
    }
    Assert-GuestCheck (Test-GuestLoginAbsent) 'no-uninstall-startup-entry'
    Assert-GuestCheck ((Get-GuestDigest $profileMarker) -eq $profileDigest) 'profile-preserved'
    Assert-GuestCheck ((Get-GuestDigest $desktop) -eq $desktopDigest) 'foreign-shortcut-preserved'
    Assert-GuestCheck ((Get-GuestDigest $keep) -eq $keepDigest) 'unrelated-file-preserved'
    Assert-GuestCheck ((Get-GuestDigest $nested) -eq $nestedDigest) 'nested-file-preserved'
    Assert-GuestCheck ((Get-GuestDigest $changed) -eq $changedDigest) 'changed-payload-preserved'
    $report.phase = 'complete'
    $report.passed = $true
} catch {
    $report.failure = $_.Exception.Message
}
# Write only the bounded test report and a completion marker to the outbox.
[IO.File]::WriteAllText('C:\Results\result.json', ($report | ConvertTo-Json -Depth 4))
[IO.File]::WriteAllText('C:\Results\complete', $case.run)
if (-not $report.passed) { exit 1 }
exit 0
'@

# Host orchestration. Never share a caller-specified directory or the checkout.
function Assert-LocalItem([string]$Path, [bool]$Directory) {
    if ($Path -notmatch '^[A-Za-z]:\\' -or $Path.Substring(2).Contains(':')) {
        throw '只接受本機磁碟上的完整路徑。'
    }
    $drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($Path))
    if ($drive.DriveType -ne [IO.DriveType]::Fixed) { throw '請使用本機固定磁碟。' }
    $part = $drive.Name
    foreach ($name in $Path.Substring(3).Split('\', [StringSplitOptions]::RemoveEmptyEntries)) {
        $part = [IO.Path]::Combine($part, $name)
        $flags = [IO.File]::GetAttributes($part)
        if ($flags -band [IO.FileAttributes]::ReparsePoint) { throw '拒絕使用連結或重新導向的路徑。' }
    }
    if ([IO.Directory]::Exists($Path) -ne $Directory) { throw "路徑類型不符。$Path" }
}

function Invoke-SandboxCli([string[]]$Arguments) {
    $info = [Diagnostics.ProcessStartInfo]::new($wsb)
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    foreach ($argument in $Arguments) { $info.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::Start($info)
    try {
        $stdout = $process.StandardOutput.ReadToEndAsync()
        $stderr = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit($TimeoutSeconds * 1000)) {
            throw "wsb.exe $($Arguments[0]) 逾時。"
        }
        $outputText = $stdout.GetAwaiter().GetResult().Trim()
        $diagnostic = $stderr.GetAwaiter().GetResult().Trim()
        if ($process.ExitCode -ne 0) {
            if (!$diagnostic) { $diagnostic = $outputText }
            $detail = $diagnostic.Substring(0, [Math]::Min(500, $diagnostic.Length))
            throw "wsb.exe $($Arguments[0]) 失敗，代碼 $($process.ExitCode)。$detail"
        }
        return $outputText
    } finally {
        $process.Dispose()
    }
}

function Get-StartedSandboxId([string]$Reply) {
    # Accept a single raw GUID or the start result's explicit ID. Never
    # search a list, a diagnostic or another sandbox for a usable target.
    $candidate = $Reply.Trim()
    $parsed = [Guid]::Empty
    if (-not [Guid]::TryParse($candidate, [ref]$parsed)) {
        $json = $candidate | ConvertFrom-Json -NoEnumerate
        if ($json -is [string]) {
            $candidate = $json
        } else {
            $fields = @($json.PSObject.Properties | Where-Object { $_.Name -in 'Id','SandboxId','Sandbox_Id' })
            if ($json -is [array] -or $fields.Count -ne 1 -or $fields[0].Value -isnot [string]) {
                throw '無法確認這次啟動的 Windows Sandbox 識別碼。'
            }
            $candidate = $fields[0].Value
        }
    }
    if (-not [Guid]::TryParse($candidate, [ref]$parsed) -or $parsed -eq [Guid]::Empty) {
        throw 'Windows Sandbox 未回傳有效的識別碼。'
    }
    return $parsed.ToString('D')
}

$wsb = (Get-Command -Name 'wsb.exe' -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
$blood = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$lab = [IO.Path]::GetFullPath((Join-Path $blood '..\..\.build\blood-lab'))
Assert-LocalItem $lab $true
$manifest = [IO.File]::ReadAllText((Join-Path $blood 'package.blood'))
$match = [regex]::Match($manifest, '(?m)^\s*version:\s*"(\d+\.\d+\.\d+-blood\.\d+)"\s*$')
if (!$match.Success) { throw '無法讀取 Blood 測試版版本。' }
$version = $match.Groups[1].Value
if (!$Installer) { $Installer = Join-Path $blood "out\installers\Loki-Blood-$version-windows-x64-setup.exe" }
$Installer = [IO.Path]::GetFullPath($Installer, $PWD.ProviderPath)
Assert-LocalItem $Installer $false
$metadata = [Diagnostics.FileVersionInfo]::GetVersionInfo($Installer)
if ([IO.Path]::GetExtension($Installer) -ine '.exe' -or $metadata.ProductName -cne 'Loki Blood' -or
    $metadata.ProductVersion -cne $version) {
    throw "請指定版本 $version 的 Loki Blood NSIS 安裝檔。"
}
$hash = (Get-FileHash -LiteralPath $Installer -Algorithm SHA256).Hash
if ($ExpectedSHA256 -and $hash -ine $ExpectedSHA256) { throw '安裝檔 SHA-256 與指定值不符。' }

$run = [Guid]::NewGuid().ToString('N')
$parent = Join-Path $lab 'installer-qa'
[void][IO.Directory]::CreateDirectory($parent)
Assert-LocalItem $parent $true
$runDir = Join-Path $parent $run
$inbox = Join-Path $runDir 'input'
$outbox = Join-Path $runDir 'results'
foreach ($dir in @($runDir, $inbox, $outbox)) {
    [void](New-Item -ItemType Directory -Path $dir -ErrorAction Stop)
    Assert-LocalItem $dir $true
}
$staged = Join-Path $inbox 'setup.exe'
[IO.File]::Copy($Installer, $staged, $false)
if ((Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash -ne $hash) { throw '複製後的安裝檔與原檔不符。' }
$metadataJson = [ordered]@{ run = $run; version = $version; sha256 = $hash } | ConvertTo-Json -Compress
# The BOM lets Windows PowerShell 5.1 read the script consistently.
[IO.File]::WriteAllText((Join-Path $inbox 'guest.ps1'), $guestScript, [Text.UTF8Encoding]::new($true))
[IO.File]::WriteAllText((Join-Path $inbox 'case.json'), $metadataJson)
$config = '<Configuration><Networking>Disable</Networking><vGPU>Disable</vGPU><AudioInput>Disable</AudioInput><VideoInput>Disable</VideoInput><ClipboardRedirection>Disable</ClipboardRedirection><PrinterRedirection>Disable</PrinterRedirection></Configuration>'
$command = 'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy RemoteSigned -File C:\LokiQA\guest.ps1'
$marker = Join-Path $outbox 'complete'
$resultFile = Join-Path $outbox 'result.json'
$ownedId = $null
$execError = $null
Write-Host "驗收結果資料夾 $outbox"
try {
    $startReply = Invoke-SandboxCli -Arguments @('start', '--config', $config, '--raw')
    $ownedId = Get-StartedSandboxId $startReply
    Assert-LocalItem $inbox $true
    $items = @(Get-ChildItem -LiteralPath $inbox -Force)
    if ($items.Count -ne 3) { throw '輸入資料夾不是本次專用的三個檔案。' }
    foreach ($name in 'setup.exe','guest.ps1','case.json') {
        Assert-LocalItem (Join-Path $inbox $name) $false
    }
    $null = Invoke-SandboxCli -Arguments @('share', '--id', $ownedId, '-f', $inbox, '-s', 'C:\LokiQA', '--raw')
    Assert-LocalItem $outbox $true
    if (@(Get-ChildItem -LiteralPath $outbox -Force).Count -ne 0) { throw '結果資料夾必須為空白。' }
    $null = Invoke-SandboxCli -Arguments @('share', '--id', $ownedId, '-f', $outbox, '-s', 'C:\Results', '--allow-write', '--raw')
    # ExistingLogin needs a signed-in disposable guest account on this host.
    Start-Process -FilePath $wsb -ArgumentList 'connect','--id',$ownedId -WindowStyle Hidden
    Start-Sleep -Seconds 9
    $timer = [Diagnostics.Stopwatch]::StartNew()
    try {
        $null = Invoke-SandboxCli -Arguments @('exec', '--id', $ownedId, '-r', 'ExistingLogin', '-c', $command, '--raw')
    } catch {
        # A failed acceptance test can also give exec a nonzero exit status.
        $execError = $_
        if (![IO.File]::Exists($marker)) { throw }
    }
    while (![IO.File]::Exists($marker)) {
        if ($timer.Elapsed.TotalSeconds -ge $TimeoutSeconds) { throw '等候 Sandbox 驗收報告逾時。' }
        Start-Sleep -Milliseconds 250
    }
} finally {
    if ($null -ne $ownedId) {
        $null = Invoke-SandboxCli -Arguments @('stop', '--id', $ownedId, '--raw')
    }
}

# Treat guest files as untrusted data, never executable instructions.
Assert-LocalItem $marker $false
Assert-LocalItem $resultFile $false
if ((Get-Item -LiteralPath $marker).Length -ne 32 -or (Get-Item -LiteralPath $resultFile).Length -gt 65536 -or
    [IO.File]::ReadAllText($marker) -cne $run) { throw 'Sandbox 回傳的測試標記或報告大小不符。' }
$result = [IO.File]::ReadAllText($resultFile) | ConvertFrom-Json
if ($result.run -cne $run -or $result.sha256 -cne $hash -or $result.version -cne $version) {
    throw '驗收紀錄與本次安裝檔不符。'
}
if ($result.passed -isnot [bool] -or !$result.passed -or $result.phase -cne 'complete') {
    throw "Sandbox 驗收失敗，階段 $($result.phase)。$($result.failure) 報告 $resultFile"
}
if ($execError) { throw $execError }
[pscustomobject]@{
    Passed = $true
    Version = $version
    SHA256 = $hash
    Checks = @($result.checks).Count
    Report = $resultFile
}
