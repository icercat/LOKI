#requires -Version 7.2
<#
.SYNOPSIS
  Test and package a prepared Windows 0.3.x desktop release. Run with pwsh -File.
  -PreviousInstaller must match the signed, pinned previous desktop manifest.
  -Sign uses the existing Windows account key only after the isolated tests pass.
  -PublishedRun checks the public GitHub assets against an already signed run.
  This command never tags, pushes, publishes, or changes the installed desktop.
#>
[CmdletBinding(DefaultParameterSetName='Build')]
param(
    [Parameter(Mandatory,ParameterSetName='Build')][string]$PreviousInstaller,
    [Parameter(ParameterSetName='Build')][switch]$Sign,
    [Parameter(ParameterSetName='Build')][switch]$Offline,
    [Parameter(ParameterSetName='Build')][ValidateRange(1,32)][int]$Jobs = 8,
    [Parameter(Mandatory,ParameterSetName='Published')][string]$PublishedRun
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
if (!$IsWindows -or ![Environment]::Is64BitProcess) { throw 'Use Windows x64 PowerShell 7.' }
if ($PSCmdlet.ParameterSetName -eq 'Build') {
    $previousPath = (Resolve-Path -LiteralPath $PreviousInstaller).Path
} else {
    $signed = (Resolve-Path -LiteralPath $PublishedRun).Path
}
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root
$version = (Get-Content apps/desktop/package.json -Raw | ConvertFrom-Json).version
if ($version -notmatch '^0\.3\.([1-9][0-9]*)$') { throw 'Expected a stable 0.3.x version.' }
$previous = '0.3.' + ([int]$Matches[1] - 1)
$name = "Loki_$($version)_x64-setup.exe"
$oldName = "Loki_$($previous)_x64-setup.exe"
if ($PSCmdlet.ParameterSetName -eq 'Published') {
    $state = Get-Content -LiteralPath "$signed/summary.json" -Raw | ConvertFrom-Json
    if ($state.status -ne 'passed' -or $state.version -ne $version -or !$state.hashes.'loki-update.json') {
        throw 'Expected a successful signed run for the checked-out version.'
    }
    $tag = "v$version"
    $refs = git ls-remote https://github.com/icercat/LOKI.git "refs/tags/$tag^{}"
    if ($LASTEXITCODE -or !$refs -or ($refs -split '\s+')[0] -ne $state.commit) { throw 'Public tag mismatch.' }
    $release = gh release view $tag --repo icercat/LOKI --json url,isDraft,isPrerelease,assets | ConvertFrom-Json
    if ($LASTEXITCODE -or $release.isDraft -or $release.isPrerelease -or $release.assets.Count -ne 2) {
        throw 'Missing public stable release or unexpected assets.'
    }
    $check = New-Item -ItemType Directory -Path (Join-Path $signed ('github-' + [guid]::NewGuid().ToString('N')))
    gh release download $tag --repo icercat/LOKI --pattern $name --pattern loki-update.json --dir $check.FullName
    if ($LASTEXITCODE) { throw 'Downloading release assets failed.' }
    foreach ($file in $name,'loki-update.json') {
        $digest = (Get-FileHash -LiteralPath (Join-Path $check.FullName $file)).Hash.ToLowerInvariant()
        if ($digest -ne $state.hashes.$file) { throw "Public asset differs: $file" }
        Write-Output "$file  $digest"
    }
    node tools/sign-update.cjs verify "$check/$name" "$check/loki-update.json"
    if ($LASTEXITCODE) { throw 'Downloaded release signature verification failed.' }
    Write-Output $release.url
    exit 0
}

$run = Join-Path $root "target/verify-desktop/$version-$([guid]::NewGuid().ToString('N'))"
$inputDir = Join-Path $run 'input'
$outputDir = Join-Path $run 'guest'
$null = New-Item -ItemType Directory -Path $inputDir,$outputDir
$installer = Join-Path $run $name
$manifest = Join-Path $run 'loki-update.json'
$env:CARGO_BUILD_JOBS = "$Jobs"
$env:NO_COLOR = '1'
if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
$report = [ordered]@{
    status = 'failed'; version = $version; previous = $previous; commit = $null
    stages = @(); hashes = [ordered]@{}; folder = $run
}
$current = 'preflight'

function Assert-DesktopCheck([bool]$Ok, [string]$Message) {
    if (!$Ok) { throw $Message }
}

function Invoke-DesktopCheck([string]$Step, [string]$Program, [string[]]$Arguments) {
    $script:current = $Step
    $log = Join-Path $run "$Step.log"
    $timer = [Diagnostics.Stopwatch]::StartNew()
    & $Program @Arguments *> $log
    if ($LASTEXITCODE -ne 0) { throw "$Program exited $LASTEXITCODE. See $log" }
    $report.stages += [ordered]@{
        name = $Step; seconds = [math]::Round($timer.Elapsed.TotalSeconds,1)
        tests = @(Select-String -LiteralPath $log -Pattern 'test result: ok\.|^\s+Tests\s+\d+ passed' |
            ForEach-Object { $_.Line.Trim() })
    }
}

function Assert-SourceState {
    $sha = git rev-parse HEAD
    Assert-DesktopCheck ($LASTEXITCODE -eq 0 -and $sha -eq $report.commit) 'The checkout changed during verification.'
    $changes = git status --porcelain --untracked-files=all -- Cargo.toml Cargo.lock package.json pnpm-lock.yaml apps crates tools/sign-update.cjs tools/obs
    Assert-DesktopCheck ($LASTEXITCODE -eq 0 -and !$changes) "Unexpected changes to release inputs: $changes"
}

function Test-DesktopInputs {
    $report.commit = git rev-parse HEAD
    Assert-DesktopCheck ($LASTEXITCODE -eq 0) 'Not a Git checkout.'
    Assert-SourceState
    foreach ($tool in 'node','pnpm','cargo','wsb.exe') { $null = Get-Command $tool }
    $meta = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
    Assert-DesktopCheck ($LASTEXITCODE -eq 0) 'Invalid Cargo workspace.'
    $packages = @($meta.packages | Where-Object { $_.name -like 'loki-*' })
    Assert-DesktopCheck ($packages.Count -gt 0 -and !($packages | Where-Object version -ne $version)) 'Workspace versions differ.'
    $demo = Get-Content apps/desktop/demo/host.ts -Raw
    Assert-DesktopCheck ($demo.Contains('version: "' + $version + '"')) 'Demo version differs.'
    $pin = Get-Content crates/helpers/src/update/previous-desktop.json -Raw | ConvertFrom-Json
    $payload = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($pin.payload)) | ConvertFrom-Json
    Assert-DesktopCheck ($payload.version -eq $previous -and $payload.desktop.name -ceq $oldName) 'Wrong recovery baseline.'
    Assert-DesktopCheck ((Get-FileHash -LiteralPath $previousPath).Hash -eq $payload.desktop.sha256) 'Previous installer hash mismatch.'
    Copy-Item -LiteralPath $previousPath -Destination (Join-Path $inputDir $oldName)
    Assert-DesktopCheck ((Get-FileHash -LiteralPath (Join-Path $inputDir $oldName)).Hash -eq $payload.desktop.sha256) 'Previous installer copy mismatch.'
}

