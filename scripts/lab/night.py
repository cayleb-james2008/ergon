#!/usr/bin/env python3
"""A night of first days: each round a different made-up company moves into the lab, an employee gets Ergon the real way
(invitation, setup, sign-in), asks for the work that is waiting, and something breaks on purpose meanwhile.

  night.py NAME [--as night] [--rounds 99] [--until 06:00] [--seed N ...] [--trouble KIND]

NAME is the golden copy to start from. Needs LAB_MODEL_KEY for the real model. Results: $ERGON_LAB_DIR/nights/DATE/report.md,
results.jsonl and every model exchange. Stops when `nights/stop` appears, and never starts a round without room for it.
Two nights run side by side when each has its own --as name.
"""
import argparse, datetime as dt, json, os, random, re, shutil, subprocess, sys, threading, time
import lab

HERE = os.path.dirname(os.path.abspath(__file__))
app = "docker ps -q --filter name=$(. /opt/ergon-box/box.conf; echo $ERGON_APP)"


def fault(secs, **f):
    lab.control(d, "/fault", json.dumps(f))
    time.sleep(secs)
    lab.control(d, "/fault", json.dumps({k: 0 for k in f}))


def pc_offline():
    lab.mon(d, "pc1", "set_link n0 off")
    time.sleep(90)
    lab.mon(d, "pc1", "set_link n0 on")


def full_disk():
    lab.box(d, "fallocate -l $(( $(df --output=avail -B1 / | tail -1) - 200000000 )) /filler")
    time.sleep(120)
    lab.box(d, "rm /filler")


TROUBLE = {
    "nothing breaks": lambda: None,
    "the server restarts": lambda: lab.box(d, "systemd-run --on-active=1 reboot"),
    "Ergon restarts": lambda: lab.box(d, f"docker restart $({app})"),
    "the PC is offline for 90 seconds": pc_offline,
    "Microsoft is down for a minute": lambda: fault(60, graph_down=True),
    "Microsoft says slow down": lambda: fault(60, throttle=6),
    "the AI model is down for 45 seconds": lambda: fault(45, model_down=True),
    "the server's disk is full for two minutes": full_disk,
}


def tool(*a, timeout):
    r = subprocess.run([sys.executable, f"{HERE}/{a[0]}", *a[1:]], capture_output=True, text=True, timeout=timeout)
    if r.returncode:
        raise RuntimeError(f"{' '.join(a[:3])}: {(r.stderr or r.stdout)[-700:]}")
    return r.stdout


def install():
    code = re.findall(r"ergonpair1\.[\w.-]+", open(f"{d}/m365.json").read())[-1]
    zone = json.load(open(f"{d}/company.json"))["zone"]
    out = lab.pc(d, 1, f"""$ProgressPreference = 'SilentlyContinue'
$f = "$env:USERPROFILE\\Downloads\\Ergon-Setup.exe"
Invoke-WebRequest -UseBasicParsing https://mail.{zone}/files/Ergon-Setup.exe -OutFile $f
$p = Start-Process $f -ArgumentList '--silent', '--code', '{code}' -PassThru
if (-not $p.WaitForExit(600000)) {{ 'setup never finished' }} else {{ "setup exit $($p.ExitCode)" }}""", 660)
    if "setup exit 0" not in out:
        raise RuntimeError(out[-500:])


