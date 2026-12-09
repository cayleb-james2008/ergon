<#
.SYNOPSIS
    Installs Ergon on Windows as either an Employee Desktop/Phone Agent or a Company Host / Management Box.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\install-windows.ps1 -Role employee -DesktopShortcut
    powershell -ExecutionPolicy Bypass -File .\install-windows.ps1 -Role host -PhoneAccess -DesktopShortcut
    powershell -ExecutionPolicy Bypass -File .\install-windows.ps1 -Role employee -HubUrl http://10.0.2.2:18411 -PairToken ergd_... -DesktopShortcut
#>
[CmdletBinding()]
param(
    [string]$BinaryPath = "",
    [ValidateSet("employee", "host")]
    [string]$Role = "employee",
    [string]$HubUrl = "",
    [string]$PairToken = "",
    [string]$InstallDir = "$env:ProgramFiles\Ergon",
    [string]$DataDir = "$env:ProgramData\Ergon\data",
    [string]$HostAddress = "",
    [int]$Port = 8787,
    [string]$ServiceName = "ErgonService",
    [switch]$PhoneAccess,
    [switch]$NoService,
    [switch]$FirewallRule,
    [switch]$DesktopShortcut,
    [switch]$NoBrowser
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

function Test-IsAdministrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if (-not $NoService -and -not (Test-IsAdministrator)) {
    throw "Installing the Windows Service requires an elevated Administrator PowerShell session (or pass -NoService for user-local install)."
}

if ($Port -lt 1 -or $Port -gt 65535) {
    throw "Port must be between 1 and 65535."
}

$IsHost = ($Role -eq "host")
if ([string]::IsNullOrWhiteSpace($HostAddress)) {
    $HostAddress = if ($IsHost -or $PhoneAccess) { "0.0.0.0" } else { "127.0.0.1" }
}
# LAN exposure is explicit: the hub role (or -PhoneAccess) binds 0.0.0.0 and adds ONE inbound rule
# (this program, this TCP port, Private+Domain profiles only). Pass -HostAddress 127.0.0.1 to keep
# the service loopback-only; then no firewall rule is created. Management pages are loopback-only
# in the server regardless of the bind address.
if (($IsHost -or $PhoneAccess) -and ($HostAddress -notin @("127.0.0.1", "::1", "localhost"))) {
    $FirewallRule = $true
}

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
if ([string]::IsNullOrWhiteSpace($BinaryPath)) {
    $candidates = @(
        (Join-Path $ScriptDir "ergon.exe"),
        (Join-Path $ScriptDir "ergon-x86_64-pc-windows-msvc.exe"),
        (Join-Path (Split-Path -Parent (Split-Path -Parent $ScriptDir)) "target\release\ergon.exe")
    )
    foreach ($cand in $candidates) {
        if (Test-Path -LiteralPath $cand) {
            $BinaryPath = $cand
            break
        }
    }
}

if ([string]::IsNullOrWhiteSpace($BinaryPath) -or -not (Test-Path -LiteralPath $BinaryPath)) {
    throw "Could not find ergon.exe. Place ergon.exe next to install-windows.ps1 or pass -BinaryPath <path>."
}

$ResolvedBin = (Resolve-Path -LiteralPath $BinaryPath).Path
Write-Host "Installing Ergon ($Role) from: $ResolvedBin"

New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
New-Item -ItemType Directory -Path $DataDir -Force | Out-Null

$DestExe = Join-Path $InstallDir "ergon.exe"

# Stop running service & background agent processes before replacing binary.
if (-not $NoService) {
    $existingSvc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
    if ($null -ne $existingSvc -and $existingSvc.Status -ne "Stopped") {
        Write-Host "Stopping existing $ServiceName..."
        Stop-Service -Name $ServiceName -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 2
    }
}
Stop-ScheduledTask -TaskName "ErgonNodeAgent" -ErrorAction SilentlyContinue
Get-Process -Name "ergon" -ErrorAction SilentlyContinue | Where-Object {
    try { $_.Path -eq $DestExe } catch { $false }
} | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 400
if (Test-Path -LiteralPath $DestExe) { Remove-Item -LiteralPath $DestExe -Force }

Copy-Item -LiteralPath $ResolvedBin -Destination $DestExe -Force

$verOut = & $DestExe --version
Write-Host "Installed binary: $DestExe ($verOut)"

$ModeName = if ($IsHost) { "manager" } else { "employee" }
$ModeFlag = if ($IsHost) { " --mode manager" } else { "" }

$EnvPath = Join-Path $DataDir "ergon.env"
$EnvLines = @(
    "ERGON_DATA_DIR=$DataDir",
    "ERGON_HOST=$HostAddress",
    "ERGON_PORT=$Port",
    "ERGON_MODE=$ModeName",
    "ERGON_NO_OPEN=1"
)
if (-not [string]::IsNullOrWhiteSpace($HubUrl)) {
    $EnvLines += "ERGON_HUB_URL=$HubUrl"
}
[System.IO.File]::WriteAllLines($EnvPath, $EnvLines, (New-Object System.Text.UTF8Encoding($false)))

$ServeCmd = Join-Path $InstallDir "ergon-serve.cmd"
$ServeBody = @"
@echo off
setlocal
set "ERGON_DATA_DIR=$DataDir"
set "ERGON_HOST=$HostAddress"
set "ERGON_PORT=$Port"
set "ERGON_MODE=$ModeName"
set "ERGON_NO_OPEN=1"
"$DestExe" --no-open --host %ERGON_HOST% --port %ERGON_PORT%$ModeFlag %*
"@
Set-Content -LiteralPath $ServeCmd -Value $ServeBody -Encoding ASCII

if (-not $NoService) {
    Write-Host "Registering Windows Service '$ServiceName' ($ModeName)..."
    $svcArgs = @("service", "install", "--name", $ServiceName, "--data", $DataDir, "--host", $HostAddress, "--port", "$Port")
    if ($IsHost) { $svcArgs += @("--mode", "manager") }
    & $DestExe @svcArgs
    if ($LASTEXITCODE -ne 0) {
        throw "ergon service install failed with exit code $LASTEXITCODE"
    }
    Write-Host "Service '$ServiceName' configured with auto-start and automatic restart recovery."
}

if ($FirewallRule) {
    $ruleName = "Ergon Server (TCP $Port)"
    Get-NetFirewallRule -DisplayName $ruleName -ErrorAction SilentlyContinue | Remove-NetFirewallRule -ErrorAction SilentlyContinue
    New-NetFirewallRule `
        -DisplayName $ruleName `
        -Direction Inbound `
        -Action Allow `
        -Protocol TCP `
        -LocalPort $Port `
        -Program $DestExe `
        -Profile Private,Domain | Out-Null
    Write-Host "Added Windows Firewall inbound rule: $ruleName"
}

if (-not $IsHost -and -not [string]::IsNullOrWhiteSpace($HubUrl)) {
    if (-not [string]::IsNullOrWhiteSpace($PairToken)) {
        Write-Host "Enrolling workstation with company host ($HubUrl)..."
        & $DestExe node-agent --enroll --hub $HubUrl --token $PairToken --data $DataDir --name $env:COMPUTERNAME
        if ($LASTEXITCODE -ne 0) {
            throw "ergon node-agent --enroll failed with exit code $LASTEXITCODE"
        }
    }
    if (Test-IsAdministrator) {
        Unregister-ScheduledTask -TaskName "ErgonNodeAgent" -Confirm:$false -ErrorAction SilentlyContinue
        $NodeScript = Join-Path $InstallDir "ergon-node-agent.ps1"
        $NodeScriptBody = @"
while (`$true) {
    & "$DestExe" node-agent --hub "$HubUrl" --data "$DataDir" --name "$env:COMPUTERNAME" --e2ee
    if (`$LASTEXITCODE -eq 0) { break }
    Start-Sleep -Seconds 2
}
"@
        Set-Content -LiteralPath $NodeScript -Value $NodeScriptBody -Encoding UTF8
        $Action = New-ScheduledTaskAction -Execute "powershell.exe" -Argument "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$NodeScript`""
        $Trigger = New-ScheduledTaskTrigger -AtLogOn
        $Principal = New-ScheduledTaskPrincipal -UserId "$env:USERDOMAIN\$env:USERNAME" -LogonType Interactive -RunLevel Highest
        $Settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1)
        Register-ScheduledTask -TaskName "ErgonNodeAgent" -Action $Action -Trigger $Trigger -Principal $Principal -Settings $Settings -Force | Out-Null
        Start-ScheduledTask -TaskName "ErgonNodeAgent" -ErrorAction SilentlyContinue
        Write-Host "Registered and started interactive task: ErgonNodeAgent"
    }
}