function Build-Desktop {
    Invoke-DesktopCheck 'format' cargo @('fmt','--all','--check')
    Invoke-DesktopCheck 'types' pnpm @('--dir','apps/desktop','typecheck')
    Invoke-DesktopCheck 'web' pnpm @('--dir','apps/desktop','test',('--maxWorkers=' + [math]::Min(6,$Jobs)))
    Invoke-DesktopCheck 'demo' pnpm @('--dir','apps/desktop','demo:build')
    # No standalone feature. The embedded host is tested as a library.
    Invoke-DesktopCheck 'lint' cargo @('clippy','--locked','--workspace','--all-targets','--','-D','warnings')
    $threads = '--test-threads=' + [math]::Min(5,$Jobs)
    Invoke-DesktopCheck 'libraries' cargo @('test','--workspace','--locked','--lib','--',$threads)
    Invoke-DesktopCheck 'desktop' cargo @('test','--locked','-p','loki-desktop','--bin','loki-desktop','--',$threads)
    foreach ($suite in 'pinned_recovery_package_is_never_a_normal_update','only_the_reviewed_baseline_can_be_restored') {
        $hits = Select-String -LiteralPath "$run/libraries.log","$run/desktop.log" -SimpleMatch "$suite ... ok"
        Assert-DesktopCheck ([bool]$hits) "Missing recovery check: $suite"
    }
    # Find the exact binary from Cargo, never guess by mtime or an old hash.
    Invoke-DesktopCheck 'socket-build' cargo @('test','--locked','-p','loki-server','--test','socket','--no-run','--message-format=json')
    $binaries = @(foreach ($line in [IO.File]::ReadLines("$run/socket-build.log")) {
        if (!$line.StartsWith('{') -or !$line.Contains('"executable":')) { continue }
        $event = $line | ConvertFrom-Json
        if ($event.reason -eq 'compiler-artifact' -and $event.target.name -eq 'socket' -and
            $event.target.kind -contains 'test' -and $event.executable) { $event.executable }
    })
    Assert-DesktopCheck ($binaries.Count -eq 1) 'Missing or ambiguous socket test binary.'
    Copy-Item -LiteralPath $binaries[0] -Destination "$inputDir/socket.exe"
    $crt = Join-Path $env:SystemRoot 'System32\vcruntime140.dll'
    $signature = Get-AuthenticodeSignature -LiteralPath $crt
    Assert-DesktopCheck ($signature.Status -eq 'Valid' -and $signature.SignerCertificate.Subject -match 'Microsoft') 'Cannot verify the test runtime.'
    Copy-Item -LiteralPath $crt -Destination $inputDir
    Assert-SourceState
    $started = [DateTime]::UtcNow
    Invoke-DesktopCheck 'bundle' pnpm @('--dir','apps/desktop','tauri','build','--bundles','nsis','--','--locked')
    $release = Join-Path $root 'target/release'
    $setup = Join-Path $release "bundle/nsis/$name"
    foreach ($path in $setup, "$release/loki-desktop.exe") {
        $item = Get-Item -LiteralPath $path
        Assert-DesktopCheck ($item.VersionInfo.ProductVersion -eq $version) "Wrong executable version: $path"
    }
    Assert-DesktopCheck ((Get-Item -LiteralPath $setup).LastWriteTimeUtc -ge $started.AddSeconds(-2)) 'Stale installer.'
    Copy-Item -LiteralPath $setup -Destination $installer
    Copy-Item -LiteralPath $installer -Destination $inputDir
    $report.hashes[$name] = (Get-FileHash -LiteralPath $installer).Hash.ToLowerInvariant()
    Assert-DesktopCheck ((Get-FileHash -LiteralPath "$inputDir/$name").Hash -eq $report.hashes[$name]) 'Installer copy mismatch.'
}

