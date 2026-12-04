<#
.SYNOPSIS
    Zero-friction Windows GUI Setup Wizard for Ergon.
    Lets a user turn this PC into either an Employee Desktop & Phone Agent
    or a Company Host / Management Box in one click.
#>
Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

function Test-IsAdmin {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    $p = New-Object Security.Principal.WindowsPrincipal($id)
    return $p.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if (-not (Test-IsAdmin)) {
    Start-Process powershell.exe -Verb RunAs -ArgumentList @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", $MyInvocation.MyCommand.Path)
    exit 0
}

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
[System.Windows.Forms.Application]::EnableVisualStyles()

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$InstallScript = Join-Path $ScriptDir "install-windows.ps1"

$form = New-Object System.Windows.Forms.Form
$form.Text = "Ergon Setup"
$form.Size = New-Object System.Drawing.Size(520, 470)
$form.StartPosition = "CenterScreen"
$form.FormBorderStyle = "FixedDialog"
$form.MaximizeBox = $false
$form.Font = New-Object System.Drawing.Font("Segoe UI", 9.5)

$titleLbl = New-Object System.Windows.Forms.Label
$titleLbl.Text = "Set up Ergon on this Windows computer"
$titleLbl.Font = New-Object System.Drawing.Font("Segoe UI Semibold", 13)
$titleLbl.Location = New-Object System.Drawing.Point(20, 16)
$titleLbl.Size = New-Object System.Drawing.Size(460, 28)
$form.Controls.Add($titleLbl)

$subLbl = New-Object System.Windows.Forms.Label
$subLbl.Text = "Choose how this machine will run:"
$subLbl.Location = New-Object System.Drawing.Point(20, 48)
$subLbl.Size = New-Object System.Drawing.Size(460, 20)
$form.Controls.Add($subLbl)

$radioEmp = New-Object System.Windows.Forms.RadioButton
$radioEmp.Text = "Employee Desktop & Phone Agent (Ergon assistant + remote IT help)"
$radioEmp.Checked = $true
$radioEmp.Location = New-Object System.Drawing.Point(24, 76)
$radioEmp.Size = New-Object System.Drawing.Size(460, 24)
$form.Controls.Add($radioEmp)

$radioHost = New-Object System.Windows.Forms.RadioButton
$radioHost.Text = "Company Host / Management Box (/manage IT console & Ticket Solver hub)"
$radioHost.Location = New-Object System.Drawing.Point(24, 104)
$radioHost.Size = New-Object System.Drawing.Size(460, 24)
$form.Controls.Add($radioHost)

$hubLbl = New-Object System.Windows.Forms.Label
$hubLbl.Text = "Company Host URL (optional — pair with Host Box):"
$hubLbl.Location = New-Object System.Drawing.Point(20, 140)
$hubLbl.Size = New-Object System.Drawing.Size(460, 20)
$form.Controls.Add($hubLbl)

$hubBox = New-Object System.Windows.Forms.TextBox
$hubBox.Location = New-Object System.Drawing.Point(20, 162)
$hubBox.Size = New-Object System.Drawing.Size(460, 25)
$form.Controls.Add($hubBox)

$tokLbl = New-Object System.Windows.Forms.Label
$tokLbl.Text = "Pairing Token (ergd_... — optional if pairing now):"
$tokLbl.Location = New-Object System.Drawing.Point(20, 196)
$tokLbl.Size = New-Object System.Drawing.Size(460, 20)
$form.Controls.Add($tokLbl)

$tokBox = New-Object System.Windows.Forms.TextBox
$tokBox.Location = New-Object System.Drawing.Point(20, 218)
$tokBox.Size = New-Object System.Drawing.Size(460, 25)
$form.Controls.Add($tokBox)

$chkPhone = New-Object System.Windows.Forms.CheckBox
$chkPhone.Text = "Allow my phone and local Wi-Fi devices to open Ergon"
$chkPhone.Checked = $true
$chkPhone.Location = New-Object System.Drawing.Point(20, 256)
$chkPhone.Size = New-Object System.Drawing.Size(460, 24)
$form.Controls.Add($chkPhone)

$chkShortcut = New-Object System.Windows.Forms.CheckBox
$chkShortcut.Text = "Create Desktop shortcut"
$chkShortcut.Checked = $true
$chkShortcut.Location = New-Object System.Drawing.Point(20, 284)
$chkShortcut.Size = New-Object System.Drawing.Size(460, 24)
$form.Controls.Add($chkShortcut)

$statusBox = New-Object System.Windows.Forms.TextBox
$statusBox.Multiline = $true
$statusBox.ReadOnly = $true
$statusBox.ScrollBars = "Vertical"
$statusBox.Location = New-Object System.Drawing.Point(20, 316)
$statusBox.Size = New-Object System.Drawing.Size(460, 62)
$form.Controls.Add($statusBox)

$btnInstall = New-Object System.Windows.Forms.Button
$btnInstall.Text = "Install && Open Ergon"
$btnInstall.Location = New-Object System.Drawing.Point(310, 390)
$btnInstall.Size = New-Object System.Drawing.Size(170, 34)
$form.Controls.Add($btnInstall)

$togglePairingFields = {
    $isEmp = $radioEmp.Checked
    $hubBox.Enabled = $isEmp
    $tokBox.Enabled = $isEmp
}
$radioEmp.Add_CheckedChanged($togglePairingFields)
$radioHost.Add_CheckedChanged($togglePairingFields)

$btnInstall.Add_Click({
    $btnInstall.Enabled = $false
    $role = if ($radioHost.Checked) { "host" } else { "employee" }
    $statusBox.Text = "Installing Ergon ($role)..."
    $form.Refresh()
    try {
        $argsList = @("-BinaryPath", (Join-Path $ScriptDir "ergon.exe"), "-Role", $role)
        if ($role -eq "employee" -and -not [string]::IsNullOrWhiteSpace($hubBox.Text)) {
            $argsList += @("-HubUrl", $hubBox.Text.Trim())
            if (-not [string]::IsNullOrWhiteSpace($tokBox.Text)) {
                $argsList += @("-PairToken", $tokBox.Text.Trim())
            }
        }
        if ($chkPhone.Checked) { $argsList += "-PhoneAccess" }
        if ($chkShortcut.Checked) { $argsList += "-DesktopShortcut" }

        $out = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $InstallScript @argsList 2>&1 | Out-String
        $statusBox.Text = $out
        [System.Windows.Forms.MessageBox]::Show("Ergon setup complete!", "Ergon", [System.Windows.Forms.MessageBoxButtons]::OK, [System.Windows.Forms.MessageBoxIcon]::Information) | Out-Null
        $form.Close()
    } catch {
        $statusBox.Text = $_.Exception.Message
        [System.Windows.Forms.MessageBox]::Show($_.Exception.Message, "Ergon Setup Error", [System.Windows.Forms.MessageBoxButtons]::OK, [System.Windows.Forms.MessageBoxIcon]::Error) | Out-Null
        $btnInstall.Enabled = $true
    }
})

[void]$form.ShowDialog()
