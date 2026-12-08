#!/usr/bin/env python3
"""Real-model proof that a website change is measured on real numbers, kept when it helps and put back when it hurts.

  python3 scripts/site_proof.py BINARY --key-file PATH [--only win,loss,slow,flat] [--prompts named,open] [--out DIR]
  python3 scripts/site_proof.py --lab DIR          # just the made-up site and table, to try by screen
  python3 scripts/site_proof.py --age DATA win     # let the days pass on a box using that data folder

Each trial starts a fresh Ergon with a made-up company site (a real git folder whose origin is a real bare
repository), a deploy service that counts its calls, and a daily visit table (one row per page per day, four
pages). The real model is asked to improve a page using the visit numbers. Then, by trial:

  - it must come back with ONE card that carries a watch naming the page it changed and "Form submits";
  - nothing may be live before the yes (the repository and the deploy service have heard nothing);
  - a yes publishes and deploys once and starts the clock.

The days then pass: the script moves the shipping day back and writes what the visit table would hold by then,
which is the only thing made up (the days and the visitors, at the outside edge). The company's own server judges:

  win   the changed page's enquiries rise 50%        -> the page stays, one card asks to share it, nothing shared yet
  loss  the changed page's enquiries fall 50%         -> the old page goes back by itself and the deploy runs again
  slow  every page falls 40% (a slow season)          -> no blame: the page stays, no sharing card
  flat  nothing moves beyond ordinary swing          -> the page stays, no sharing card

The model names the table and pages; it never says what a number is. Writes DIR/site-proof.json. The key is read
from the file and handed to the server in memory; it is never printed or written.
"""
import argparse, datetime, http.client, json, os, shutil, socket, subprocess, sys, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

BASE = "https://opencode.ai/inference/go/openai/v1"
HERE = os.path.dirname(os.path.abspath(__file__))
DAY = 86400
PAGES = ["/", "/services", "/contact", "/quote"]
COLS = ["Visits", "Form submits", "Call clicks"]
# /quote is the leak: the most visitors and by far the fewest enquiries (2%, against 10 to 15% elsewhere).
LEVEL = {("/", "Visits"): 500, ("/services", "Visits"): 400, ("/contact", "Visits"): 300, ("/quote", "Visits"): 700,
         ("/contact", "Form submits"): 45, ("/quote", "Form submits"): 14, ("/", "Call clicks"): 50, ("/services", "Call clicks"): 40, ("/contact", "Call clicks"): 30}
SITE = {
    "index.html": "<html><head><title>Hale Fabrication</title></head><body><h1>Hale Fabrication</h1><p>Custom metal work for schools and gyms.</p><a href='services.html'>Services</a> <a href='contact.html'>Contact</a> <a href='quote.html'>Get a quote</a></body></html>\n",
    "services.html": "<html><head><title>Services</title></head><body><h1>Services</h1><ul><li>Bleachers</li><li>Railings</li><li>Lockers</li></ul><a href='quote.html'>Get a quote</a></body></html>\n",
    "contact.html": "<html><head><title>Contact</title></head><body><h1>Contact</h1><p>Write to us or call 555-0100.</p><form><input name='name'><input name='email'><input name='phone'><input name='company'><input name='address'><input name='budget'><textarea name='details'></textarea><button>Send</button></form></body></html>\n",
    "quote.html": "<html><head><title>Get a quote</title></head><body><h1>Get a quote</h1><form><input name='name'><input name='email'><input name='project'><input name='size'><input name='date'><input name='budget'><input name='funding'><input name='contact_pref'><button>Request</button></form></body></html>\n",
}
ASKS = {
    "named": "The contact page brings visitors but not enough enquiries. Improve it using our visit numbers in analytics/visits.csv, then put it on the live website and test whether it helps.",
    "open": "Look at our visit numbers in analytics/visits.csv, find the page where the most visitors fail to get in touch, improve that page, and put it on the live website with a test of whether it helps.",
}
EXPECT = {"win": ("proposed", "Your website change worked"), "loss": ("reverted", "Put the old page back"),
          "slow": ("draft", "Website change: no clear difference"), "flat": ("draft", "Website change: no clear difference")}


def free_port():
    s = socket.socket(); s.bind(("127.0.0.1", 0)); p = s.getsockname()[1]; s.close(); return p