function Invoke-GuestCheck([string]$Step, [string]$Command) {
    $script:current = $Step
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $log = Join-Path $run "$Step.log"
    $result = wsb.exe exec --id $guestId -r ExistingLogin -c $Command --raw 2> $log
    $code = $LASTEXITCODE
    $result | Add-Content -LiteralPath $log
    if ($code -ne 0 -or !$result -or ($result | ConvertFrom-Json).ExitCode -ne 0) {
        throw "Sandbox command failed. See $log and $outputDir."
    }
    $report.stages += [ordered]@{name=$Step; seconds=[math]::Round($timer.Elapsed.TotalSeconds,1)}
}

# Run only literal test steps in a disposable offline guest. Never run an
# installer, inspect the user's application data or stop a host desktop here.
function Invoke-GuestProbe([string]$Step, [string]$Body) {
    $prelude = @'
$ErrorActionPreference='Stop';
if ($env:USERNAME -ne 'WDAGUtilityAccount') { throw 'Sandbox account required' };
$dir='C:\LokiTest'; $env:LOKI_DATA_DIR=$dir;
$key='HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Loki';
$exe=Join-Path $env:LOCALAPPDATA 'Loki\loki-desktop.exe';
$out='C:\Results';
'@
    $code = ($prelude + 'try { ' + $Body + ' } catch { $_ | Out-File C:\Results\error.txt; exit 1 }') -replace '\r?\n',' '
    Assert-DesktopCheck (!$code.Contains('"')) 'Unexpected double quote in sandbox command.'
    Invoke-GuestCheck $Step ('powershell.exe -NoProfile -NonInteractive -WindowStyle Hidden -Command "' + $code + '"')
}

