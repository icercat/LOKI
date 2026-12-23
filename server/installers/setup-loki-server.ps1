#requires -Version 5.1
<#
.SYNOPSIS
  Installs and prepares Loki Server v0.1 on Windows, excluding Ollama.

.DESCRIPTION
  Run from an elevated PowerShell window. The script is designed to be
  re-runnable: existing directories, packages, project files, database role,
  and database are detected or updated instead of blindly recreated.

.EXAMPLE
  Set-ExecutionPolicy -Scope Process Bypass
  .\setup-loki-server.ps1

.EXAMPLE
  .\setup-loki-server.ps1 -LokiRoot E:\Loki -SkipPostgreSQL
#>

[CmdletBinding()]
param(
    [ValidateNotNullOrEmpty()]
    [string]$LokiRoot = "D:\Loki",

    [ValidateRange(1024, 65535)]
    [int]$LokiPort = 8765,

    [ValidateSet("17", "18")]
    [string]$PostgresMajor = "18",

    [switch]$SkipPostgreSQL,
    [switch]$SkipFirewall
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

function Write-Step([string]$Message) {
    Write-Host "`n==> $Message" -ForegroundColor Cyan
}

function Refresh-ProcessPath {
    $machinePath = [Environment]::GetEnvironmentVariable("Path", "Machine")
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $env:Path = "$machinePath;$userPath"
}

function Test-Administrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]::new($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Install-WingetPackage {
    param(
        [Parameter(Mandatory)][string]$Id,
        [switch]$Interactive
    )

    $installed = winget list --id $Id -e --accept-source-agreements 2>$null |
        Select-String -SimpleMatch $Id
    if ($installed) {
        Write-Host "$Id is already installed." -ForegroundColor DarkGray
        return
    }

    $arguments = @(
        "install", "--id", $Id, "-e", "--source", "winget",
        "--accept-source-agreements", "--accept-package-agreements"
    )
    if ($Interactive) { $arguments += "--interactive" } else { $arguments += "--silent" }

    & winget @arguments
    if ($LASTEXITCODE -ne 0) {
        throw "winget failed while installing $Id (exit code $LASTEXITCODE)."
    }
}

function ConvertTo-PlainText([Security.SecureString]$SecureValue) {
    $ptr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($SecureValue)
    try {
        return [Runtime.InteropServices.Marshal]::PtrToStringBSTR($ptr)
    } finally {
        [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($ptr)
    }
}

function Escape-SqlLiteral([string]$Value) {
    return $Value.Replace("'", "''")
}

function Find-PsqlExecutable {
    param([Parameter(Mandatory)][string]$MajorVersion)

    $command = Get-Command psql.exe -ErrorAction SilentlyContinue
    if ($command -and (Test-Path $command.Source)) { return $command.Source }

    # PostgreSQL's Windows installer records its actual base directory here,
    # including when the user selects a non-system drive.
    $registryRoots = @(
        "HKLM:\SOFTWARE\PostgreSQL\Installations",
        "HKLM:\SOFTWARE\WOW6432Node\PostgreSQL\Installations"
    )
    foreach ($registryRoot in $registryRoots) {
        if (-not (Test-Path $registryRoot)) { continue }
        foreach ($installation in Get-ChildItem $registryRoot -ErrorAction SilentlyContinue) {
            $properties = Get-ItemProperty $installation.PSPath -ErrorAction SilentlyContinue
            foreach ($propertyName in @("Base Directory", "BaseDirectory")) {
                $baseDirectory = $properties.$propertyName
                if ($baseDirectory) {
                    $candidate = Join-Path $baseDirectory "bin\psql.exe"
                    if (Test-Path $candidate) { return $candidate }
                }
            }
        }
    }

    # A running PostgreSQL service contains the absolute path to pg_ctl.exe.
    # psql.exe is installed in the same bin directory.
    $services = Get-CimInstance Win32_Service -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -like "postgresql*" -or $_.DisplayName -like "postgresql*" }
    foreach ($service in $services) {
        if ($service.PathName -match '^\s*"?([^\"]*\\pg_ctl\.exe)"?') {
            $candidate = Join-Path (Split-Path $Matches[1] -Parent) "psql.exe"
            if (Test-Path $candidate) { return $candidate }
        }
    }

    # Final bounded search: common PostgreSQL roots on each fixed drive.
    foreach ($drive in Get-CimInstance Win32_LogicalDisk -Filter "DriveType=3" -ErrorAction SilentlyContinue) {
        $driveRoot = $drive.DeviceID + "\"
        $roots = @(
            (Join-Path $driveRoot "PostgreSQL"),
            (Join-Path $driveRoot "Program Files\PostgreSQL"),
            (Join-Path $driveRoot "Program Files (x86)\PostgreSQL")
        )
        foreach ($root in $roots) {
            if (-not (Test-Path $root)) { continue }

            $preferred = Join-Path $root "$MajorVersion\bin\psql.exe"
            if (Test-Path $preferred) { return $preferred }

            $found = Get-ChildItem $root -Filter psql.exe -File -Recurse -ErrorAction SilentlyContinue |
                Select-Object -First 1 -ExpandProperty FullName
            if ($found) { return $found }
        }
    }

    return $null
}

if (-not (Test-Administrator)) {
    throw "Open PowerShell as Administrator, then run this script again."
}

if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
    throw "winget was not found. Install/update Microsoft App Installer first."
}

