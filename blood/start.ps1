#requires -Version 7.0
# Configure this child process only. Neither a URL nor a device token goes in the command line of Loki.
[CmdletBinding(DefaultParameterSetName = 'Local')]
param(
    [Parameter(ParameterSetName='Local')]
    [string]$Model,
    [Parameter(ParameterSetName='Local')]
    [string]$ShareAddress,
    [Parameter(ParameterSetName='Local')]
    [ValidateRange(1024,65535)]
    [int]$SharePort = 25684,
    [Parameter(ParameterSetName='Local')]
    [ValidateRange(1,65535)]
    [int]$Port = 11434,
    [Parameter(Mandatory,ParameterSetName='Paired')]
    [string]$Server,
    [ValidateSet('Main','Quick','Pet')]
    [string]$Window = 'Main',
    [switch]$Classic,
    [switch]$Still,
    [switch]$Smoke
)
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot 'out\Loki-Blood.exe')).Path
$start = [Diagnostics.ProcessStartInfo]::new($exe)
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.WorkingDirectory = $PSScriptRoot
$vars = $start.Environment
$vars['LOKI_BLOOD_HOME'] = Join-Path $PSScriptRoot 'profiles\blood'
foreach ($name in 'LOKI_BLOOD_TOKEN','LOKI_BLOOD_URL','LOKI_BLOOD_MODEL','LOKI_BLOOD_PORT') {
    [void]$vars.Remove($name)
}
if ($PSCmdlet.ParameterSetName -eq 'Paired') {
    if ($Server -notmatch '^ws://(?:localhost|[0-9.]+|\[[0-9a-fA-F:]+\]):\d+/v1/ws$') {
        throw '請指定完整的 ws://主機IP:通訊埠/v1/ws 位址。'
    }
    $vars['LOKI_BLOOD_URL'] = $Server
    $vars['LOKI_BLOOD_TOKEN'] = Read-Host -MaskInput -Prompt '輸入這台裝置的配對權杖（僅本次使用）'
    if ([string]::IsNullOrWhiteSpace($vars['LOKI_BLOOD_TOKEN'])) { throw '已取消，未提供配對權杖。' }
} else {
    if ($PSBoundParameters.ContainsKey('Port')) { $vars['LOKI_BLOOD_PORT'] = [string]$Port }
    if ($Model) { $vars['LOKI_BLOOD_MODEL'] = $Model }
}
if ($ShareAddress) {
    if ($Smoke -or $Window -ne 'Main') { throw '只有主視窗可明確啟用分享。' }
    if ($ShareAddress -notmatch '^([0-9]{1,3}\.){3}[0-9]{1,3}
    $start.ArgumentList.Add($(if ($Smoke) { '--pet-smoke' } else { '--pet' }))
    if ($Classic) { $start.ArgumentList.Add('--pet-classic') }
    if ($Still) { $start.ArgumentList.Add('--pet-reduced-motion') }
} elseif ($Window -eq 'Quick') {
    $start.ArgumentList.Add($(if ($Smoke) { '--quick-smoke' } else { '--quick' }))
} elseif ($Smoke) {
    $start.ArgumentList.Add('--smoke')
}
if ($Smoke) {
    $start.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
    if ($PSCmdlet.ParameterSetName -eq 'Local') {
        $vars['LOKI_BLOOD_HOME'] = Join-Path $PSScriptRoot 'profiles\smoke'
        $vars['LOKI_BLOOD_PORT'] = '1'
    }
}
try {
    $app = [Diagnostics.Process]::Start($start)
} finally {
    [void]$vars.Remove('LOKI_BLOOD_TOKEN')
}
try {
    if ($Smoke) {
        if (!$app.WaitForExit(12000)) {
            $app.Kill($true)
            throw '桌面啟動逾時。'
        }
        if ($app.ExitCode) { throw "桌面測試失敗，代碼 $($app.ExitCode)" }
        'Loki Blood desktop startup OK'
    }
} finally {
    $app.Dispose()
}) { throw '請使用主機上的私人 IPv4 位址。' }
    $start.ArgumentList.Add('--share')
    $start.ArgumentList.Add($ShareAddress)
    $start.ArgumentList.Add([string]$SharePort)
} elseif ($Window -eq 'Pet') {
    $start.ArgumentList.Add($(if ($Smoke) { '--pet-smoke' } else { '--pet' }))
    if ($Classic) { $start.ArgumentList.Add('--pet-classic') }
    if ($Still) { $start.ArgumentList.Add('--pet-reduced-motion') }
} elseif ($Window -eq 'Quick') {
    $start.ArgumentList.Add($(if ($Smoke) { '--quick-smoke' } else { '--quick' }))
} elseif ($Smoke) {
    $start.ArgumentList.Add('--smoke')
}
if ($Smoke) {
    $start.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
    if ($PSCmdlet.ParameterSetName -eq 'Local') {
        $vars['LOKI_BLOOD_HOME'] = Join-Path $PSScriptRoot 'profiles\smoke'
        $vars['LOKI_BLOOD_PORT'] = '1'
    }
}
try {
    $app = [Diagnostics.Process]::Start($start)
} finally {
    [void]$vars.Remove('LOKI_BLOOD_TOKEN')
}
try {
    if ($Smoke) {
        if (!$app.WaitForExit(12000)) {
            $app.Kill($true)
            throw '桌面啟動逾時。'
        }
        if ($app.ExitCode) { throw "桌面測試失敗，代碼 $($app.ExitCode)" }
        'Loki Blood desktop startup OK'
    }
} finally {
    $app.Dispose()
}
