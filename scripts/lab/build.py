"""Builds a company from empty disks with the same steps a customer follows (docs/BOX-INSTALL.md), so the install itself is tested too."""
import base64, gzip, json, os, shutil, time

from lab import CONTROL, HERE, LAB, box, die, ga, inside, pc, reflink, run_dir, sh, stop, vm_start, vms, wait, world_up, alive

PUBLISHED = "https://raw.githubusercontent.com/cayleb-james2008/ergon/{}/deploy/box/install-box.sh"


def say(t0, *a):
    print(f"[{time.time() - t0:5.0f}s]", *a, flush=True)


def build(a):
    d, t0 = run_dir(a.name), time.time()
    if alive(f"{d}/world.pid", "world.py"):
        stop(a.name)
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(f"{d}/share")
    shutil.copy2(f"{a.company or LAB}/company.json", d)
    world_up(d)
    build_box(d, a, t0)
    for n in range(1, a.pcs + 1):
        build_pc(d, n)
    for n in range(1, a.pcs + 1):
        ready_pc(d, n)
        say(t0, f"PC {n} is up")
    if a.company and a.pcs:
        shutil.copy2(f"{a.company}/pc.zip", f"{d}/share")
        furnish_pc(d, 1)
        say(t0, "PC 1 is an employee's computer without Ergon")
    elif a.pcs:
        # The owner's own PC joins with the code the installer printed, through the real setup window.
        setup = a.setup or die("--setup Ergon-Setup.exe is needed to join the PCs")
        shutil.copy2(setup, f"{d}/share/Ergon-Setup.exe")
        sh(*inside(d), "node", f"{HERE}/join.mjs", env={**os.environ, "LAB_RUN": d}, timeout=900)
        say(t0, "the owner's PC has joined")


def build_pc(d, n, ram=5120):
    for f in ("pc-agent.ps1", "pc-go.ps1"):
        shutil.copy2(f"{HERE}/{f}", f"{d}/share/{f.replace('pc-go', 'go')}")
    shutil.copy2(f"{LAB}/ca/ca.pem", f"{d}/share")  # a PC added to a golden copy has no box build before it
    reflink(f"{LAB}/img/win11.qcow2", f"{d}/pc{n}.qcow2")
    vm_start(d, f"pc{n}", ram, 4)


def ready_pc(d, n):
    """A fresh employee PC: its own name, and trust for the lab's stand-in certificate authority (real ones are public)."""
    up = lambda: pc(d, n, "hostname", 30).strip()
    wait(600, f"PC {n}", up)
    said = pc(d, n, f"""$ProgressPreference = 'SilentlyContinue'; $ErrorActionPreference = 'Stop'
Invoke-WebRequest -UseBasicParsing {CONTROL}/apps/ca.pem -OutFile C:\\ErgonPoll\\ca.pem
tzutil /s '{json.load(open(f"{d}/company.json")).get("time_zone", "Eastern Standard Time")}'
powershell.exe -NoProfile -Command "Set-Date ([DateTimeOffset]::FromUnixTimeSeconds({int(time.time())}).LocalDateTime) | Out-Null"  # a new process sees the new zone
certutil -addstore -f Root C:\\ErgonPoll\\ca.pem
[Environment]::SetEnvironmentVariable('ERGON_HUB_CA_CERT', 'C:\\ErgonPoll\\ca.pem', 'Machine')
$k = 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Edge\\WebView2\\AdditionalBrowserArguments'
New-Item $k -Force | Out-Null
foreach ($w in @('Ergon-Setup.exe', 9222), @('ergon-desktop.exe', 9223)) {{
  New-ItemProperty $k -Name $w[0] -Value "--remote-debugging-port=$($w[1])" -Force | Out-Null
  netsh interface portproxy add v4tov4 listenport=$($w[1] + 111) listenaddress=0.0.0.0 connectport=$($w[1]) connectaddress=127.0.0.1
}}
New-NetFirewallRule -DisplayName 'Lab screen driver' -Direction Inbound -Protocol TCP -LocalPort 9333-9334 -Action Allow | Out-Null
Rename-Computer -NewName OFFICE-PC{n} -Force
if (-not (Get-ChildItem Cert:\\LocalMachine\\Root | ? Subject -match 'Ergon lab root')) {{ throw 'no lab certificate' }}
'all set'
shutdown /r /t 2""")
    if "all set" not in said:
        die(f"preparing PC {n}:\n{said}")
    wait(300, f"PC {n} to restart", lambda: up() == f"OFFICE-PC{n}")


