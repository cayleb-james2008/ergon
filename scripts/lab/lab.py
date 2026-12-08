#!/usr/bin/env python3
"""A whole company on one computer: the real box install, real Windows 11 PCs and phones, on a private internet.

  lab.py build NAME [--pcs 2] [--ref main] [--company DIR]   from empty disks, the way a customer does it
  lab.py save NAME                      keep the running lab (disks and memory) as NAME's golden copy
  lab.py start NAME [--as RUN] [--company DIR]   bring the golden copy up in seconds, or with another company moved in
  lab.py stop RUN | status [RUN]
  lab.py up SCENARIO.json               a golden copy with the computers, Ergon release and network the file names
  lab.py reset RUN                      back to how that run started (save/snapshot and stop/down work too)
  lab.py version RUN REF [--setup EXE]  move the box to a release tag or branch (update or roll back) and offer its setup program
  lab.py shot RUN VM FILE.png           what is on that computer's screen
  lab.py click RUN VM X Y [--right|--double] | drag RUN VM X Y X2 Y2 | scroll RUN VM X Y NOTCHES
  lab.py type RUN VM 'TEXT' | key RUN VM ctrl+l enter ...      the mouse and keyboard of that computer
  lab.py net RUN VM off|ok|'delay 200ms loss 3%'               pull the cable, plug it back, or a bad connection
  lab.py reboot RUN VM                  pull the power and start again
  lab.py phone RUN NAME join|goto URL|shot FILE|tap X Y|type TEXT|key K|scroll DY    a phone-sized browser, driven by touch
  lab.py box RUN 'COMMAND'              run as root on the box (the hosting provider's console; for setting up, not for testing)
  lab.py pc RUN N 'POWERSHELL'          run on PC N (the same)
  lab.py open RUN VM                    sit down at that computer (needs vncviewer)
  lab.py device RUN NAME COMMAND...     run a program on a phone-like device of its own (made on first use)
  lab.py in RUN COMMAND...              run a program inside the lab's network

Files live in $ERGON_LAB_DIR (default ~/Work/scratch/company-lab): img/ holds the Ubuntu cloud image and a Windows 11
image, company.json the made-up company. Needs KVM, qemu, pasta, nft and a btrfs/xfs disk; never root.
Each lab is its own network namespace, so addresses, names and even computer identities can repeat between runs.
"""
import argparse, base64, json, os, re, shutil, signal, socket, subprocess, sys, time, urllib.request, zlib, struct

HERE = os.path.dirname(os.path.abspath(__file__))
LAB = os.path.expanduser(os.environ.get("ERGON_LAB_DIR", "~/Work/scratch/company-lab"))
CONTROL = "http://10.0.2.2:8899"
BOX_IP = "203.0.113.10"
BOX_GA = "org.qemu.guest_agent.0"
PC_IP = lambda n: f"192.168.50.{10 + n}"
MAC = lambda vm: "52:54:00:aa:00:01" if vm == "box" else f"52:54:00:aa:01:{int(vm[2:]):02x}"
LEASES = {MAC("box"): [BOX_IP, "203.0.113.1"], **{MAC(f"pc{n}"): [PC_IP(n), "192.168.50.1"] for n in range(1, 10)}}
run_dir = lambda n: os.path.join(LAB, "run", n)
gold_dir = lambda n: os.path.join(LAB, "gold", n)


def die(m):
    sys.exit(f"lab: {m}")


def sh(*a, **k):
    return subprocess.run(a, check=True, **k)


def reflink(a, b):
    sh("cp", "--reflink=always", a, b)


def alive(pidfile, what):
    """The pid in the file, if it is still the program we started (pids get reused)."""
    try:
        pid = int(open(pidfile).read())
        return pid if what.encode() in open(f"/proc/{pid}/cmdline", "rb").read() else 0
    except (OSError, ValueError):
        return 0


def inside(d):
    pid = alive(f"{d}/world.pid", "world.py") or die(f"{os.path.basename(d)} is not running")
    return ["nsenter", "-t", str(pid), "-U", "-n", "--preserve-credentials"]


# ---------------------------------------------------------------- the network
def ensure_ca():
    ca = f"{LAB}/ca"
    if not os.path.exists(f"{ca}/ca.pem"):
        os.makedirs(ca, mode=0o700, exist_ok=True)
        sh("openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "3650", "-subj", "/CN=Ergon lab root", "-keyout", f"{ca}/ca.key",
           "-out", f"{ca}/ca.pem", "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign", stderr=subprocess.DEVNULL)
    return ca