$serverRoot = Join-Path $LokiRoot "server"
$logRoot = Join-Path $LokiRoot "logs"
$envFile = Join-Path $serverRoot ".env"
$transcriptPath = Join-Path $env:TEMP ("loki-setup-{0}.log" -f (Get-Date -Format "yyyyMMdd-HHmmss"))
Start-Transcript -Path $transcriptPath | Out-Null

try {
    Write-Host "Loki Server v0.1 setup (Ollama excluded)" -ForegroundColor Green
    Write-Host "Install root: $LokiRoot"

    Write-Step "Creating Loki directories"
    @("server", "data", "models", "logs", "backups") | ForEach-Object {
        New-Item -ItemType Directory -Force -Path (Join-Path $LokiRoot $_) | Out-Null
    }

    Write-Step "Installing Git and uv"
    Install-WingetPackage -Id "Git.Git"
    Install-WingetPackage -Id "astral-sh.uv"
    Refresh-ProcessPath

    if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
        throw "Git was installed but is not available on PATH. Restart PowerShell and rerun the script."
    }
    if (-not (Get-Command uv -ErrorAction SilentlyContinue)) {
        throw "uv was installed but is not available on PATH. Restart PowerShell and rerun the script."
    }

    Write-Step "Installing managed Python 3.12"
    & uv python install 3.12
    if ($LASTEXITCODE -ne 0) { throw "uv could not install Python 3.12." }

    $databaseUrl = "postgresql+asyncpg://loki_app:CHANGE_ME@127.0.0.1:5432/loki"
    $appPassword = $null
    if (Test-Path $envFile) {
        $existingEnv = Get-Content $envFile -Raw
        if ($existingEnv -match '(?m)^LOKI_DATABASE_URL=postgresql\+asyncpg://loki_app:([^@\r\n]+)@127\.0\.0\.1:5432/loki\s*$') {
            $appPassword = $Matches[1]
        }
    }

    if (-not $SkipPostgreSQL) {
        Write-Step "Installing PostgreSQL $PostgresMajor"
        Write-Host "The PostgreSQL installer may open. Keep port 5432 and remember the postgres password." -ForegroundColor Yellow
        Install-WingetPackage -Id "PostgreSQL.PostgreSQL.$PostgresMajor" -Interactive
        Refresh-ProcessPath

        $psql = Find-PsqlExecutable -MajorVersion $PostgresMajor
        if (-not $psql) {
            throw "PostgreSQL appears installed, but psql.exe could not be located. In pgAdmin, check the server version and installation directory, then rerun with -PostgresMajor 17 or 18."
        }
        Write-Host "Found psql: $psql" -ForegroundColor DarkGray

        Write-Step "Creating the Loki database and application role"
        $postgresSecure = Read-Host "Enter the postgres administrator password" -AsSecureString
        $postgresPassword = ConvertTo-PlainText $postgresSecure
        if (-not $appPassword) {
            $appPassword = (& uv run --python 3.12 python -c "import secrets; print(secrets.token_urlsafe(36))").Trim()
        }
        $escapedAppPassword = Escape-SqlLiteral $appPassword

        $env:PGPASSWORD = $postgresPassword
        try {
            $roleExists = & $psql -h 127.0.0.1 -p 5432 -U postgres -d postgres -tAc `
                "SELECT 1 FROM pg_roles WHERE rolname='loki_app'"
            if ($LASTEXITCODE -ne 0) { throw "Could not authenticate to PostgreSQL." }

            # psql emits no object at all when SELECT returns zero rows.
            # Array containment remains safe for $null, one row, or many rows.
            if (@($roleExists) -contains "1") {
                & $psql -h 127.0.0.1 -p 5432 -U postgres -d postgres -v ON_ERROR_STOP=1 -c `
                    "ALTER ROLE loki_app WITH LOGIN PASSWORD '$escapedAppPassword';"
            } else {
                & $psql -h 127.0.0.1 -p 5432 -U postgres -d postgres -v ON_ERROR_STOP=1 -c `
                    "CREATE ROLE loki_app WITH LOGIN PASSWORD '$escapedAppPassword';"
            }
            if ($LASTEXITCODE -ne 0) { throw "Could not create/update loki_app." }

            $dbExists = & $psql -h 127.0.0.1 -p 5432 -U postgres -d postgres -tAc `
                "SELECT 1 FROM pg_database WHERE datname='loki'"
            if (-not (@($dbExists) -contains "1")) {
                & $psql -h 127.0.0.1 -p 5432 -U postgres -d postgres -v ON_ERROR_STOP=1 -c `
                    "CREATE DATABASE loki OWNER loki_app ENCODING 'UTF8';"
                if ($LASTEXITCODE -ne 0) { throw "Could not create the loki database." }
            }
        } finally {
            Remove-Item Env:\PGPASSWORD -ErrorAction SilentlyContinue
            $postgresPassword = $null
        }
        $databaseUrl = "postgresql+asyncpg://loki_app:$appPassword@127.0.0.1:5432/loki"
    }

    Write-Step "Initializing the Python project"
    Push-Location $serverRoot
    try {
        if (-not (Test-Path "pyproject.toml")) {
            & uv init --python 3.12 --name loki-server
            if ($LASTEXITCODE -ne 0) { throw "uv init failed." }
        }

        & uv add fastapi "uvicorn[standard]" websockets httpx pydantic-settings `
            sqlalchemy asyncpg alembic pyjwt cryptography orjson structlog tenacity psutil pyyaml
        if ($LASTEXITCODE -ne 0) { throw "Installing runtime dependencies failed." }

        & uv add --dev pytest pytest-asyncio ruff
        if ($LASTEXITCODE -ne 0) { throw "Installing development dependencies failed." }
    } finally {
        Pop-Location
    }

    Write-Step "Creating the server directory layout"
    $directories = @(
        "src\loki\api", "src\loki\gateway", "src\loki\agent",
        "src\loki\events", "src\loki\devices", "src\loki\inference",
        "src\loki\memory", "src\loki\stream", "src\loki\db",
        "migrations", "config", "tests"
    )
    foreach ($directory in $directories) {
        New-Item -ItemType Directory -Force -Path (Join-Path $serverRoot $directory) | Out-Null
    }

    Get-ChildItem (Join-Path $serverRoot "src\loki") -Directory -Recurse | ForEach-Object {
        $initFile = Join-Path $_.FullName "__init__.py"
        if (-not (Test-Path $initFile)) { New-Item -ItemType File -Path $initFile | Out-Null }
    }
    $rootInit = Join-Path $serverRoot "src\loki\__init__.py"
    if (-not (Test-Path $rootInit)) { New-Item -ItemType File -Path $rootInit | Out-Null }

    if (-not (Test-Path $envFile)) {
        $tokenSecret = (& uv run --python 3.12 python -c "import secrets; print(secrets.token_urlsafe(48))").Trim()
        @"
LOKI_ENV=development
LOKI_HOST=0.0.0.0
LOKI_PORT=$LokiPort
OLLAMA_BASE_URL=http://127.0.0.1:11434
LOKI_FAST_MODEL=qwen3.5:9b
LOKI_REASONING_MODEL=gpt-oss:20b
LOKI_DATABASE_URL=$databaseUrl
LOKI_DEVICE_TOKEN_SECRET=$tokenSecret
"@ | Set-Content -Path $envFile -Encoding UTF8
    }

    $gitignore = Join-Path $serverRoot ".gitignore"
    @"
.env
.venv/
__pycache__/
*.py[cod]
.pytest_cache/
.ruff_cache/
logs/
"@ | Set-Content -Path $gitignore -Encoding UTF8

    if (-not $SkipFirewall) {
        Write-Step "Restricting the Loki API firewall rule to the local subnet"
        $ruleName = "Loki Server API - LAN"
        Get-NetFirewallRule -DisplayName $ruleName -ErrorAction SilentlyContinue |
            Remove-NetFirewallRule
        New-NetFirewallRule -DisplayName $ruleName -Direction Inbound -Protocol TCP `
            -LocalPort $LokiPort -Action Allow -RemoteAddress LocalSubnet -Profile Private | Out-Null
    }

    Write-Step "Verifying installed components"
    & git --version
    & uv --version
    & uv python find 3.12
    if (-not $SkipPostgreSQL) {
        & $psql --version
    }

    Write-Host "`nLoki Server setup completed." -ForegroundColor Green
    Write-Host "Project: $serverRoot"
    Write-Host "Environment: $envFile"
    Write-Host "Ollama was not installed or changed."
    Write-Host "Setup log: $transcriptPath"
} catch {
    Write-Host "`nSetup failed: $($_.Exception.Message)" -ForegroundColor Red
    Write-Host "Log: $transcriptPath" -ForegroundColor Yellow
    throw
} finally {
    Stop-Transcript -ErrorAction SilentlyContinue | Out-Null
}
