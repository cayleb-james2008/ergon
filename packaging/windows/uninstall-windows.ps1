<#
.SYNOPSIS
    Stops and removes ErgonService, the interactive ErgonNodeAgent task, shortcuts,
    and installed binaries; optionally purges %ProgramData%\Ergon\data with -PurgeData.
#>
[CmdletBinding()]
param(
    [string]$InstallDir = "$env:ProgramFiles\Ergon",
    [string]$DataDir = "$env:ProgramData\Ergon\data",
    [string]$ServiceName = "ErgonService",
    [int]$Port = 8787,
    [switch]$PurgeData
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

Unregister-ScheduledTask -TaskName "ErgonNodeAgent" -Confirm:$false -ErrorAction SilentlyContinue

$svc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
if ($null -ne $svc) {
    Write-Host "Stopping and removing Windows Service '$ServiceName'..."
    if ($svc.Status -ne "Stopped") {
        Stop-Service -Name $ServiceName -Force -ErrorAction SilentlyContinue
        Start-Sleep -Seconds 2
    }
    $exe = Join-Path $InstallDir "ergon.exe"
    if (Test-Path -LiteralPath $exe) {
        & $exe service uninstall --name $ServiceName | Out-Null
    } else {
        & sc.exe delete $ServiceName | Out-Null
    }
}

$TargetExe = Join-Path $InstallDir "ergon.exe"
Get-Process -Name "ergon" -ErrorAction SilentlyContinue | Where-Object {
    try { $_.Path -eq $TargetExe } catch { $false }
} | Stop-Process -Force -ErrorAction SilentlyContinue
Get-Process -Name "python","python3","uv" -ErrorAction SilentlyContinue | Where-Object {
    try { $_.Path -and $_.Path.StartsWith($DataDir, [System.StringComparison]::OrdinalIgnoreCase) } catch { $false }
} | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 400

$ruleName = "Ergon Server (TCP $Port)"
if ($null -ne (Get-NetFirewallRule -DisplayName $ruleName -ErrorAction SilentlyContinue)) {
    Write-Host "Removing Windows Firewall rule '$ruleName'..."
    Remove-NetFirewallRule -DisplayName $ruleName -ErrorAction SilentlyContinue
}

$shortcutLocations = @(
    (Join-Path $env:ProgramData "Microsoft\Windows\Start Menu\Programs\Ergon"),
    (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Ergon"),
    (Join-Path ([Environment]::GetFolderPath("CommonDesktopDirectory")) "Ergon.lnk"),
    (Join-Path ([Environment]::GetFolderPath("CommonDesktopDirectory")) "Ergon Management Console.lnk"),
    (Join-Path ([Environment]::GetFolderPath("Desktop")) "Ergon.lnk"),
    (Join-Path ([Environment]::GetFolderPath("Desktop")) "Ergon Management Console.lnk")
)
foreach ($item in $shortcutLocations) {
    if (Test-Path -LiteralPath $item) {
        Remove-Item -LiteralPath $item -Recurse -Force -ErrorAction SilentlyContinue
    }
}

if (Test-Path -LiteralPath $InstallDir) {
    Write-Host "Removing installation directory: $InstallDir"
    Remove-Item -LiteralPath $InstallDir -Recurse -Force
}

if ($PurgeData) {
    if (Test-Path -LiteralPath $DataDir) {
        Write-Host "Purging data directory: $DataDir"
        Remove-Item -LiteralPath $DataDir -Recurse -Force
    }
    $DataParent = Split-Path -Parent $DataDir
    if ($DataParent -and ((Split-Path -Leaf $DataParent) -eq "Ergon") -and (Test-Path -LiteralPath $DataParent)) {
        $remaining = Get-ChildItem -LiteralPath $DataParent -Force -ErrorAction SilentlyContinue
        if ($null -eq $remaining -or @($remaining).Count -eq 0) {
            Remove-Item -LiteralPath $DataParent -Force -ErrorAction SilentlyContinue
        }
    }
} else {
    Write-Host "Preserved data directory: $DataDir (pass -PurgeData to delete workspace data)."
}

Write-Host "Ergon uninstall complete."