def world_up(d):
    os.makedirs(f"{d}/share", exist_ok=True)
    for f in ("world.ready", "world.pid"):
        if os.path.exists(f"{d}/{f}"):
            os.remove(f"{d}/{f}")
    env = {**os.environ, "LAB_STATE": d, "LAB_CA": ensure_ca(), "LAB_LEASES": json.dumps(LEASES), "LAB_DNS": "169.254.9.9", "PYTHONDONTWRITEBYTECODE": "1"}
    p = subprocess.Popen(["pasta", "--config-net", "-t", "none", "-u", "none", "-T", "none", "-U", "none", "--dns-forward", "169.254.9.9", "--foreground", "--",
                      sys.executable, os.path.abspath(__file__), "_net", d], env=env, stdin=subprocess.DEVNULL, stdout=open(f"{d}/net.log", "ab"), stderr=subprocess.STDOUT, start_new_session=True)
    wait(30, "the lab network", lambda: os.path.exists(f"{d}/world.ready"), f"{d}/net.log")
    kids = [int(k) for t in os.listdir(f"/proc/{p.pid}/task") for k in open(f"/proc/{p.pid}/task/{t}/children").read().split()]
    open(f"{d}/world.pid", "w").write(str(kids[0]))  # seen from here; inside, pids start again from 1


def _net(d):
    """Inside the new namespace: the provider's network, the office and the mobile network behind their own routers."""
    ip = lambda *a: sh("ip", *a)
    up = json.loads(subprocess.check_output(["ip", "-j", "route", "show", "default"]))[0]["dev"]
    open("/proc/sys/net/ipv4/ip_forward", "w").write("1")
    ip("link", "set", "lo", "up")
    for br, gw in (("br-wan", "203.0.113.1"), ("br-office", "192.168.50.1"), ("br-mobile", "10.77.0.1")):
        ip("link", "add", br, "type", "bridge")
        ip("addr", "add", gw + "/24", "dev", br)
        ip("link", "set", br, "up")
    for a in ("1.1.1.1", "9.9.9.9", "198.51.100.20", "172.65.32.248", "20.190.151.7", "20.190.151.9", "104.18.40.9", "10.0.2.2"):
        ip("addr", "add", a + "/32", "dev", "lo")
    # Office and phones reach the world through NAT, like real ones; nothing can open a connection to them.
    # Mail ports and the real Microsoft sign-in and mailboxes stay out of reach, and names are only looked up in its own DNS (Tailscale and Edge would ask Cloudflare over https).
    sh("nft", "-f", "-", input=f"""
table ip lab {{
  chain hide {{ type nat hook postrouting priority srcnat;
    iifname {{ "br-office", "br-mobile" }} oifname "br-wan" masquerade
    oifname "{up}" masquerade
  }}
  chain names {{ type nat hook prerouting priority dstnat;
    iifname {{ "br-office", "br-mobile" }} meta l4proto {{ tcp, udp }} th dport 53 dnat to 1.1.1.1
  }}
  chain through {{ type filter hook forward priority filter; policy accept;
    ip daddr {{ 1.0.0.1, 149.112.112.112, 8.8.8.8, 8.8.4.4, 162.159.61.3, 162.159.61.4, 172.64.41.3, 172.64.41.4 }} reject
    ip daddr {{ 20.190.128.0/18, 40.126.0.0/18 }} reject
    ct state established,related accept
    tcp dport {{ 25, 110, 143, 465, 587, 993, 995 }} reject
    oifname {{ "br-office", "br-mobile" }} drop
  }}
}}""".encode())
    for vm in ["box"] + [f"pc{n}" for n in range(1, 10)]:
        ip("tuntap", "add", f"t-{vm}", "mode", "tap")
        ip("link", "set", f"t-{vm}", "master", "br-wan" if vm == "box" else "br-office", "txqueuelen", "20000", "up")
        sh("tc", "qdisc", "replace", "dev", f"t-{vm}", "root", "pfifo", "limit", "20000")  # pasta floods instead of slowing down when packets are lost
    os.execv(sys.executable, [sys.executable, f"{HERE}/world.py"])