function New-ErgonShortcut {
    param(
        [string]$ShortcutPath,
        [string]$TargetExe,
        [string]$Arguments,
        [string]$WorkingDir,
        [string]$Description
    )
    $parent = Split-Path -Parent $ShortcutPath
    if (-not (Test-Path -LiteralPath $parent)) {
        New-Item -ItemType Directory -Path $parent -Force | Out-Null
    }
    $shell = New-Object -ComObject WScript.Shell
    $sc = $shell.CreateShortcut($ShortcutPath)
    $sc.TargetPath = $TargetExe
    $sc.Arguments = $Arguments
    $sc.WorkingDirectory = $WorkingDir
    $sc.Description = $Description
    $sc.Save()
}

$ConnectHost = if ($HostAddress -in @("0.0.0.0", "::", "[::]", "")) { "127.0.0.1" } else { $HostAddress }
$UiUrl = if ($IsHost) { "http://${ConnectHost}:${Port}/manage" } else { "http://${ConnectHost}:${Port}/" }
$ShortcutName = if ($IsHost) { "Ergon Management Console.lnk" } else { "Ergon.lnk" }
$AppArgs = "--app --host $ConnectHost --port $Port$ModeFlag"

$StartMenuDir = if (Test-IsAdministrator) {
    Join-Path $env:ProgramData "Microsoft\Windows\Start Menu\Programs\Ergon"
} else {
    Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Ergon"
}
New-ErgonShortcut `
    -ShortcutPath (Join-Path $StartMenuDir $ShortcutName) `
    -TargetExe $DestExe `
    -Arguments $AppArgs `
    -WorkingDir $InstallDir `
    -Description "Open Ergon ($UiUrl)"

if ($DesktopShortcut) {
    $DesktopDir = if (Test-IsAdministrator) {
        [Environment]::GetFolderPath("CommonDesktopDirectory")
    } else {
        [Environment]::GetFolderPath("Desktop")
    }
    New-ErgonShortcut `
        -ShortcutPath (Join-Path $DesktopDir $ShortcutName) `
        -TargetExe $DestExe `
        -Arguments $AppArgs `
        -WorkingDir $InstallDir `
        -Description "Open Ergon ($UiUrl)"
}

Write-Host ""
Write-Host "Ergon installation complete ($Role)."
Write-Host "  Binary:   $DestExe"
Write-Host "  Data dir: $DataDir"
Write-Host "  Web UI:   $UiUrl"

if (-not $NoBrowser) {
    try {
        Start-Process -FilePath $DestExe -ArgumentList $AppArgs | Out-Null
    } catch {
        # Ignore desktop launch errors in headless sessions
    }
}
