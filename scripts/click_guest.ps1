# run {NONCE}
# Runs on the Windows test computer for one proof run (scripts/teach_proof.py, receiving-via-clicks):
# opens the stand-in app, pairs the computer, and sends the app's file back until told to stop.
$ErrorActionPreference = 'Continue'; $ProgressPreference = 'SilentlyContinue'
$base = 'http://10.0.2.2:8899'; $w = 'C:\bg'; $n = '{NONCE}'
function Rep($m) { try { (New-Object Net.WebClient).DownloadString("$base/report?d=" + [uri]::EscapeDataString($m)) | Out-Null } catch {} }
# Read whole before sending, letting the writer carry on: -InFile would lock the app out of its own file.
function Up($file) { if (Test-Path "$w\$file") { try {
  $s = [IO.File]::Open("$w\$file", 'Open', 'Read', 'ReadWrite'); try { $b = New-Object byte[] $s.Length; [void]$s.Read($b, 0, $b.Length) } finally { $s.Close() }
  Invoke-WebRequest -UseBasicParsing -Method Post -Uri "$base/up/$file" -Body $b -TimeoutSec 20 | Out-Null } catch {} } }
function Clear-Run { Get-Process ergon, ReceivingLog, usersim -EA SilentlyContinue | Stop-Process -Force; Start-Sleep 1 }
Clear-Run
powercfg /change monitor-timeout-ac 0; powercfg /change standby-timeout-ac 0
Set-ItemProperty 'HKCU:\Control Panel\Desktop' ScreenSaveActive 0
New-Item -ItemType Directory $w -Force | Out-Null
Remove-Item "$w\received.txt", "$w\events.txt", "$w\node", "$w\ready", "$w\stop", "$w\user.json", "$w\ReceivingLog.exe", "$w\usersim.exe" -Recurse -Force -EA SilentlyContinue
(New-Object Net.WebClient).DownloadFile("$base/apps/ergon.exe", "$w\ergon.exe")
foreach ($app in 'ReceivingLog', 'usersim') {
  try { (New-Object Net.WebClient).DownloadFile("$base/apps/$app.cs", "$w\$app.cs") } catch { continue }
  & "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe "/out:$w\$app.exe" /r:System.Windows.Forms.dll /r:System.Drawing.dll "$w\$app.cs" | ForEach-Object { Rep "csc $_" }
}
Start-Process "$w\ReceivingLog.exe"; Start-Sleep 3
Start-Process "$w\ergon.exe" -ArgumentList "node-agent --hub http://10.0.2.2:8787 --token {TOKEN} --data $w\node --name TESTPC" -WindowStyle Hidden -RedirectStandardOutput "$w\node.log" -RedirectStandardError "$w\node.err"
# Optional: a second program that types in its own window and notes anything that disturbs it.
if (Test-Path "$w\usersim.exe") { Start-Process "$w\usersim.exe"; for ($i = 0; $i -lt 100 -and -not (Test-Path "$w\ready"); $i++) { Start-Sleep -Milliseconds 200 } }
Rep "ready $n"
$until = (Get-Date).AddMinutes(60)
while ((Get-Date) -lt $until) {
  Up 'received.txt'; Up 'events.txt'
  try { (New-Object Net.WebClient).DownloadString("$base/stop?n=$n") | Out-Null; break } catch {}
  Start-Sleep 1
}
New-Item "$w\stop" -ItemType File -Force | Out-Null
for ($i = 0; $i -lt 50 -and (Test-Path "$w\usersim.exe") -and -not (Test-Path "$w\user.json"); $i++) { Start-Sleep -Milliseconds 200 }
Up 'received.txt'; Up 'events.txt'; Up 'user.json'
Clear-Run
Up 'node.err'; Up 'node.log'
Rep "done $n"