# ---------------------------------------------------------------- computers
def vm_start(d, vm, ram, cpus, load=None):
    disk = f"{d}/{vm}.qcow2"
    a = ["qemu-system-x86_64", "-name", f"lab-{os.path.basename(d)}-{vm}", "-accel", "kvm", "-cpu", "host,migratable=on", "-m", str(ram), "-smp", str(cpus), "-display", "none", "-vnc", f"unix:{d}/{vm}.vnc",
         "-netdev", f"tap,id=n0,ifname=t-{vm},script=no,downscript=no", "-qmp", f"unix:{d}/{vm}.qmp,server,nowait", "-monitor", f"unix:{d}/{vm}.mon,server,nowait",
         "-serial", f"file:{d}/{vm}.serial", "-pidfile", f"{d}/{vm}.pid", "-device", "VGA,edid=on,xres=1600,yres=900,vgamem_mb=32"]
    if vm == "box":
        a += ["-machine", "q35", "-drive", f"file={disk},if=virtio,format=qcow2,cache=unsafe,discard=unmap", "-device", f"virtio-net-pci,netdev=n0,mac={MAC(vm)}",
              "-smbios", f"type=1,serial=ds=nocloud;s={CONTROL}/apps/", "-device", "virtio-serial", "-chardev", f"socket,id=ga,path={d}/{vm}.ga,server=on,wait=off",
              "-device", f"virtserialport,chardev=ga,name={BOX_GA}"]
    else:  # the Windows image was installed on plain IDE and e1000
        a += ["-machine", "pc", "-rtc", "base=localtime", "-drive", f"file={disk},if=ide,format=qcow2,cache=unsafe,discard=unmap", "-device", f"e1000,netdev=n0,mac={MAC(vm)}", "-device", "qemu-xhci", "-device", "usb-tablet"]
    if load:
        a += ["-loadvm", load, "-S"]
    subprocess.Popen(inside(d) + a, stdin=subprocess.DEVNULL, stdout=open(f"{d}/{vm}.log", "ab"), stderr=subprocess.STDOUT, start_new_session=True)
    json.dump({**vms(d), vm: [ram, cpus]}, open(f"{d}/vms.json", "w"))


def vms(d):
    try:
        return json.load(open(f"{d}/vms.json"))
    except OSError:
        return {}


def mon(d, vm, cmd, timeout=600):
    """One QEMU monitor command; returns its output."""
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(timeout)
    s.connect(f"{d}/{vm}.mon")
    read = lambda: _until(s, b"(qemu) ")
    read()
    s.sendall(cmd.encode() + b"\n")
    if cmd == "quit":
        return ""
    return re.sub(r"\x1b\[[0-9;]*[A-Za-z]", "", read().decode("utf-8", "replace")).partition("\n")[2].replace("(qemu) ", "").replace("(qemu)", "").strip()


def _until(s, mark):
    b = b""
    while not b.endswith(mark):
        c = s.recv(65536)
        if not c:
            break
        b += c
    return b


def wait(secs, what, ok, logfile=None):
    end = time.time() + secs
    while time.time() < end:
        try:
            if r := ok():
                return r
        except (OSError, ValueError, KeyError, RuntimeError):
            pass
        time.sleep(0.5)
    tail = "\n" + "".join(open(logfile, errors="replace").readlines()[-15:]) if logfile and os.path.exists(logfile) else ""
    die(f"gave up waiting for {what}{tail}")


def ga(d, cmd, args=None, timeout=20):
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(timeout)
    s.connect(f"{d}/box.ga")
    tag = int(time.time() * 1000) % 10**9
    s.sendall(b"\xff" + json.dumps({"execute": "guest-sync", "arguments": {"id": tag}}).encode() + b"\n")
    f = s.makefile("rb")
    while json.loads(f.readline().lstrip(b"\xff") or b"{}").get("return") != tag:
        pass
    s.sendall(json.dumps({"execute": cmd, "arguments": args or {}}).encode() + b"\n")
    r = json.loads(f.readline())
    if "error" in r:
        raise OSError(r["error"]["desc"])
    return r["return"]


def box(d, cmd, timeout=120, check=True):
    pid = ga(d, "guest-exec", {"path": "/bin/bash", "arg": ["-c", cmd], "capture-output": True})["pid"]
    end = time.time() + timeout
    while time.time() < end:
        r = ga(d, "guest-exec-status", {"pid": pid})
        if r["exited"]:
            out = base64.b64decode(r.get("out-data", "")).decode("utf-8", "replace")
            err = base64.b64decode(r.get("err-data", "")).decode("utf-8", "replace")
            if check and r.get("exitcode"):
                raise RuntimeError(f"box: {cmd[:80]!r} gave {r.get('exitcode')}: {(err or out)[-600:]}")
            return out + ("" if check else err)
        time.sleep(0.3)
    raise RuntimeError(f"box: {cmd[:80]!r} still running after {timeout}s")


def control(d, path, data=None, timeout=30):
    """A call to the lab's control address, made from inside the lab's network."""
    r = subprocess.run(inside(d) + ["curl", "-sS", "-m", str(timeout), "-w", "\n%{http_code}", *(["--data-binary", "@-"] if data is not None else []), CONTROL + path],
                       input=data.encode() if data is not None else None, capture_output=True)
    body, _, code = r.stdout.decode("utf-8", "replace").rpartition("\n")
    if not code.startswith("2"):
        raise RuntimeError(f"control {path.split('?')[0]}: {code} {body[:300]} {r.stderr.decode()[:200]}")
    return body


def pc(d, n, script, timeout=120):
    return control(d, f"/run?ip={PC_IP(n)}&timeout={timeout}", script, timeout + 10)