def furnish_pc(d, n):
    """The employee's own computer: the programs the company uses, the shared drive, their files, mail in the browser."""
    c = json.load(open(f"{d}/company.json"))
    me = next(p for p in c["people"] if p["email"] == c["me"])
    for app in c["apps"]:
        said = pc(d, n, f"winget install --id {app} -e --silent --scope machine --source winget --accept-package-agreements --accept-source-agreements --disable-interactivity | Out-Null; $LASTEXITCODE", 1200)
        if said.strip() not in ("0", "-1978335189"):  # the second one: already installed
            die(f"installing {app} on PC {n}: {said}")
    mail = f"https://mail.{c['zone']}"
    favs = json.dumps([{"toplevel_name": c["name"]}, {"name": "Mail and calendar", "url": mail}]).replace("'", "''")
    said = pc(d, n, f"""$ProgressPreference = 'SilentlyContinue'; $ErrorActionPreference = 'Stop'
Invoke-WebRequest -UseBasicParsing {CONTROL}/apps/pc.zip -OutFile C:\\ErgonPoll\\pc.zip
Expand-Archive C:\\ErgonPoll\\pc.zip C:\\ErgonPoll\\pc -Force
New-Item C:\\Shared -ItemType Directory -Force | Out-Null
Copy-Item C:\\ErgonPoll\\pc\\S\\* C:\\Shared -Recurse -Force
Copy-Item C:\\ErgonPoll\\pc\\me\\* $env:USERPROFILE -Recurse -Force
Remove-Item C:\\ErgonPoll\\pc, C:\\ErgonPoll\\pc.zip -Recurse
(Get-Item C:\\ErgonPoll).Attributes = 'Hidden'
# The shared drive, for every program on this PC
New-ItemProperty 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\DOS Devices' -Name 'S:' -Value '\\??\\C:\\Shared' -Force | Out-Null
$k = 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\DriveIcons\\S\\DefaultLabel'; New-Item $k -Force | Out-Null; Set-Item $k 'Shared'
$e = 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Edge'; New-Item $e -Force | Out-Null
foreach ($v in @('HideFirstRunExperience', 1), @('FavoritesBarEnabled', 1), @('RestoreOnStartup', 4), @('ShowRecommendationsEnabled', 0)) {{ New-ItemProperty $e -Name $v[0] -Value $v[1] -PropertyType DWord -Force | Out-Null }}
New-ItemProperty $e -Name ManagedFavorites -Value '{favs}' -Force | Out-Null
New-Item "$e\\RestoreOnStartupURLs" -Force | Out-Null; New-ItemProperty "$e\\RestoreOnStartupURLs" -Name 1 -Value '{mail}' -Force | Out-Null
$w = New-Object -ComObject WScript.Shell; $desk = [Environment]::GetFolderPath('Desktop')
$s = $w.CreateShortcut("$desk\\Shared drive.lnk"); $s.TargetPath = 'C:\\Shared'; $s.Save()
$s = $w.CreateShortcut("$desk\\Mail.url"); $s.TargetPath = '{mail}'; $s.Save()
Set-LocalUser -Name $env:USERNAME -FullName '{me["name"]}'
powercfg /change monitor-timeout-ac 0; powercfg /change standby-timeout-ac 0
'all set'
shutdown /r /t 2""", 300)
    if "all set" not in said:
        die(f"furnishing PC {n}:\n{said}")
    time.sleep(15)
    wait(300, f"PC {n} to restart", lambda: "True" in pc(d, n, "Test-Path 'S:\\Job list.xlsx'", 30))
    if "screen 0" not in (said := pc(d, n, open(f"{HERE}/pc-screen.ps1").read(), 60)):
        die(f"PC {n}'s screen size: {said}")


def build_box(d, a, t0):
    share = f"{d}/share"
    open(f"{share}/meta-data", "w").write("instance-id: company-box\nlocal-hostname: box\n")
    open(f"{share}/user-data", "w").write("#cloud-config\npackages: [qemu-guest-agent]\npackage_update: true\nruncmd: [[systemctl, start, qemu-guest-agent]]\n")
    open(f"{share}/vendor-data", "w").write("")
    shutil.copy2(f"{LAB}/ca/ca.pem", share)
    reflink(f"{LAB}/img/ubuntu-noble.img", f"{d}/box.qcow2")
    sh("qemu-img", "resize", "-q", f"{d}/box.qcow2", "60G")
    vm_start(d, "box", 8192, 6)
    wait(300, "the new server", lambda: ga(d, "guest-ping") == {}, f"{d}/box.serial")
    box(d, "cloud-init status --wait", 300, check=False)
    say(t0, "empty Ubuntu server is up")
    base = json.load(open(f"{d}/company.json"))["base"]
    if a.installer:
        shutil.copy2(a.installer, f"{share}/install-box.sh")
        src = "http://10.0.2.2:8899/apps/install-box.sh"
    else:
        src = PUBLISHED.format(a.ref)
    box(d, "curl -fsS http://10.0.2.2:8899/apps/ca.pem -o /root/ca.pem")
    box(d, f"systemd-run --unit=install -p StandardOutput=file:/root/install.log -p StandardError=file:/root/install.log -E HOME=/root bash -c 'curl -fsSL {src} | bash -s -- {base} --ca /root/ca.pem --ref {a.ref}'")
    seen = 0
    while True:
        time.sleep(5)
        lines = box(d, "grep ^== /root/install.log || true").splitlines()
        for ln in lines[seen:]:
            say(t0, ln)
        seen = len(lines)
        if "inactive" in (st := box(d, "systemctl is-active install || true")) or "failed" in st:
            break
    out = box(d, "cat /root/install.log")
    with open(os.open(f"{d}/install.log", os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w") as f:  # holds the first passwords
        f.write(out)
    if "The company box is ready" not in out:
        die("the box install failed:\n" + out[-2500:])
    say(t0, "box installed")
    os.makedirs(f"{LAB}/bin", exist_ok=True)
    for path in ("/usr/bin/tailscale", "/usr/sbin/tailscaled"):  # for the phones (lab.py device)
        size, raw = int(box(d, f"gzip -1c {path} > /root/ts.gz; stat -c %s /root/ts.gz")), b""
        while len(raw) < size:
            raw += base64.b64decode(box(d, f"tail -c +{len(raw) + 1} /root/ts.gz | head -c 6000000 | base64 -w0"))
        new = f"{LAB}/bin/{os.path.basename(path)}"
        open(new + ".new", "wb").write(gzip.decompress(raw))
        os.chmod(new + ".new", 0o755)
        os.replace(new + ".new", new)
