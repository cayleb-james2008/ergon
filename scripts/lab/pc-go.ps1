# First thing the Windows image's own poller runs: puts pc-agent.ps1 in place and starts it now and at every sign-in.
$ProgressPreference = 'SilentlyContinue'
Invoke-WebRequest -UseBasicParsing http://10.0.2.2:8899/apps/pc-agent.ps1 -OutFile C:\ErgonPoll\pc-agent.ps1
$a = New-ScheduledTaskAction -Execute powershell.exe -Argument '-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File C:\ErgonPoll\pc-agent.ps1'
$t = New-ScheduledTaskTrigger -AtLogOn
$s = New-ScheduledTaskSettingsSet -ExecutionTimeLimit 0 -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
$p = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive -RunLevel Highest
Register-ScheduledTask LabAgent -Action $a -Trigger $t -Settings $s -Principal $p -Force | Out-Null
Start-ScheduledTask LabAgent
