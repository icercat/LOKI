# From the Blood checkout, use the unified desktop EXE as both host and relay:
#   .\blood\verify\compat.ps1
# For separate development builds add: -LinkExe ..\.build\blood-lab\link\link.exe
# The same --link command drives each host. No Blood build or installation here.
[CmdletBinding()]
param(
    [string] $HostExe,
    [string] $LinkExe,
    [switch] $Quick
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
$build = (Resolve-Path -LiteralPath (Join-Path $repo '..\.build')).Path
$lab = Join-Path $build 'blood-lab'
if (!$HostExe) { $HostExe = Join-Path $PSScriptRoot '..\out\Loki-Blood.exe' }
if (!$LinkExe) { $LinkExe = $HostExe }
$HostExe = (Resolve-Path -LiteralPath $HostExe).Path
$LinkExe = (Resolve-Path -LiteralPath $LinkExe).Path

# Extract only the Rust workspace and the desktop files needed for Cargo resolution.
$base = git -C $repo rev-parse --verify 'v0.3.24^{commit}'
if ($LASTEXITCODE -ne 0 -or $base -ne '1e2da56f429993330efc51193f86c08d36a26dab') {
    throw 'The local Rust reference must be the original v0.3.24 tag.'
}
$root = [IO.Directory]::CreateDirectory((Join-Path $lab 'compat')).FullName
$scratch = Join-Path $root ('run-' + [Guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $scratch
try {
    $archive = Join-Path $scratch 'base.tar'
    $paths = @('Cargo.toml', 'Cargo.lock', 'crates', 'apps/desktop/src-tauri/Cargo.toml',
               'apps/desktop/src-tauri/build.rs', 'apps/desktop/src-tauri/src/main.rs')
    git -C $repo archive --format=tar -o $archive $base -- @paths
    if ($LASTEXITCODE -ne 0) { throw 'Could not archive v0.3.24.' }
    tar.exe -xf $archive -C $scratch
    if ($LASTEXITCODE -ne 0) { throw 'Could not extract v0.3.24.' }
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'compat.rs') -Destination (Join-Path $scratch 'crates\server\tests\compat.rs')

    # Give Cargo and the embedded host only the Windows build environment. Keep
    # the target cache between runs, with disposable profiles and data per run.
    $cargoHome = Join-Path $build 'cargo'
    $start = [Diagnostics.ProcessStartInfo]::new((Join-Path $cargoHome 'bin\cargo.exe'))
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $scratch
    $flags = if ($Quick) { '--config profile.dev.package.\"*\".opt-level=0' } else { '--release' }
    $start.Arguments = "test --locked --offline -p loki-server --test compat $flags -- --nocapture"
    $vars = $start.EnvironmentVariables
    $vars.Clear()
    foreach ($name in 'SystemRoot','WINDIR','COMSPEC','PATHEXT','ProgramData','ProgramFiles','ProgramFiles(x86)','ProgramW6432','PROCESSOR_ARCHITECTURE') {
        $value = [Environment]::GetEnvironmentVariable($name)
        if ($value) { $vars[$name] = $value }
    }
    foreach ($name in 'TEMP','TMP','USERPROFILE','APPDATA','LOCALAPPDATA') { $vars[$name] = $scratch }
    $vars['PATH'] = "$cargoHome\bin;$env:PATH"
    $vars['CARGO_HOME'] = $cargoHome
    $vars['RUSTUP_HOME'] = Join-Path $build 'rustup'
    $vars['CARGO_TARGET_DIR'] = Join-Path $root 'target'
    $vars['CARGO_BUILD_JOBS'] = '10'
    $vars['CARGO_PROFILE_DEV_DEBUG'] = '0'
    $vars['CARGO_INCREMENTAL'] = '0'
    $vars['VSCMD_SKIP_SENDTELEMETRY'] = '1'
    $vars['LOKI_COMPAT_HOST'] = $HostExe
    $vars['LOKI_COMPAT_LINK'] = $LinkExe
    $cargo = [Diagnostics.Process]::Start($start)
    try {
        $cargo.WaitForExit()
        if ($cargo.ExitCode -ne 0) { throw "compat failed with Cargo exit code $($cargo.ExitCode)" }
    } finally {
        $cargo.Dispose()
    }
} finally {
    # A build tool can briefly keep a file open or finish its own cleanup
    # after cargo exits. Revalidate our disposable directory on every retry.
    for ($attempt = 0; $attempt -lt 6; $attempt++) {
        if (!(Test-Path -LiteralPath $scratch)) { break }
        $dir = Get-Item -LiteralPath $scratch -Force
        if (!$dir.PSIsContainer -or $dir.Parent.FullName -ne $root -or $dir.Name -notmatch '^run-[0-9a-f]{32}$' -or
            ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $dir.FullName -ne [IO.Path]::GetFullPath($scratch)) {
            throw 'Unexpected compatibility scratch path.'
        }
        try {
            Remove-Item -LiteralPath $dir.FullName -Recurse -Force -ErrorAction Stop
            break
        } catch [System.IO.IOException] {
            if ($attempt -eq 5) { throw }
            Start-Sleep -Milliseconds (150 * ($attempt + 1))
        }
    }
}