function Test-GuestDesktop([string]$Label, [string]$Expected) {
    $probe = @'
$label='LABEL'; $expected='VERSION';
$pref=Get-Content C:\LokiTest\app.json -Raw|ConvertFrom-Json;
if($pref.theme -ne 'frostey-rabbit'){throw 'Theme changed'};
& $exe status --versions | Out-File (Join-Path $out ($label+'-versions.txt'));
if ($LASTEXITCODE) { throw 'Cannot read host versions' };
& $exe memory list | Out-File (Join-Path $out ($label+'-memory.txt'));
if ($LASTEXITCODE) { throw 'Cannot read test memory' };
$runtime=Get-ChildItem 'C:\Program Files (x86)\Microsoft\EdgeWebView\Application\*\msedgewebview2.exe'|Select-Object -First 1;
if ($runtime) { $env:WEBVIEW2_BROWSER_EXECUTABLE_FOLDER=$runtime.DirectoryName };
$app=Start-Process -FilePath $exe -WindowStyle Hidden -PassThru;
try {
    for($i=0;$i -lt 40;$i++){
        Start-Sleep -Seconds 1; $app.Refresh(); $r=Get-ItemProperty $key;
        if ($app.HasExited) { throw 'App exited during startup' };
        if ($i -gt 3 -and $app.Responding -and $app.MainWindowTitle -and $r.LokiLastGood -eq $expected -and $r.LokiHealth -eq 'ok' -and (Test-Path C:\LokiTest\obs\sheet.png)){break}
    };
    $hash=(Get-FileHash C:\LokiTest\obs\sheet.png).Hash;
    @{title=$app.MainWindowTitle;responding=$app.Responding;health=$r.LokiHealth;version=$r.DisplayVersion;good=$r.LokiLastGood;sheet=$hash} |
        ConvertTo-Json | Set-Content (Join-Path $out ($label+'.json'))
} finally {
    if (!$app.HasExited){ $app.Kill(); $app.WaitForExit() }; Start-Sleep -Seconds 1
};
if ($label -in 'upgrade','final') {
    & $exe --recovery-status | Out-File (Join-Path $out ($label+'-recovery.json')) -Encoding utf8;
    if ($LASTEXITCODE) { throw 'Incompatible recovery profile' }
}
'@
    Invoke-GuestProbe $Label ($probe.Replace('LABEL',$Label).Replace('VERSION',$Expected))
    $v = Get-Content "$outputDir/$Label-versions.txt" -Raw | ConvertFrom-Json
    $app = Get-Content "$outputDir/$Label.json" -Raw | ConvertFrom-Json
    $marker = Get-Content "$outputDir/$Label-memory.txt" -Raw
    Assert-DesktopCheck ($v.client -eq $Expected -and $v.server -eq $Expected) "Client/host version mismatch: $Label"
    Assert-DesktopCheck ($app.version -eq $Expected -and $app.good -eq $Expected -and $app.health -eq 'ok' -and $app.responding -and $app.title -eq 'Loki') "Unhealthy desktop: $Label"
    Assert-DesktopCheck ($marker -match 'LokiTest-kiwi' -and $app.sheet -eq $rabbit) "Missing test memory or incorrect OBS sheet: $Label"
    if ($Expected -eq $version) {
        $state = Get-Content "$outputDir/$Label-recovery.json" -Raw | ConvertFrom-Json
        Assert-DesktopCheck ($state.compatible -and $state.startup.healthy -and $state.startup.previous -eq $previous) 'Recovery check failed.'
    }
}