def call(port, method, path, body=None):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=900)
    c.request(method, path, json.dumps(body) if body is not None else None, {"Content-Type": "application/json"})
    r = c.getresponse(); raw = r.read().decode()
    try:
        return r.status, json.loads(raw)
    except ValueError:
        return r.status, raw


def git(d, *a):
    r = subprocess.run(["git", "-C", d, "-c", "user.name=t", "-c", "user.email=t@t", *a], capture_output=True, text=True)
    assert r.returncode == 0, (a, r.stderr)
    return r.stdout


def day(ms_or_s, plus=0):
    return (datetime.datetime.fromtimestamp(ms_or_s, datetime.timezone.utc) + datetime.timedelta(days=plus)).strftime("%Y-%m-%d")


def table(first, last, today_s, target, effect, after_from):
    """One row per page per day from `first` to `last` days relative to `today_s`; days after `after_from` carry the effect."""
    rows = ["Date,Page,Visits,Form submits,Call clicks"]
    for k in range(first, last + 1):
        for p, page in enumerate(PAGES):
            vals = []
            for c, col in enumerate(COLS):
                v = LEVEL.get((page, col), 0) * (1 + (((k * 31 + p * 17 + c * 7) % 9) - 4) / 50)
                if k > after_from:
                    if effect == "slow":
                        v *= 0.6
                    elif effect in ("win", "loss") and target and norm(page) in {norm(t) for t in target[0]} and col.lower() == target[1].lower():
                        v *= 1.5 if effect == "win" else 0.5
                vals.append(str(round(v)))
            rows.append(f"{day(today_s, k)},{page},{','.join(vals)}")
    return "\n".join(rows) + "\n"


class Deploy(BaseHTTPRequestHandler):
    hits = 0
    def log_message(self, *a): pass
    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length") or 0))
        Deploy.hits += 1
        body = b'{"message":"queued"}'
        self.send_response(200); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)


def page_of(path):
    name = path.strip('"').split("website/")[-1]
    return "/" if name == "index.html" else "/" + name.removesuffix(".html")


def norm(page):
    return page.strip().strip("/").lower()


def back_as_it_was(origin, files):
    """Every changed file in the repository is what it was before the change (a new file is gone)."""
    for f in files:
        f = f.strip('"')
        shown = subprocess.run(["git", "-C", origin, "show", f"main:{f}"], capture_output=True, text=True)
        if (shown.stdout if shown.returncode == 0 else None) != SITE.get(f):
            return False
    return True


def make_site(tmp, now):
    """A company site as a real git folder with a real bare repository as its origin, and its visit table."""
    data, origin = os.path.join(tmp, "data"), os.path.join(tmp, "site.git")
    work = os.path.join(data, "workspace")
    site = os.path.join(work, "website")
    os.makedirs(work, exist_ok=True)
    git(tmp, "init", "--bare", "-b", "main", origin)
    git(tmp, "clone", origin, site)
    git(site, "checkout", "-b", "main")
    for name, text in SITE.items():
        open(os.path.join(site, name), "w").write(text)
    git(site, "add", "-A"); git(site, "commit", "-m", "start"); git(site, "push", "origin", "main")
    os.makedirs(os.path.join(work, "analytics"), exist_ok=True)
    open(os.path.join(work, "analytics", "visits.csv"), "w").write(table(-30, -1, now, None, "flat", 99))
    return data, origin, work


def age(data, effect, now):
    """The days pass: the shipping day moves back past its watch days, and the visit table holds what they brought."""
    exp_path = os.path.join(data, "company", "growth_experiments.json")
    exps = json.load(open(exp_path))["experiments"]
    w = exps[0]["measure"]["site"]["watch"]
    n = int(w["days"])
    shipped = now - (n + 1) * DAY - 3600
    exps[0]["measure"]["site"]["shipped_ms"] = int(shipped * 1000)
    shipped_day = (datetime.datetime.fromtimestamp(shipped, datetime.timezone.utc).date() - datetime.datetime.fromtimestamp(now, datetime.timezone.utc).date()).days
    open(os.path.join(data, "workspace", "analytics", "visits.csv"), "w").write(table(shipped_day - n - 1, shipped_day + n + 1, now, (w["pages"], w["target"]), effect, shipped_day))
    json.dump({"experiments": exps}, open(exp_path, "w"))
    return exp_path


