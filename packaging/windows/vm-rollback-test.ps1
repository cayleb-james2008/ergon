<#
.SYNOPSIS
    Throwaway-VM proof that a bad Ergon update is swapped back, on Windows, under the real service.

.DESCRIPTION
    Installs -OldExe with install-windows.ps1, points the service's updater at a fake release feed,
    installs the update, restarts through the app's own endpoint, then reports the service state, process
    tree, health, exe hashes and update.json every 10 s until the update is confirmed or swapped back.
    Needs a host that serves, under $Base/apps/: install-windows.ps1, the old exe, and the new exe, and a
    release feed at $Feed (see below). Reports go to $Base/report?d=<line>. Run elevated, in a disposable VM only.

    Making the new build "bad": apply rollback-fault.patch to src/service.rs before building it.
    ERGON_PROOF_FAULT=crash exits right after start; ERGON_PROOF_FAULT=hang binds the port and never answers.
    ERGON_PROOF_FAULT unset gives a good build (expect it to be kept). The patch is test-only and never part of a release.

    Feed: a loopback http address (the updater refuses other plain http). In a QEMU guest the host is 10.0.2.2, so
    this script forwards the loopback port to it with netsh portproxy. The feed serves /repos/o/r/releases/latest with
    an asset named ergon-x86_64-pc-windows-msvc.exe whose browser_download_url is under $Feed, and a SHA256SUMS
    asset listing its hash (GitHub's "digest" alone is not enough). The feed is unsigned, so the service runs with
    ERGON_UPDATE_ALLOW_UNSIGNED=1, which the updater honours only for an API other than GitHub's.

    Pass: for a bad build, final exe hash equals the old build, update.json says undone, service Running, health 200.
    For a good build, update.json trial is null and the new exe stays.
#>
param(
    [Parameter(Mandatory)][string]$Scenario,
    [Parameter(Mandatory)][string]$OldExe,
    [string]$Base = 'http://10.0.2.2:8899',
    [string]$Feed = 'http://127.0.0.1:18400'
)
$inst = "$env:ProgramFiles\Ergon"; $exe = "$inst\ergon.exe"; $svc = 'ErgonService'
$data = "$env:ProgramData\Ergon\data"; $w = 'C:\wproof'; $ErrorActionPreference = 'Continue'
function Rep($m) { try { (New-Object Net.WebClient).DownloadString("$base/report?d=" + [uri]::EscapeDataString("[$Scenario] $m")) | Out-Null } catch {} }
function Sha($p) { if (Test-Path $p) { (Get-FileHash $p -Algorithm SHA256).Hash.Substring(0, 12).ToLower() } else { '-' } }
function Snap($tag) {
  $s = Get-CimInstance Win32_Service -Filter "Name='$svc'"
  $ps = (Get-CimInstance Win32_Process -Filter "Name='ergon.exe'" | ForEach-Object { "$($_.ProcessId)<-$($_.ParentProcessId)" }) -join ','
  $h = try { (Invoke-WebRequest -UseBasicParsing http://127.0.0.1:8787/api/health -TimeoutSec 3).StatusCode } catch { 'down' }
  $rec = if (Test-Path "$exe.update.json") { (Get-Content "$exe.update.json" -Raw) -replace '\s', '' } else { '-' }
  Rep "$tag svc=$($s.State) svcpid=$($s.ProcessId) ergon=[$ps] health=$h exe=$(Sha $exe) prev=$(Sha "$exe.prev") rec=$rec"
}
function Post($path) { try { $r = Invoke-WebRequest -UseBasicParsing -Method POST -Uri "http://127.0.0.1:8787$path" -ContentType 'application/json' -Body '{}' -TimeoutSec 120; "$($r.StatusCode) $($r.Content)" } catch { "ERR $($_.Exception.Message) $($_.ErrorDetails.Message)" } }
function Wait-Ready($sec) { for ($i = 0; $i -lt $sec / 3; $i++) { try { if ((Invoke-WebRequest -UseBasicParsing http://127.0.0.1:8787/api/health -TimeoutSec 2).StatusCode -eq 200) { return $true } } catch {}; Start-Sleep 3 }; $false }

Rep "start $((Get-CimInstance Win32_OperatingSystem).Caption)"
# clean slate
if (Get-Service $svc -EA SilentlyContinue) { Stop-Service $svc -Force -EA SilentlyContinue; sc.exe delete $svc | Out-Null; Start-Sleep 2 }
Get-Process ergon -EA SilentlyContinue | Stop-Process -Force; Start-Sleep 1
Remove-Item $inst, $data, $w -Recurse -Force -EA SilentlyContinue
New-Item -ItemType Directory $w -Force | Out-Null
$wc = New-Object Net.WebClient
foreach ($f in 'install-windows.ps1', $OldExe) { $wc.DownloadFile("$base/apps/$f", "$w\$f") }
# the real installer, with the real old build
$out = & powershell -NoProfile -ExecutionPolicy Bypass -File "$w\install-windows.ps1" -BinaryPath "$w\$OldExe" -Port 8787 -NoBrowser 2>&1 | Out-String
Rep ("installer exit=$LASTEXITCODE " + ($out -replace '\s+', ' ').Substring(0, [Math]::Min(300, $out.Length)))
Rep "installed version: $(& $exe --version)"
# point the running service's updater at the proof release server (service-scoped environment)
Set-ItemProperty "HKLM:\SYSTEM\CurrentControlSet\Services\$svc" -Name Environment -Type MultiString -Value @("ERGON_UPDATE_API=$Feed", 'ERGON_UPDATE_REPO=o/r', 'ERGON_UPDATE_MODE=notify', 'ERGON_UPDATE_ALLOW_UNSIGNED=1')
Restart-Service $svc; Rep "ready before update: $(Wait-Ready 90)"
$u = [uri]$Feed
netsh interface portproxy add v4tov4 listenaddress=127.0.0.1 listenport=$($u.Port) connectaddress=10.0.2.2 connectport=8899 | Out-Null
Rep ("release feed from guest loopback: " + ((New-Object Net.WebClient).DownloadString('http://127.0.0.1:18400/repos/o/r/releases/latest')).Substring(0, 60))
Snap 'A0 before update'
Rep "check: $(Post '/api/update/check')"
Rep "apply: $(Post '/api/update/apply')"
Snap 'A1 update installed, not yet restarted'
Rep "restart: $(Post '/api/update/restart')"
$ok = 0
for ($t = 10; $t -le 420; $t += 10) {
  Start-Sleep 10; Snap "T+${t}s"
  $rec = if (Test-Path "$exe.update.json") { Get-Content "$exe.update.json" -Raw } else { '' }
  if ($rec -notmatch '"trial":\{' -and (Wait-Ready 3)) { $ok++ } else { $ok = 0 }
  if ($ok -ge 3) { break }
}
Rep "final version: $(& $exe --version)"
Rep ("health body: " + $(try { (Invoke-WebRequest -UseBasicParsing http://127.0.0.1:8787/api/health -TimeoutSec 3).Content } catch { 'down' }))
Rep 'DONE'