def screen(d, vm):
    """Width, height and raw pixels of what is on that computer's screen."""
    ppm = f"{d}/{vm}.ppm"
    mon(d, vm, f"screendump {ppm}")
    raw = open(ppm, "rb").read()
    os.remove(ppm)
    w, h = map(int, re.match(rb"P6\s(\d+)\s(\d+)\s\d+\s", raw).groups())
    return w, h, raw[-w * h * 3:]


def shot(d, vm, out):
    w, h, px = screen(d, vm)
    rows = b"".join(b"\0" + px[y * w * 3:(y + 1) * w * 3] for y in range(h))
    ch = lambda t, b: struct.pack(">I", len(b)) + t + b + struct.pack(">I", zlib.crc32(t + b))
    open(out, "wb").write(b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + ch(b"IDAT", zlib.compress(rows)) + ch(b"IEND", b""))


# ---------------------------------------------------------------- hands: the same mouse and keyboard a person has
def qmp(d, vm, execute, **args):
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(30)
    s.connect(f"{d}/{vm}.qmp")
    f = s.makefile("rwb")
    f.readline()  # greeting
    for cmd, a in (("qmp_capabilities", {}), (execute, args)):
        f.write(json.dumps({"execute": cmd, "arguments": a}).encode())
        f.flush()
        while not {"return", "error"} & (r := json.loads(f.readline())).keys():
            pass  # events in between
        if "error" in r:
            raise OSError(r["error"]["desc"])
    s.close()
    return r["return"]


def send(d, vm, *events, pause=0.08):
    qmp(d, vm, "input-send-event", events=list(events))
    time.sleep(pause)