function Test-OfflineDesktop {
    $script:current = 'sandbox-start'
    $guestId = [guid]::NewGuid().ToString()
    $guestId | Set-Content "$run/guest-id.txt"
    $rabbit = (Get-FileHash apps/desktop/src/avatar/forms/rabbit-sheet.png).Hash
    $cfg = @"
<Configuration><Networking>Disable</Networking><VGpu>Disable</VGpu><ClipboardRedirection>Disable</ClipboardRedirection>
<MappedFolders>
<MappedFolder><HostFolder>$([Security.SecurityElement]::Escape($inputDir))</HostFolder><SandboxFolder>C:\LokiInput</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>
<MappedFolder><HostFolder>$([Security.SecurityElement]::Escape($outputDir))</HostFolder><SandboxFolder>C:\Results</SandboxFolder><ReadOnly>false</ReadOnly></MappedFolder>
</MappedFolders></Configuration>
"@
    wsb.exe start --id $guestId --config $cfg --raw *> "$run/sandbox-start.log"
    Assert-DesktopCheck ($LASTEXITCODE -eq 0) 'Windows Sandbox failed to start.'
    try {
        Start-Process -FilePath (Get-Command wsb.exe).Source -ArgumentList @('connect','--id',$guestId) -WindowStyle Hidden
        for ($attempt=1; $attempt -le 8; $attempt++) {
            Start-Sleep -Seconds 4
            $ready = wsb.exe exec --id $guestId -r ExistingLogin -c 'whoami.exe' --raw 2>> "$run/sandbox-start.log"
            if ($LASTEXITCODE -eq 0 -and $ready -and ($ready | ConvertFrom-Json).ExitCode -eq 0) { break }
        }
        Assert-DesktopCheck ($attempt -le 8) 'No sandbox login session.'
        Invoke-GuestProbe 'socket' @'
$info=New-Object System.Diagnostics.ProcessStartInfo;
$info.FileName='C:\LokiInput\socket.exe'; $info.Arguments='--test-threads=1';
$info.UseShellExecute=$false; $info.CreateNoWindow=$true;
$info.RedirectStandardOutput=$true; $info.RedirectStandardError=$true;
$p=[Diagnostics.Process]::Start($info);
try {
    $stdout=$p.StandardOutput.ReadToEndAsync(); $stderr=$p.StandardError.ReadToEndAsync();
    if(!$p.WaitForExit(150000)){ $p.Kill(); throw 'Socket tests timed out' };
    [IO.File]::WriteAllText('C:\Results\socket.log',$stdout.GetAwaiter().GetResult());
    [IO.File]::WriteAllText('C:\Results\socket.err',$stderr.GetAwaiter().GetResult());
    if($p.ExitCode -ne 0){throw ('Socket tests exited with '+$p.ExitCode)}
} finally { $p.Dispose() }
'@
        $socket = Select-String -LiteralPath "$outputDir/socket.log" -Pattern '^test result: ok\. [1-9]\d* passed; 0 failed'
        Assert-DesktopCheck ([bool]$socket) 'No successful socket test summary.'
        $report.socket = $socket.Line.Trim()
        Invoke-GuestCheck 'install' "C:\LokiInput\$oldName /S /UPDATE"
        Invoke-GuestProbe 'fixture' @'
$null=New-Item -ItemType Directory -Path C:\LokiTest\obs -Force;
@{mode='embedded';theme='frostey-rabbit';avatar=@{shown=$true;size=150;roams=$false}}|ConvertTo-Json|Set-Content C:\LokiTest\app.json -Encoding ASCII;
'{}'|Set-Content C:\LokiTest\obs\avatar.json -Encoding ASCII;
'The test marker is LokiTest-kiwi.'|Set-Content C:\LokiTest\example.txt -Encoding ASCII;
& $exe memory import C:\LokiTest\example.txt | Out-File C:\Results\seed.txt;
if($LASTEXITCODE){throw 'Test data import failed'}
'@
        Test-GuestDesktop 'baseline' $previous
        Invoke-GuestCheck 'install-current' "C:\LokiInput\$name /S /UPDATE"
        Test-GuestDesktop 'upgrade' $version
        Invoke-GuestCheck 'restore-previous' "C:\LokiInput\$oldName /S /UPDATE"
        Test-GuestDesktop 'previous' $previous
        Invoke-GuestCheck 'reinstall' "C:\LokiInput\$name /S /UPDATE"
        Test-GuestDesktop 'final' $version
    } finally {
        wsb.exe stop --id $guestId --raw *> "$run/sandbox-stop.log"
        Assert-DesktopCheck ($LASTEXITCODE -eq 0) "Check sandbox cleanup for $guestId."
    }
}

try {
    Test-DesktopInputs
    Build-Desktop
    Test-OfflineDesktop
    $current = 'final-check'
    Assert-SourceState
    Assert-DesktopCheck ((Get-FileHash -LiteralPath $installer).Hash -eq $report.hashes[$name]) 'Installer changed.'
    if ($Sign) {
        Invoke-DesktopCheck 'sign' node @('tools/sign-update.cjs','sign',$installer,$manifest)
        Invoke-DesktopCheck 'verify' node @('tools/sign-update.cjs','verify',$installer,$manifest)
        $report.hashes['loki-update.json'] = (Get-FileHash -LiteralPath $manifest).Hash.ToLowerInvariant()
    }
    $report.status = 'passed'
} catch {
    $report.failedStage = $current
    $report.problem = $_.Exception.Message
    $report.location = $_.InvocationInfo.PositionMessage
} finally {
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath "$run/summary.json" -Encoding utf8
    Write-Output ("{0} | Loki {1} | {2} stages | {3}\summary.json" -f $report.status,$version,$report.stages.Count,$run)
}
if ($report.status -ne 'passed') {
    Write-Error "$current failed. $($report.problem)"
    exit 1
}
