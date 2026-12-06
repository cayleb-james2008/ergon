# Runs on each lab PC in the signed-in person's session: asks the lab for a script, runs it, sends back what it printed.
$base = 'http://10.0.2.2:8899'; $dir = 'C:\ErgonPoll'
$lock = New-Object Threading.Mutex($false, 'Global\LabAgent')
if (-not $lock.WaitOne(0)) { exit }
while ($true) {
  try {
    $r = Invoke-WebRequest -UseBasicParsing -TimeoutSec 40 "$base/next"
    if ($r.StatusCode -ne 200) { continue }
    $id = $r.Headers['X-Job']
    $text = [Text.Encoding]::UTF8.GetString($r.RawContentStream.ToArray())
    [IO.File]::WriteAllText("$dir\job.ps1", $text, (New-Object Text.UTF8Encoding $true))
    # Through a file: a program the script leaves open would keep a pipe open too.
    cmd /c "powershell.exe -NoProfile -ExecutionPolicy Bypass -File $dir\job.ps1 > $dir\job-$id.out 2>&1 < nul"
    $f = [IO.File]::Open("$dir\job-$id.out", 'Open', 'Read', 'ReadWrite'); $sr = New-Object IO.StreamReader $f; $out = $sr.ReadToEnd(); $sr.Close()
    $null = Invoke-WebRequest -UseBasicParsing -Method Post -TimeoutSec 20 -Body ([Text.Encoding]::UTF8.GetBytes($out)) "$base/done?id=$id"
  } catch { Start-Sleep -Milliseconds 700 }
}