def one(out, seed, trouble):
    co = f"{out}/{RUN}-company"
    shutil.rmtree(co, ignore_errors=True)
    r = {"seed": seed, "trouble": trouble, "jobs": [], "wrong": []}
    t = time.time()
    step = "making the company"
    try:
        r["company"] = tool("company.py", co, "--seed", str(seed), "--like", f"{lab.gold_dir(a.name)}/company.json", timeout=400).strip()
        step = "starting the lab"
        tool("lab.py", "start", a.name, "--as", RUN, "--company", co, timeout=1800)
        step = "inviting the employee"
        tool("lab.py", "device", RUN, "office-manager", "node", f"{HERE}/admin.mjs", timeout=400)
        step = "installing on the PC"
        install()
        r["ready_secs"] = round(time.time() - t)
        step = "doing the work"

        def later():
            time.sleep(random.Random(seed).randint(40, 240))
            r["broke_at"] = f"{dt.datetime.now():%H:%M:%S}"
            try:
                TROUBLE[trouble]()
            except Exception as e:
                r["wrong"].append(f"the lab could not break it: {e}")
        th = threading.Thread(target=later, daemon=True)
        th.start()
        tool("lab.py", "device", RUN, "office-manager", "node", f"{HERE}/work.mjs", timeout=5400)
        th.join(400)
        step = "the employee leaves"
        tool("lab.py", "device", RUN, "office-manager", "node", f"{HERE}/leave.mjs", timeout=300)
        step = "checking what left the company"
        if sent := json.loads(lab.control(d, "/outside")):
            r["wrong"].append(f"{len(sent)} mails left the company without anyone's yes: {[m['subject'] for m in sent][:3]}")
    except Exception as e:
        r["wrong"].append(f"{step}: {e}")
        try:
            lab.shot(d, "pc1", f"{out}/{seed}-pc.png")
        except Exception:
            pass
    if os.path.exists(f"{d}/work.jsonl"):
        r["jobs"] = [json.loads(l) for l in open(f"{d}/work.jsonl")]
    if os.path.exists(f"{d}/model.jsonl"):
        shutil.copy2(f"{d}/model.jsonl", f"{out}/{seed}-model.jsonl")
    r["secs"] = round(time.time() - t)
    if os.path.isdir(d):
        lab.stop(RUN)
        time.sleep(4)
    return r


def report(out, rounds):
    jobs = [j for r in rounds for j in r["jobs"]]
    good = [j for j in jobs if j["status"] == 200 and not j["missing"]]
    t = [f"# Night of {os.path.basename(out)}", "", f"{len(rounds)} companies, {len(jobs)} jobs asked, {len(good)} came back with every fact right.", ""]
    for r in rounds:
        ok = sum(j in good for j in r["jobs"])
        t += [f"## {r.get('company', 'no company')}", "", f"While they worked: {r['trouble']}. {ok} of {len(r['jobs'])} jobs right. {r['secs'] // 60} minutes. Seed {r['seed']}.", ""]
        t += [f"- {w}" for w in r["wrong"]]
        t += [f"- {j['title']}: " + (f"not found: {'; '.join(j['missing'])}. " if j["missing"] else "") + (f"ended with {j['status']}. " if j["status"] != 200 else "") + f"Said: {str(j['answer'])[:300]!r}" for j in r["jobs"] if j not in good]
        t += [f"- {j['title']}: Ergon added {n!r}" for j in r["jobs"] for n in j.get("notes", [])]
        t.append("")
    open(f"{out}/report.md", "w").write("\n".join(t))


def room():
    mem = next(int(l.split()[1]) for l in open("/proc/meminfo") if l.startswith("MemAvailable")) / 2**20
    # Waiting a little longer behind other people's builds beats a round that only measures them.
    return mem > 15 and os.getloadavg()[1] < 1.5 * os.cpu_count() and shutil.disk_usage(lab.LAB).free > 80e9


ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument("name")
ap.add_argument("--as", dest="run", default="night")
ap.add_argument("--rounds", type=int, default=99)
ap.add_argument("--until", help="no new round after this time, HH:MM")
ap.add_argument("--seed", type=int, nargs="+", help="these companies again, one round each")
ap.add_argument("--trouble", choices=TROUBLE)
a = ap.parse_args()
RUN, d = a.run, lab.run_dir(a.run)
out = f"{lab.LAB}/nights/{dt.date.today()}"
os.makedirs(out, exist_ok=True)
end = None
if a.until:
    end = dt.datetime.combine(dt.date.today(), dt.time.fromisoformat(a.until))
    end += dt.timedelta(end < dt.datetime.now())
results = lambda: [json.loads(l) for l in open(f"{out}/results.jsonl")] if os.path.exists(f"{out}/results.jsonl") else []
for seed in a.seed or [random.randrange(10**6) for _ in range(a.rounds)]:
    while not room() and not os.path.exists(f"{lab.LAB}/nights/stop") and (not end or dt.datetime.now() < end):
        time.sleep(60)
    if os.path.exists(f"{lab.LAB}/nights/stop") or (end and dt.datetime.now() > end):
        break
    r = one(out, seed, a.trouble or list(TROUBLE)[seed % len(TROUBLE)])
    open(f"{out}/results.jsonl", "a").write(json.dumps(r) + "\n")
    report(out, results())
    print(f"{dt.datetime.now():%H:%M} {r.get('company')} | {r['trouble']} | {sum(not j['missing'] and j['status'] == 200 for j in r['jobs'])}/{len(r['jobs'])} | {r['wrong']}", flush=True)
