<#
.SYNOPSIS
    Builds ergon-desktop.exe and Ergon-Setup.exe around an already built ergon.exe.
.DESCRIPTION
    CI runs this to prove the installer still builds; the release workflow runs it
    to publish it. Run from the repository root, so that .cargo/config.toml (static
    C runtime) applies. Signs both files when WINDOWS_SIGN_PFX_BASE64 is set.
#>
param(
    [Parameter(Mandatory = $true)][string]$CliExe,
    [Parameter(Mandatory = $true)][string]$OutDir
)
$ErrorActionPreference = "Stop"
$target = "x86_64-pc-windows-msvc"
$cli = (Resolve-Path -LiteralPath $CliExe).Path
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

if (-not $env:LLVM_RC -and -not (Get-Command llvm-rc -ErrorAction SilentlyContinue)) {
    $candidate = Join-Path $env:ProgramFiles "LLVM\bin\llvm-rc.exe"
    if (Test-Path -LiteralPath $candidate) { $env:LLVM_RC = $candidate }
}

function Protect-File([string]$file) {
    if ([string]::IsNullOrWhiteSpace($env:WINDOWS_SIGN_PFX_BASE64)) { return }
    $signTool = (Get-Command signtool.exe -ErrorAction SilentlyContinue)?.Source
    if (-not $signTool) {
        $signTool = (Get-ChildItem -Path "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Filter signtool.exe -Recurse -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match "\\x64\\" } |
            Sort-Object FullName -Descending |
            Select-Object -First 1)?.FullName
    }
    if (-not $signTool) { throw "signtool.exe not found while WINDOWS_SIGN_PFX_BASE64 is configured." }
    $timestamp = if ([string]::IsNullOrWhiteSpace($env:WINDOWS_SIGN_TIMESTAMP_URL)) { "http://timestamp.digicert.com" } else { $env:WINDOWS_SIGN_TIMESTAMP_URL }
    $pfx = Join-Path ([IO.Path]::GetTempPath()) "ergon-setup-sign.pfx"
    try {
        [IO.File]::WriteAllBytes($pfx, [Convert]::FromBase64String($env:WINDOWS_SIGN_PFX_BASE64))
        & $signTool sign /fd SHA256 /f $pfx /p $env:WINDOWS_SIGN_PFX_PASSWORD /tr $timestamp /td SHA256 /d "Ergon" $file
        if ($LASTEXITCODE -ne 0) { throw "signtool failed signing $file" }
    } finally {
        Remove-Item -LiteralPath $pfx -Force -ErrorAction SilentlyContinue
    }
}

function Build-Crate([string]$dir) {
    cargo build --release --locked --target $target --manifest-path "$dir/Cargo.toml" --target-dir "target/$dir"
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed in $dir" }
}

Build-Crate "windows-desktop"
$desktop = Join-Path $OutDir "ergon-desktop-$target.exe"
Copy-Item -LiteralPath "target/windows-desktop/$target/release/ergon-desktop.exe" -Destination $desktop -Force
Protect-File $desktop

# The installer carries both programs inside itself.
$env:ERGON_PAYLOAD_CLI_EXE = $cli
$env:ERGON_PAYLOAD_DESKTOP_EXE = (Resolve-Path -LiteralPath $desktop).Path
Build-Crate "windows-installer"
$setup = Join-Path $OutDir "Ergon-Setup.exe"
Copy-Item -LiteralPath "target/windows-installer/$target/release/Ergon-Setup.exe" -Destination $setup -Force
Protect-File $setup
Write-Host "Built $setup"
