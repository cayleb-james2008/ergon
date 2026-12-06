"""Builds a company from empty disks with the same steps a customer follows (docs/BOX-INSTALL.md), so the install itself is tested too."""
import json, os, shutil, subprocess, time

from lab import HERE, LAB, box, control, die, ga, inside, pc, reflink, run_dir, sh, stop, vm_start, vms, wait, world_up, alive

PUBLISHED = "https://raw.githubusercontent.com/cayleb-james2008/ergon/{}/deploy/box/install-box.sh"


def say(t0, *a):
    print(f"[{time.time() - t0:5.0f}s]", *a, flush=True)


def build(a):
    d, t0 = run_dir(a.name), time.time()
    if alive(f"{d}/world.pid", "world.py"):
        stop(a.name)
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(f"{d}/share")
    shutil.copy2(f"{LAB}/company.json", d)
    world_up(d)
    build_box(d, a, t0)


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
    open(f"{d}/install.log", "w").write(out)
    if "The company box is ready" not in out:
        die("the box install failed:\n" + out[-2500:])
    say(t0, "box installed")