_button = lambda b, down: {"type": "btn", "data": {"button": b, "down": down}}
_key = lambda k, down: {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": k}}}


def move(d, vm, x, y, size=None):
    w, h = size or screen(d, vm)[:2]
    if not (0 <= x < w and 0 <= y < h):
        die(f"{x},{y} is off the {w}x{h} screen")
    send(d, vm, *({"type": "abs", "data": {"axis": a, "value": round(v * 32767 / (m - 1))}} for a, v, m in (("x", x, w), ("y", y, h))))


def click(d, vm, x, y, button="left", times=1):
    move(d, vm, x, y)
    for _ in range(times):
        send(d, vm, _button(button, True), pause=0.06)
        send(d, vm, _button(button, False))


def drag(d, vm, x, y, x2, y2):
    size = screen(d, vm)[:2]
    move(d, vm, x, y, size)
    send(d, vm, _button("left", True))
    for i in range(1, 11):
        move(d, vm, x + (x2 - x) * i // 10, y + (y2 - y) * i // 10, size)
    send(d, vm, _button("left", False))


def scroll(d, vm, x, y, notches):
    move(d, vm, x, y)
    wheel = "wheel-down" if notches > 0 else "wheel-up"
    for _ in range(abs(notches)):
        send(d, vm, _button(wheel, True), pause=0.01)
        send(d, vm, _button(wheel, False), pause=0.05)


NAMES = {" ": "spc", "\n": "ret", "\t": "tab", "-": "minus", "=": "equal", "[": "bracket_left", "]": "bracket_right", "\\": "backslash",
         ";": "semicolon", "'": "apostrophe", "`": "grave_accent", ",": "comma", ".": "dot", "/": "slash",
         "enter": "ret", "space": "spc", "win": "meta_l", "del": "delete", "pageup": "pgup", "pagedown": "pgdn", "escape": "esc"}
SHIFTED = dict(zip('~!@#$%^&*()_+{}|:"<>?', "`1234567890-=[]\\;',./"))


def chord(c):
    """The keys of a US keyboard that give this character, or None."""
    if c.isascii() and c.isupper():
        return ["shift", c.lower()]
    if c in SHIFTED:
        return ["shift", *chord(SHIFTED[c])]
    if c in NAMES:
        return [NAMES[c]]
    return [c] if c.isascii() and (c.isdigit() or c.islower()) else None


def press(d, vm, keys, pause=0.012):
    send(d, vm, *(_key(k, True) for k in keys), *(_key(k, False) for k in reversed(keys)), pause=pause)


def type_text(d, vm, text):
    if all(chord(c) for c in text):
        for c in text:
            press(d, vm, chord(c))
        return
    if vm == "box":
        die("only plain keyboard characters can be typed on the box")
    # Characters a US keyboard does not have: the person copies them from somewhere and pastes.
    b64 = base64.b64encode(text.encode()).decode()
    pc(d, int(vm[2:]), f"Set-Clipboard -Value ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{b64}')))")
    press(d, vm, ["ctrl", "v"])


def net_set(d, vm, how):
    """off: the cable is out. ok: normal. Anything else is a netem description of a bad connection."""
    qmp(d, vm, "set_link", name="n0", up=how != "off")
    if how != "off":
        shape = ["pfifo"] if how == "ok" else ["netem", *how.split()]
        sh(*inside(d), "tc", "qdisc", "replace", "dev", f"t-{vm}", "root", *shape, "limit", "20000")


# ---------------------------------------------------------------- versions of Ergon
REPO = "cayleb-james2008/ergon"


def version(d, ref, setup=None):
    """Moves the box to a release or branch through Coolify, the way an update or a rollback reaches a company, and puts that setup program on the download page."""
    found = subprocess.check_output(["git", "ls-remote", f"https://github.com/{REPO}", f"refs/tags/{ref}", f"refs/tags/{ref}^{{}}", f"refs/heads/{ref}"], text=True).splitlines()
    if not found:
        die(f"there is no tag or branch {ref}")
    sha = next((x for x in found if x.endswith("^{}")), found[0]).split()[0]
    os.makedirs(f"{d}/files", exist_ok=True)
    if setup:
        shutil.copy2(setup, f"{d}/files/Ergon-Setup.exe")
    elif any("refs/tags/" in x for x in found):
        sh("gh", "release", "download", ref, "-R", REPO, "-p", "Ergon-Setup.exe", "-p", "SHA256SUMS", "-D", f"{d}/files", "--clobber")
        sh("sha256sum", "--check", "--ignore-missing", "--quiet", "SHA256SUMS", cwd=f"{d}/files")
    else:
        print(f"{ref} is not a release: the setup program on the download page stays as it was (--setup FILE to change it)")
    t = time.time()
    # The image's own ERGON_MODEL_* wins over what admin.mjs saved, so without these the box quietly tests another model.
    model = json.load(open(f"{d}/company.json")).get("model", "deepseek-v4.1-flash")
    box(d, f""". /opt/ergon-box/box.conf
api() {{ curl -sS --fail-with-body -H "Authorization: Bearer $COOLIFY_TOKEN" -H 'Content-Type: application/json' "$@"; }}
for kv in ERGON_MODEL_BASE_URL=https://opencode.ai/zen/go/v1 ERGON_MODEL_ID={model}; do
  body="{{\\"key\\":\\"${{kv%%=*}}\\",\\"value\\":\\"${{kv#*=}}\\"}}"
  api -X PATCH http://127.0.0.1:8000/api/v1/applications/$ERGON_APP/envs -d "$body" >/dev/null 2>&1 || api -X POST http://127.0.0.1:8000/api/v1/applications/$ERGON_APP/envs -d "$body" >/dev/null
done
api -X PATCH http://127.0.0.1:8000/api/v1/applications/$ERGON_APP -d '{{"git_branch":"{ref}","git_commit_sha":"{sha}"}}' >/dev/null  # without the sha Coolify tags a release's image "HEAD" and the wait below never ends
api -X POST "http://127.0.0.1:8000/api/v1/deploy?uuid=$ERGON_APP&force=false" >/dev/null""")
    wanted = lambda: (lambda now: len(now) == 1 and sha in now[0] and "(healthy)" in now[0])(
        box(d, '. /opt/ergon-box/box.conf; docker ps --filter name=$ERGON_APP --format "{{.Image}} {{.Status}}"').splitlines())
    end = time.time() + 2400
    while not wanted():
        if time.time() > end:
            die(f"the box never came up on {ref} ({sha[:9]}); see Coolify's deployment log")
        time.sleep(15)
    print(f"the box runs {ref} ({sha[:9]}) after {time.time() - t:.0f}s")


# ---------------------------------------------------------------- scenarios
def fits(mb):
    """A lab must leave this computer usable: stay under 70% of its memory (LAB_MEM_CAP)."""
    m = dict(line.split(":", 1) for line in open("/proc/meminfo"))
    total, free = (int(m[k].split()[0]) // 1024 for k in ("MemTotal", "MemAvailable"))
    cap = float(os.environ.get("LAB_MEM_CAP", "0.7"))
    if total - free + mb > total * cap:
        die(f"not enough memory: {total - free} of {total} MB are in use, this needs {mb} MB more and the limit is {cap:.0%}. Stop a run (lab.py status) or start fewer computers.")


def up(path):
    s = json.load(open(path))
    run = s.get("run") or os.path.splitext(os.path.basename(path))[0]
    computers = s.get("computers")  # {"box": 6144, "pc1": 4096}: booted from disk with that much memory; left out: the golden copy as it was saved
    if alive(f"{run_dir(run)}/world.pid", "world.py"):
        stop(run)
    fits(sum(computers.values()) if computers is not None else sum(ram for ram, _ in vms(gold_dir(s["gold"])).values()))
    company = s.get("company") and os.path.join(os.path.dirname(os.path.abspath(path)), os.path.expanduser(s["company"]))
    start(s["gold"], run, company, computers)
    if s.get("ref"):
        version(run_dir(run), s["ref"], s.get("setup"))
    for vm, how in s.get("net", {}).items():
        net_set(run_dir(run), vm, how)


# ---------------------------------------------------------------- phones and other small devices
DEVICE_ENV = {**os.environ, "PATH": f"{LAB}/bin:{os.environ['PATH']}"}  # bin/ has the box's own Tailscale: 1.104 never got an answer from 1.106


def device(d, name):
    """A device on the mobile network with its own Tailscale, like a phone. Returns how to run a program on it."""
    n = f"{d}/net/{name}"
    if not alive(f"{n}.pid", "tailscaled"):
        os.makedirs(n, exist_ok=True)
        open(f"{n}/resolv.conf", "w").write("nameserver 100.100.100.100\nnameserver 1.1.1.1\noptions timeout:1\n")  # the company network's names first
        ip = f"10.77.0.{10 + zlib.crc32(name.encode()) % 240}"
        # Its own network and its own name servers; this computer's own resolver and message bus are hidden from it.
        p = subprocess.Popen(inside(d) + ["unshare", "-n", "-m", "sh", "-ec", f"""
for m in /run/dbus /run/systemd/resolve; do [ ! -d $m ] || mount -t tmpfs none $m; done
r=$(readlink -m /etc/resolv.conf); [ -e "$r" ] || touch "$r"; mount --bind {n}/resolv.conf "$r"
until ip link show eth0 >/dev/null 2>&1; do sleep 0.1; done
ip link set lo up; ip addr add {ip}/24 dev eth0; ip link set eth0 up; ip route add default via 10.77.0.1
exec tailscaled --statedir={n} --socket={n}/sock --port=0"""], env={**DEVICE_ENV, "SSL_CERT_FILE": f"{LAB}/ca/ca.pem", "TS_NO_LOGS_NO_SUPPORT": "true", "TS_DEBUG_MAX_QUEUES": "1"},
                             stdin=subprocess.DEVNULL, stdout=open(f"{n}.log", "ab"), stderr=subprocess.STDOUT, start_new_session=True)
        wait(10, name, lambda: os.readlink(f"/proc/{p.pid}/ns/net") not in [os.readlink(f"/proc/{i}/ns/net") for i in ("self", alive(f"{d}/world.pid", "world.py"))])
        v = f"v{zlib.crc32(name.encode()):x}"
        sh(*inside(d), "ip", "link", "add", v, "type", "veth", "peer", "name", "eth0", "netns", str(p.pid))
        sh(*inside(d), "ip", "link", "set", v, "master", "br-mobile", "up")
        open(f"{n}.pid", "w").write(str(p.pid))
        wait(20, f"{name}'s Tailscale", lambda: os.path.exists(f"{n}/sock"), f"{n}.log")
    return ["nsenter", "-t", open(f"{n}.pid").read(), "-U", "-n", "-m", "--preserve-credentials", f"--wdns={os.getcwd()}"]


# ---------------------------------------------------------------- golden copies
KEEP = ("company.json", "vms.json", "m365.json", "install.log")


def save(name):
    d, g = run_dir(name), gold_dir(name)
    t = time.time()
    for vm in vms(d):  # everything stops at the same moment, so no computer is ahead of another
        mon(d, vm, "stop")
    for vm in vms(d):
        if err := mon(d, vm, "savevm ready", 900):
            die(f"saving {vm}: {err}")
    new = g + ".new"
    shutil.rmtree(new, ignore_errors=True)
    os.makedirs(new)
    for vm in vms(d):
        reflink(f"{d}/{vm}.qcow2", f"{new}/{vm}.qcow2")
        mon(d, vm, "cont")
    for f in KEEP:
        if os.path.exists(f"{d}/{f}"):
            shutil.copy2(f"{d}/{f}", new)
    for sub in ("net", "files"):
        if os.path.isdir(f"{d}/{sub}"):
            shutil.copytree(f"{d}/{sub}", f"{new}/{sub}", ignore=shutil.ignore_patterns("sock", "*.log", "*.pid"))
    shutil.rmtree(g, ignore_errors=True)
    os.rename(new, g)
    print(f"saved {name} in {time.time() - t:.0f}s")


def start(name, run, company=None, computers=None):
    g, d = gold_dir(name), run_dir(run)
    if not os.path.isdir(g):
        die(f"no golden copy called {name}")
    t = time.time()
    if alive(f"{d}/world.pid", "world.py"):
        stop(run)
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d)
    sh("cp", "-r", "--reflink=always", g + "/.", d)
    if company:
        shutil.copy2(f"{company}/company.json", d)
        os.makedirs(f"{d}/share", exist_ok=True)
        shutil.copy2(f"{company}/pc.zip", f"{d}/share")
    json.dump([name, company, computers], open(f"{d}/from.json", "w"))
    if computers is not None:
        spec = vms(d)
        json.dump({vm: [ram, spec.get(vm, [0, 4])[1]] for vm, ram in computers.items()}, open(f"{d}/vms.json", "w"))
        new = [vm for vm in computers if not os.path.exists(f"{d}/{vm}.qcow2")]  # a PC the golden copy lacks is a brand-new one
        resume(run, new)
    else:
        saved(d)
    if company:
        pc(d, 1, f"""$ProgressPreference = 'SilentlyContinue'; $ErrorActionPreference = 'Stop'
Invoke-WebRequest -UseBasicParsing {CONTROL}/apps/pc.zip -OutFile C:\\ErgonPoll\\pc.zip
Expand-Archive C:\\ErgonPoll\\pc.zip C:\\ErgonPoll\\pc -Force
Remove-Item C:\\Shared\\*, $env:USERPROFILE\\Documents\\*, $env:USERPROFILE\\Downloads\\* -Recurse -Force -ErrorAction SilentlyContinue
Copy-Item C:\\ErgonPoll\\pc\\S\\* C:\\Shared -Recurse -Force
Copy-Item C:\\ErgonPoll\\pc\\me\\* $env:USERPROFILE -Recurse -Force
Remove-Item C:\\ErgonPoll\\pc, C:\\ErgonPoll\\pc.zip -Recurse""", 300)
    print(f"{run} is up in {time.time() - t:.0f}s")


def saved(d):
    """The golden copy's computers carry on from the moment they were saved."""
    world_up(d)
    spec = vms(d)
    for vm, (ram, cpus) in spec.items():
        vm_start(d, vm, ram, cpus, load="ready")
    for vm in spec:
        wait(120, f"{vm} to load", lambda: "paused" in mon(d, vm, "info status"), f"{d}/{vm}.log")
    for vm in spec:
        mon(d, vm, "cont")
    # The computers wake up where they were saved; put their clocks right, as a real one does after sleep.
    wait(60, "the box", lambda: box(d, f"date -s @{int(time.time())}", 20))
    for vm in spec:
        if vm != "box":
            wait(900, vm, lambda: pc(d, int(vm[2:]), f"Set-Date ([DateTimeOffset]::FromUnixTimeSeconds({int(time.time())}).LocalDateTime) | Out-Null; 'set'", 45))


def resume(run, new=()):
    """Turns a stopped lab on again where its people left it, the way real computers start in the morning."""
    d, t = run_dir(run), time.time()
    if alive(f"{d}/world.pid", "world.py"):
        stop(run)
    world_up(d)
    for vm, (ram, cpus) in (spec := vms(d)).items():
        if vm in new:
            import build
            build.build_pc(d, int(vm[2:]), ram)
        else:
            vm_start(d, vm, ram, cpus)
    if "box" in spec:
        wait(300, "the box", lambda: box(d, "systemctl is-active docker", 20))
    for vm in spec:
        if vm in new:
            import build
            build.ready_pc(d, int(vm[2:]))
        elif vm != "box":
            wait(900, vm, lambda: pc(d, int(vm[2:]), "hostname", 30).strip())  # Windows after a power cut on a busy computer
    print(f"{run} is up in {time.time() - t:.0f}s")


def stop(run):
    d = run_dir(run)
    pid = alive(f"{d}/world.pid", "world.py")
    for vm in vms(d):
        if p := alive(f"{d}/{vm}.pid", f"lab-{run}-{vm}"):
            os.kill(p, signal.SIGTERM)
    for f in os.listdir(f"{d}/net") if os.path.isdir(f"{d}/net") else []:
        if f.endswith(".pid") and (p := alive(f"{d}/net/{f}", "tailscaled")):
            os.kill(p, signal.SIGTERM)
        elif p := alive(f"{d}/net/{f}/phone.pid", "phone.mjs"):  # that device's browser
            os.kill(p, signal.SIGTERM)
    if pid:
        time.sleep(1)
        os.kill(pid, signal.SIGKILL)  # first process of its namespace, which ignores SIGTERM


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    b = sub.add_parser("build")
    b.add_argument("name")
    b.add_argument("--pcs", type=int, default=2)
    b.add_argument("--ref", default="main")
    b.add_argument("--installer", help="a local install-box.sh instead of the published one")
    b.add_argument("--setup", help="Ergon-Setup.exe for the PCs")
    b.add_argument("--company", help="a folder made by company.py: PC 1 becomes that employee's computer as it was before Ergon")
    for c, other in (("save", ["snapshot"]), ("stop", ["down"]), ("resume", []), ("reset", [])):
        sub.add_parser(c, aliases=other).add_argument("name")
    sub.add_parser("up").add_argument("scenario")
    p = sub.add_parser("version")
    p.add_argument("name")
    p.add_argument("ref")
    p.add_argument("--setup", help="an Ergon-Setup.exe to offer instead of the release's")
    for c, extra in (("click", ["x", "y"]), ("drag", ["x", "y", "x2", "y2"]), ("scroll", ["x", "y", "notches"]), ("type", ["text"]), ("key", ["keys"]), ("net", ["how"]), ("reboot", [])):
        p = sub.add_parser(c)
        p.add_argument("name")
        p.add_argument("vm")
        for e in extra:
            p.add_argument(e, **({"nargs": "+"} if e == "keys" else {} if e in ("text", "how") else {"type": int}))
        if c == "click":
            p.add_argument("--right", action="store_true")
            p.add_argument("--double", action="store_true")
    p = sub.add_parser("phone")
    p.add_argument("name")
    p.add_argument("device")
    p.add_argument("command", nargs=argparse.REMAINDER)
    s = sub.add_parser("start")
    s.add_argument("name")
    s.add_argument("--as", dest="run")
    s.add_argument("--company", metavar="DIR", help="a folder made by company.py --like: its people, mail and files replace the golden ones")
    sub.add_parser("status").add_argument("name", nargs="?")
    for c, extra in (("box", ["command"]), ("pc", ["n", "script"]), ("shot", ["vm", "file"])):
        p = sub.add_parser(c)
        p.add_argument("name")
        for e in extra:
            p.add_argument(e)
        p.add_argument("--timeout", type=int, default=120)
    o = sub.add_parser("open")
    o.add_argument("name")
    o.add_argument("vm")
    i = sub.add_parser("in")
    i.add_argument("name")
    i.add_argument("command", nargs=argparse.REMAINDER)
    v = sub.add_parser("device")
    v.add_argument("name")
    v.add_argument("device")
    v.add_argument("command", nargs=argparse.REMAINDER)
    n = sub.add_parser("_net")
    n.add_argument("dir")
    a = ap.parse_args()
    if a.cmd == "_net":
        return _net(a.dir)
    a.cmd = {"snapshot": "save", "down": "stop"}.get(a.cmd, a.cmd)
    if a.cmd == "up":
        return up(a.scenario)
    d = run_dir(a.name) if a.name else ""
    if a.cmd == "reset":
        was = json.load(open(f"{d}/from.json"))
        start(was[0], a.name, *was[1:])
    elif a.cmd == "version":
        version(d, a.ref, a.setup)
    elif a.cmd == "click":
        click(d, a.vm, a.x, a.y, "right" if a.right else "left", 2 if a.double else 1)
    elif a.cmd == "drag":
        drag(d, a.vm, a.x, a.y, a.x2, a.y2)
    elif a.cmd == "scroll":
        scroll(d, a.vm, a.x, a.y, a.notches)
    elif a.cmd == "type":
        type_text(d, a.vm, a.text)
    elif a.cmd == "key":
        for combo in a.keys:
            press(d, a.vm, [NAMES.get(k, k) for k in combo.lower().split("+")], 0.15)
    elif a.cmd == "net":
        net_set(d, a.vm, a.how)
    elif a.cmd == "reboot":
        mon(d, a.vm, "system_reset")
    elif a.cmd == "phone":
        sys.exit(subprocess.run(device(d, a.device) + ["node", f"{HERE}/phone.mjs", *a.command], env={**DEVICE_ENV, "LAB_RUN": d, "LAB_SOCK": f"{d}/net/{a.device}/sock", "LAB_PHONE": f"{d}/net/{a.device}"}).returncode)
    elif a.cmd == "build":
        import build
        build.build(a)
    elif a.cmd == "save":
        save(a.name)
    elif a.cmd == "start":
        start(a.name, a.run or a.name, a.company)
    elif a.cmd == "resume":
        resume(a.name)
    elif a.cmd == "stop":
        stop(a.name)
    elif a.cmd == "box":
        print(box(d, a.command, a.timeout, check=False), end="")
    elif a.cmd == "pc":
        print(pc(d, int(a.n), a.script, a.timeout), end="")
    elif a.cmd == "shot":
        shot(d, a.vm, a.file)
    elif a.cmd == "open":
        sys.exit(subprocess.run(["vncviewer", "-SecurityTypes", "None", "-RemoteResize=0", f"{d}/{a.vm}.vnc"]).returncode)
    elif a.cmd == "device":
        sys.exit(subprocess.run(device(d, a.device) + a.command, env={**DEVICE_ENV, "LAB_RUN": d, "LAB_SOCK": f"{d}/net/{a.device}/sock"}).returncode)
    elif a.cmd == "in":
        sys.exit(subprocess.run(inside(d) + a.command).returncode)
    elif a.cmd == "status":
        for r in [a.name] if a.name else sorted(os.listdir(f"{LAB}/run")) if os.path.isdir(f"{LAB}/run") else []:
            on = alive(f"{run_dir(r)}/world.pid", "world.py")
            print(r, "up" if on else "stopped", " ".join(vm for vm in vms(run_dir(r)) if alive(f"{run_dir(r)}/{vm}.pid", f"lab-{r}-{vm}")))


if __name__ == "__main__":
    main()