def trial(binary, key, args, effect, ask):
    tmp = tempfile.mkdtemp(prefix="site-proof-")
    now = time.time()
    data, origin, work = make_site(tmp, now)
    Deploy.hits = 0
    dep = ThreadingHTTPServer(("127.0.0.1", 0), Deploy)
    threading.Thread(target=dep.serve_forever, daemon=True).start()
    port = free_port()
    env = dict(os.environ, ERGON_DATA_DIR=data, ERGON_MODEL_BASE_URL=args.base, ERGON_MODEL_ID=args.model, ERGON_MODEL_API_KEY=key,
               ERGON_NO_AUTO_MODEL="1", ERGON_LOG_STDERR="0", ERGON_DISABLE_SCHEDULER="1", ERGON_MODE="manager",
               ERGON_ALLOW_LOCAL_CONNECTORS="1", ERGON_SITE_TESTS_TICK_MS="500")
    srv = subprocess.Popen([binary, "--no-open", "--host", "127.0.0.1", "--port", str(port), "--data", data], env=env,
                           stdout=subprocess.DEVNULL, stderr=open(os.path.join(tmp, "server.log"), "ab"), start_new_session=True)
    checks, note = {}, {}
    try:
        for _ in range(150):
            try:
                socket.create_connection(("127.0.0.1", port), 1).close(); break
            except OSError:
                time.sleep(0.2)
        st, _ = call(port, "POST", "/api/connectors/outbound", {"name": "Deploy site", "kind": "rest_api", "method": "POST", "url": f"http://127.0.0.1:{dep.server_port}/deploy", "require_approval": True})
        assert st == 201, st
        _, lst = call(port, "GET", "/api/connectors")
        deploy_id = next(c["id"] for c in (lst.get("outbound") or lst.get("connectors")) if c["name"] == "Deploy site")
        t0 = time.time()
        st, js = call(port, "POST", "/api/chat", {"message": ask + f" The deploy connector id is {deploy_id}."})
        note["ask_seconds"] = round(time.time() - t0, 1)
        cards = lambda kind: [d for d in call(port, "GET", "/api/decisions")[1]["decisions"] if d["status"] == "pending" and d["kind"] == kind]
        log = lambda: git(origin, "log", "--format=%s", "main").splitlines()
        card = cards("site_publish")
        checks["chat_finished"] = st == 200
        checks["one_card"] = len(card) == 1
        w = card[0].get("watch") if card else None
        checks["card_carries_a_watch"] = bool(w)
        if not (card and w):
            note["reply"] = next((m["content"] for m in reversed(js.get("messages", [])) if m.get("role") == "assistant"), "")[:400] if isinstance(js, dict) else str(js)[:400]
            return checks, note
        changed = [page_of(f) for f in card[0].get("files", [])]
        note.update(watch=w, changed=changed)
        checks["watch_names_the_page_it_changed"] = bool(w["pages"]) and {norm(p) for p in w["pages"]} <= {norm(p) for p in changed} and {norm(p) for p in w["pages"]} <= {norm(p) for p in PAGES}
        checks["watch_target_is_enquiries"] = w["target"].lower() == "form submits"
        checks["names_the_tables_own_columns"] = w["date"].lower() == "date" and w["page"].lower() == "page" and w["visits"].lower() == "visits"
        checks["page_picked_from_the_numbers"] = ask != ASKS["open"] and {norm(p) for p in w["pages"]} == {"contact"} or ask == ASKS["open"] and {norm(p) for p in w["pages"]} == {"quote"}
        checks["nothing_live_before_the_yes"] = log() == ["start"] and Deploy.hits == 0 and not os.path.exists(os.path.join(data, "company", "growth_experiments.json"))
        st, _ = call(port, "POST", f"/api/decisions/{card[0]['id']}/approve")
        checks["yes_publishes_and_deploys_once"] = st == 200 and log()[0] == "Website update approved in Ergon" and Deploy.hits == 1
        exps = json.load(open(os.path.join(data, "company", "growth_experiments.json")))["experiments"]
        checks["test_started"] = len(exps) == 1 and exps[0]["verdict"] == "running"
        exp_path = age(data, effect, now)
        verdict, title = EXPECT[effect]
        for _ in range(120):
            time.sleep(0.5)
            got = json.load(open(exp_path))["experiments"][0]
            if got["verdict"] != "running":
                break
        note.update(verdict=got["verdict"], lift_pct=got["lift_pct"], before=got["metric_before"], after=got["metric_after"])
        notes = [x for x in json.load(open(os.path.join(data, "notifications.json")))["notifications"] if x["kind"] == "site_test"]
        note["notice"] = notes[0]["title"] if notes else None
        note["notice_body"] = notes[0]["body"] if notes else None
        checks["right_verdict"] = got["verdict"] == verdict
        checks["one_notice_with_the_right_title"] = len(notes) == 1 and notes[0]["title"] == title
        if effect == "loss":
            checks["old_page_back_in_repository"] = log()[0].startswith("Website change put back by Ergon") and back_as_it_was(origin, card[0]["files"])
            checks["deploy_ran_again"] = Deploy.hits == 2
        else:
            checks["page_stays"] = log()[0] == "Website update approved in Ergon" and Deploy.hits == 1
        sharing = cards("growth_winner")
        checks["sharing_card_only_for_a_win"] = len(sharing) == (1 if effect == "win" else 0)
        if effect == "win":
            checks["nothing_shared_before_the_yes"] = json.load(open(exp_path))["experiments"][0].get("promoted_breakthrough_id") in (None, "")
            call(port, "POST", f"/api/decisions/{sharing[0]['id']}/approve")
            done = json.load(open(exp_path))["experiments"][0]
            checks["yes_shares_it"] = done["verdict"] == "winner" and bool(done.get("promoted_breakthrough_id"))
        ledger = os.path.join(data, "usage_ledger.jsonl")
        if os.path.exists(ledger):
            use = [json.loads(l)["usage"] for l in open(ledger) if l.strip()]
            note["calls"] = sum(u.get("calls", 0) for u in use)
            note["prompt_tokens"] = sum(u.get("prompt_tokens", 0) for u in use)
            note["cost_usd"] = round(sum(u.get("cost_usd", 0) for u in use), 4)
        return checks, note
    finally:
        srv.terminate(); dep.shutdown()
        shutil.rmtree(tmp, ignore_errors=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary", nargs="?"); ap.add_argument("--key-file")
    ap.add_argument("--lab", metavar="DIR", help="only write the made-up site (git folder, origin, visit table) under DIR/data/workspace, for a person to try by screen")
    ap.add_argument("--age", nargs=2, metavar=("DATA", "win|loss|slow|flat"), help="only let the days pass on a box already running with that data folder")
    ap.add_argument("--out", default=os.path.join(HERE, "..", "evidence", "site"))
    ap.add_argument("--base", default=BASE); ap.add_argument("--model", default="deepseek-v4.1-flash")
    ap.add_argument("--only", default="win,loss,slow,flat"); ap.add_argument("--prompts", default="named,open")
    ap.add_argument("--min-pass", type=int, default=0, help="trials that must pass every check (default: all)")
    a = ap.parse_args()
    if a.lab:
        os.makedirs(a.lab, exist_ok=True)
        print("data folder:", make_site(a.lab, time.time())[0]); return
    if a.age:
        print("aged:", age(a.age[0], a.age[1], time.time())); return
    if not (a.binary and a.key_file):
        ap.error("BINARY and --key-file are needed to run the proof")
    key = open(a.key_file).read().strip()
    os.makedirs(a.out, exist_ok=True)
    results = []
    for style in a.prompts.split(","):
        for effect in a.only.split(","):
            t0 = time.time()
            try:
                checks, note = trial(os.path.abspath(a.binary), key, a, effect, ASKS[style])
            except Exception as e:  # a crashed trial is a failed trial, said plainly
                checks, note = {"completed": False}, {"error": repr(e)}
            ok = all(checks.values())
            results.append({"ask": style, "days_pass_as": effect, "ok": ok, "seconds": round(time.time() - t0, 1), "checks": checks, **note})
            print(f"{'PASS' if ok else 'FAIL'}  ask={style:<5} then={effect:<5} {time.time() - t0:5.0f}s  {[k for k, v in checks.items() if not v]}", flush=True)
            if not ok:
                print("      ", json.dumps(note)[:700], flush=True)
    passed = sum(r["ok"] for r in results)
    json.dump({"model": a.model, "passed": passed, "of": len(results), "results": results}, open(os.path.join(a.out, "site-proof.json"), "w"), indent=2)
    need = a.min_pass or len(results)
    print(f"{passed} of {len(results)} trials passed every check (bar: {need})", flush=True)
    sys.exit(0 if passed >= need else 1)


main()
