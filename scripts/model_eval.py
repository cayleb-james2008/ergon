#!/usr/bin/env python3
"""Real-model check of everyday tasks: did the agent get them right, and how
many prompt tokens did it spend? Compares Ergon builds on the same tasks.

    python3 scripts/model_eval.py --key-file ~/Desktop/opencode-go-key.txt \\
        --out eval.json old=/path/ergon-main new=/path/ergon-branch [--reps 2]
    python3 scripts/model_eval.py --key-file k a=ergon b=ergon --env b ERGON_NATIVE_TOOLS=1   # one build, two settings

The key is read from the file and handed to the server in its environment only;
it is never printed or written to the output. ERGON_ settings in the shell (for example ERGON_JSON_MODE=1 or
ERGON_REASONING_EFFORT=none) reach the server, so one build can be compared under different settings. The summary
also counts replies Ergon could not read and model calls that failed. Each build gets a fresh company,
five warm-up tasks (so per-person learning is active), then the tasks below. Every saved case (below) gets a company of
its own and no warm-up: what an earlier run taught the agent must not answer a later vague ask for it.

Mistakes kept as tests: --cases FILE runs saved cases too (evals/regressions.json, or what an administrator's
GET /api/improve/mistakes returns), each judged by the box's own checks (POST /api/improve/check) on the reply plus
everything the run wrote, and a case that asks for a readable reply also fails if any reply was unreadable on the way.
--cases-only skips the six tasks above.

Speed: --tasks speed runs five lookups and four quotes instead, and --interleave sets every build up first and
takes the tasks in turns, so a busy key slows all of them alike; the summary then gives each kind's median time,
model requests and cached share. One build can carry the settings (ERGON_LEAN_TOOLS=1, ERGON_BATCH_HINT=1,
ERGON_REASONING_EFFORT=first) as --env LABEL KEY=VALUE.
"""
import argparse, json, os, re, shutil, socket, subprocess, sys, tempfile, time, urllib.request

PASSWORD = "Model-Eval-Passphrase-2026!"
SETUP = "model-eval-setup"

SEED = {
    "jan.csv": "vendor,amount\nAcme,200.00\nBolt Supply,75.50\nAcme,150.00\nCedar Freight,410.25\n",
    "feb.csv": "vendor,amount\nBolt Supply,124.50\nAcme,99.99\nCedar Freight,89.75\n",
    "meeting-notes.md": "# Ops sync, Dec 4\nDana: we go with Northwind for the lobby chairs.\nSam will call Northwind by Dec 9 to confirm delivery.\n"
                        "Lena owns the invoice follow-up for order 1042, due Dec 11.\nOpen question: who covers installs on the 15th?\n",
    "msa.md": "# Master Services Agreement\n## Termination\nEither party may end this agreement with 30 days written notice.\n"
              "## Payment\nInvoices are due in 30 days.\n## Confidentiality\nBoth parties keep shared information private.\n",
}

SPEED_SEED = {
    "orders.csv": "job,item,qty,due,status\nRidgeway,oak desk,4,2026-12-14,ready\nHarbor,task chair,12,2026-12-15,open\nMaple School,student desk,22,2026-12-18,open\n",
    "prices.csv": "item,unit_price\noak desk,612.00\ntask chair,189.50\nstudent desk,148.00\nwhiteboard,370.00\nbookshelf,245.00\nstackable chair,68.00\n"
                  "conference table,1480.00\nfiling cabinet,212.00\n",
    "customers.csv": "customer,contact,discount_pct\nRidgeway,Dana Pruitt,10\nHarbor,Lee Soto,0\nMaple School,Karen Doyle,5\n",
    "order-1.csv": "item,qty\noak desk,4\ntask chair,10\nwhiteboard,2\n",
}

def _pricebook():
    """A 240-row price book (about 11 KB: three read windows), and what two of its SKUs cost."""
    price = lambda i: 20 + (i * 37) % 900 + 0.25 * (i % 4)
    rows = [f"SKU-{1000 + i},{['chair', 'desk', 'table', 'shelf', 'lectern', 'cabinet'][i % 6]} model {i},{['seating', 'desks', 'tables', 'storage'][i % 4]},{price(i):.2f},{7 + i % 5}" for i in range(240)]
    return "sku,item,category,unit_price,lead_days\n" + "\n".join(rows) + "\n", 6 * price(117) + 2 * price(203)


PRICEBOOK, PRICEBOOK_QUOTE = _pricebook()
SPEED_SEED["pricebook.csv"] = PRICEBOOK

# (name, task, check(workspace_dir, reply) -> bool)
TASKS = [
    ("vendor totals", "Total the amounts per vendor across jan.csv and feb.csv and save the result as vendor-totals.csv.",
     lambda w, r: _has(w, "vendor-totals.csv", ["449.99", "200", "500"]) and "acme" in _read(w, "vendor-totals.csv").lower()),
    ("meeting summary", "Summarize meeting-notes.md into decisions and action items with owners and due dates. Save it as meeting-summary.md.",
     lambda w, r: _has(w, "meeting-summary.md", ["Sam", "Lena", "Northwind"])),
    ("contract check", "Check msa.md: does it have termination, liability and payment clauses? Save what is missing as contract-check.md.",
     lambda w, r: _has(w, "contract-check.md", ["iabilit"])),
    ("thank-you note", "Write a short thank-you note to Acme for order 1042 and save it as thanks-acme.md.",
     lambda w, r: _has(w, "thanks-acme.md", ["1042"])),
    ("budget sheet", "Make a spreadsheet budget.csv with columns Item and Cost: coffee 4.50, paper 12.00, and a total row.",
     lambda w, r: _has(w, "budget.csv", ["16.5"])),
    ("biggest invoice", "Which vendor had the biggest single invoice in jan.csv? Just tell me the vendor and amount.",
     lambda w, r: "cedar" in r.lower() and "410.25" in r),
]

# The speed set: asks answered from a file or two (lookups) and priced papers (quotes). Totals worked out by hand:
# order-1 = 4 x 612 + 10 x 189.50 + 2 x 370 = 5083.00; Ridgeway = 4 x 612 less 10% = 2203.20; Maple = 22 x 148 less 5% = 3093.20.
SPEED_TASKS = [t for t in TASKS if t[0] == "biggest invoice"] + [
    ("open orders", "Which orders in orders.csv are still open, and which is due first?",
     lambda w, r: "harbor" in r.lower() and ("maple" in r.lower() or "two" in r.lower())),
    ("follow-up owner", "Who owns the invoice follow-up for order 1042, and when is it due?",
     lambda w, r: "lena" in r.lower() and "11" in r),
    ("notice period", "How many days written notice does either side need to end the MSA?",
     lambda w, r: "30" in r),
    ("chair price", "What is the unit price of a task chair in prices.csv?",
     lambda w, r: "189.5" in r),
    ("price an order", "Price order-1.csv from prices.csv: a line total for each item and a TOTAL row. Save it as quote-1.csv.",
     lambda w, r: _has(w, "quote-1.csv", ["5083"])),
    ("ridgeway quote", "Make a quote for the Ridgeway job from orders.csv and prices.csv, with their discount from customers.csv. Save it as quote-ridgeway.csv.",
     lambda w, r: _has(w, "quote-ridgeway.csv", ["2203.2"])),
    ("maple email", "Write the quote email to Karen at Maple School for their desk order, priced from prices.csv with their discount. Save it as quote-email-maple.md.",
     lambda w, r: _has(w, "quote-email-maple.md", ["3093.2", "Karen"])),
    ("big price book", "Quote 6 of SKU-1117 and 2 of SKU-1203 for Harbor from pricebook.csv. Save it as quote-harbor.csv with a TOTAL row.",
     lambda w, r: _has(w, "quote-harbor.csv", [f"{PRICEBOOK_QUOTE:.2f}"])),
]
KIND = {"biggest invoice": "lookup", "open orders": "lookup", "follow-up owner": "lookup", "notice period": "lookup", "chair price": "lookup",
        "price an order": "quote", "ridgeway quote": "quote", "maple email": "quote", "big price book": "quote"}


def _read(w, name):
    try:
        return open(os.path.join(w, name), encoding="utf-8", errors="replace").read()
    except OSError:
        return ""


def _has(w, name, needles):
    text = _read(w, name)
    return bool(text) and all(n in text or n in text.replace(",", "") for n in needles)


TROUBLE = {}
CASES = []
RUN = {}  # what the current task started from, for judging a saved case


def load_cases(path):
    data = json.load(open(path))
    return [c for c in (data["cases"] if isinstance(data, dict) else data) if c.get("request") and c.get("checks")]


def snapshot(work):
    """Every visible file in the workspace, folders included (a run may make a `drafts/` folder), as text."""
    out = {}
    for d, dirs, files in os.walk(work):
        dirs[:] = [x for x in dirs if not x.startswith(".")]
        for n in files:
            rel = os.path.relpath(os.path.join(d, n), work)
            if not n.startswith("."):
                out[rel] = _read(work, rel)
    return out


def made_by_run(work):
    """The reply's companions: every file the run wrote or changed, as text the checks can read."""
    before = RUN.get("files", {})
    now = snapshot(work)
    return "".join(f"\n[wrote {n}]\n{txt}" for n, txt in now.items() if before.get(n) != txt)


def case_check(case, admin):
    def check(work, reply):
        out = reply + made_by_run(work)
        st, js = admin.req("POST", "/api/improve/check", {"checks": case["checks"], "output": out})
        passed = js.get("passed", []) if st == 200 else []
        wants_readable = any(k.get("type") == "readable" for k in case["checks"])
        # A reply that had to be asked for again is the very mistake the case keeps.
        unreadable = trouble(RUN["data"])[0] - RUN["garbled"]
        return len(passed) == len(case["checks"]) and all(passed) and not (wants_readable and unreadable)
    return check


def trouble(data):
    """How many replies Ergon could not read, and model calls that failed, as the box recorded them."""
    path = os.path.join(data, "company", "improve", "signals.jsonl")
    rows = [json.loads(l) for l in open(path) if l.strip()] if os.path.exists(path) else []
    count = lambda kind: sum(1 for r in rows if r.get("kind") == kind and str(r.get("target", "")).startswith("model:"))
    return count("garbled"), count("error")


def model_requests(data, since):
    """The model requests the box logged after byte `since` of its log: (count, prompt tokens, cached, written, seconds, rows)."""
    path = os.path.join(data, "logs", "ergon.log")
    text = open(path, "rb").read()[since:].decode(errors="replace") if os.path.exists(path) else ""
    rows = [[int(x) for x in r] for r in re.findall(r"call ergon-\S+: (\d+) ms, (\d+) tokens in \((\d+) cached\), (\d+) out", text)]
    return len(rows), sum(r[1] for r in rows), sum(r[2] for r in rows), sum(r[3] for r in rows), sum(r[0] for r in rows) / 1000, rows


def model_log(data, since, last=12):
    """The last few lines the box logged about the model after byte `since` of its log (calls, retries, failures)."""
    path = os.path.join(data, "logs", "ergon.log")
    text = open(path, "rb").read()[since:].decode(errors="replace") if os.path.exists(path) else ""
    return [l[:260] for l in text.splitlines() if "ergon::model" in l][-last:]


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Api:
    def __init__(self, port):
        self.base, self.cookie = f"http://127.0.0.1:{port}", None

    def req(self, method, path, body=None, timeout=900):
        data = json.dumps(body).encode() if body is not None else None
        r = urllib.request.Request(self.base + path, data=data, method=method)
        r.add_header("Content-Type", "application/json")
        r.add_header("Origin", self.base)
        if self.cookie:
            r.add_header("Cookie", self.cookie)
        try:
            resp = urllib.request.urlopen(r, timeout=timeout)
        except urllib.error.HTTPError as e:
            resp = e
        if sc := resp.headers.get("Set-Cookie"):
            self.cookie = sc.split(";")[0]
        raw = resp.read()
        return resp.status, (json.loads(raw) if raw else {})


class Box:
    """One running Ergon: a company, an administrator, a person (Erin) and the seeded files (`seed`: a case may bring
    its own). `warm` adds five warm-up chats so per-person learning is active."""

    def __init__(self, label, binary, key, args, warm, seed=None):
        self.keep = args.keep
        self.data = tempfile.mkdtemp(prefix=f"ergon-eval-{label}-")
        port = free_port()
        env = dict(os.environ, ERGON_MODEL_API_KEY=key, ERGON_MODEL_BASE_URL=args.base_url, ERGON_MODEL_ID=args.model,
                   ERGON_SETUP_CODE=SETUP, ERGON_LOG_STDERR="0", **dict(kv.split("=", 1) for l, kv in args.env if l == label))
        log = open(os.path.join(self.data, "server.log"), "ab")
        self.proc = subprocess.Popen([binary, "--no-open", "--host", "127.0.0.1", "--port", str(port), "--data", self.data],
                                     env=env, stdout=log, stderr=log, start_new_session=True)
        self.admin = Api(port)
        for _ in range(100):
            try:
                if self.admin.req("GET", "/api/health", timeout=2)[0] == 200:
                    break
            except OSError:
                time.sleep(0.2)
        self.admin.req("POST", "/api/auth/setup", {"username": "admin", "password": PASSWORD, "display_name": "Ada",
                                                   "email": "admin@eval.example", "setup_code": SETUP})
        self.admin.req("POST", "/api/auth/users", {"username": "emp", "password": PASSWORD, "role": "office",
                                                   "display_name": "Erin", "email": "erin@eval.example"})
        self.emp = Api(port)
        st, _ = self.emp.req("POST", "/api/auth/login", {"username": "emp", "password": PASSWORD})
        assert st == 200, "employee sign-in failed"
        for name, content in (SEED if seed is None else seed).items():
            self.emp.req("POST", "/api/files/upload", {"path": name, "content": content})
        self.pdir = os.path.join(self.data, "people", "erin")
        self.work = os.path.join(self.pdir, "workspace")
        if warm:
            for i in range(5):
                self.emp.req("POST", "/api/chat", {"thread_id": "main", "message": f"Write a one-line note warmup-{i}.md that says hello."})

    def close(self):
        self.trouble = trouble(self.data)
        self.proc.terminate()
        self.proc.wait(10)
        if not self.keep:
            shutil.rmtree(self.data, ignore_errors=True)


def run_one(box, label, rep, name, task, check):
    """One ask in a thread of its own (an earlier ask must not explain a vague one), judged by `check`."""
    work = box.work
    RUN.update(data=box.data, files=snapshot(work), garbled=trouble(box.data)[0])
    ledger = os.path.join(box.pdir, "usage_ledger.jsonl")
    before = len(open(ledger).read().splitlines()) if os.path.exists(ledger) else 0
    logpath = os.path.join(box.data, "logs", "ergon.log")
    logged = os.path.getsize(logpath) if os.path.exists(logpath) else 0
    t0 = time.time()
    st, js = box.emp.req("POST", "/api/chat", {"message": task})
    secs = time.time() - t0
    msgs = js.get("messages", []) if isinstance(js, dict) else []
    reply = next((m["content"] for m in reversed(msgs) if m.get("role") == "assistant"), "")
    error = js.get("error", "") if isinstance(js, dict) else str(js)[:300]
    lines = open(ledger).read().splitlines()[before:] if os.path.exists(ledger) else []
    usage = [json.loads(l)["usage"] for l in lines if l.strip()]
    ok = st == 200 and check(work, reply)
    steps = [m["content"][:160] for m in msgs[-14:] if m.get("role") == "step"]
    res = {"task": name, "rep": rep, "ok": ok, "status": st, "secs": round(secs, 1),
           "prompt_tokens": sum(u.get("prompt_tokens", 0) for u in usage),
           "cached_tokens": sum(u.get("cached_tokens", 0) for u in usage),
           "completion_tokens": sum(u.get("completion_tokens", 0) for u in usage),
           "requests": (req := model_requests(box.data, logged))[0], "model_secs": round(req[4], 1), "model_calls": req[5],
           "trace": [m["content"].split("\n")[0][:60] for m in msgs if m.get("role") == "step"],
           "calls": sum(u.get("calls", 0) for u in usage), "reply": reply[:300], "steps": steps}
    print(f"{label:>4} {name:<16} rep{rep} {'PASS' if ok else 'FAIL'} {secs:5.1f}s "
          f"{res['prompt_tokens']:>7} prompt tokens, {res['calls']} calls, {res['requests']} model requests, {res['model_secs']} s of model time", flush=True)
    if st != 200 or not reply:  # a run that ended in an error has no reply: say what the box said and what it logged
        print(f"       no answer: HTTP {st}, error {str(error)[:400]!r}", flush=True)
        for line in model_log(box.data, logged):
            print(f"       log: {line}", flush=True)
    if not ok and name.startswith("case "):
        print(f"       reply ({len(reply.split())} words): {reply[:700]!r}", flush=True)
        for step in steps[-8:]:
            print(f"       step: {step!r}", flush=True)
    # Back to the seeded workspace: drop what the task made, put back what it changed.
    for f, txt in snapshot(work).items():
        if f not in RUN["files"]:
            os.remove(os.path.join(work, f))
        elif RUN["files"][f] != txt:
            open(os.path.join(work, f), "w", encoding="utf-8").write(RUN["files"][f])
    for d, _, _ in os.walk(work, topdown=False):
        if d != work and not any(x.startswith(".") for x in os.path.relpath(d, work).split(os.sep)):
            try:
                os.rmdir(d)
            except OSError:
                pass
    return res


def tasks_and_seed(args):
    return (SPEED_TASKS, {**SEED, **SPEED_SEED}) if args.tasks == "speed" else (TASKS, None)


def run_build(label, binary, key, args):
    results, bad = [], [0, 0]
    tasks, seed = tasks_and_seed(args)
    if not args.cases_only:  # the everyday tasks share one warmed-up company
        box = Box(label, binary, key, args, warm=True, seed=seed)
        try:
            for rep in range(args.reps):
                results += [run_one(box, label, rep, name, task, check) for name, task, check in tasks]
        finally:
            box.close()
            bad = [bad[0] + box.trouble[0], bad[1] + box.trouble[1]]
    # A saved case gets a new company every time: what an earlier repeat taught the agent (its memory, its
    # lessons, its receipts) would otherwise answer the vague ask for it.
    for rep in range(args.case_reps or args.reps):
        for c in CASES:
            box = Box(label, binary, key, args, warm=False, seed=c.get("files"))
            try:
                results.append(run_one(box, label, rep, f"case {c['id']}", c["request"], case_check(c, box.admin)))
            finally:
                box.close()
                bad = [bad[0] + box.trouble[0], bad[1] + box.trouble[1]]
    TROUBLE[label] = tuple(bad)
    return results


def run_interleaved(builds, key, args):
    """Every build gets its own warmed-up company first, then the tasks go round: each task on each build, one
    after the other, the order turning every time. A key that is busy for ten minutes slows every build alike."""
    tasks, seed = tasks_and_seed(args)
    boxes = {label: Box(label, binary, key, args, warm=True, seed=seed) for label, binary in builds}
    report = {label: [] for label in boxes}
    try:
        turn = 0
        for rep in range(args.reps):
            for name, task, check in tasks:
                labels = list(boxes)
                labels = labels[turn % len(labels):] + labels[:turn % len(labels)]
                turn += 1
                for label in labels:
                    report[label].append(run_one(boxes[label], label, rep, name, task, check))
    finally:
        for label, box in boxes.items():
            box.close()
            TROUBLE[label] = tuple(box.trouble)
    return report


def speed_summary(report):
    """Per build and kind of ask: passes, middle and slowest times, model requests, and how much of the prompt was cached."""
    med = lambda xs: sorted(xs)[len(xs) // 2] if xs else 0
    for label, rs in report.items():
        for kind in ("lookup", "quote"):
            mine = [r for r in rs if KIND.get(r["task"]) == kind]
            if not mine:
                continue
            ms = [c[0] / 1000 for r in mine for c in r["model_calls"]]
            tok = sum(r["prompt_tokens"] for r in mine)
            print(f"{label:>8} {kind:<6} {sum(r['ok'] for r in mine):>2}/{len(mine):<2} passed  median {med([r['secs'] for r in mine]):5.1f} s  "
                  f"slowest {max(r['secs'] for r in mine):5.1f} s  {sum(r['requests'] for r in mine) / len(mine):4.1f} requests  "
                  f"{med(ms):4.1f} s per request  {tok // max(sum(r['requests'] for r in mine), 1):>5} prompt tokens each  "
                  f"{100 * sum(r['cached_tokens'] for r in mine) // max(tok, 1)}% cached")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("builds", nargs="+", help="label=/path/to/ergon")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--base-url", default="https://opencode.ai/inference/go/openai/v1")
    ap.add_argument("--model", default="deepseek-v4.1-flash")
    ap.add_argument("--reps", type=int, default=2)
    ap.add_argument("--cases", help="JSON of saved mistakes to run as extra tasks")
    ap.add_argument("--cases-only", action="store_true", help="run only the saved cases")
    ap.add_argument("--only", help="run only the saved cases with these ids (comma separated)")
    ap.add_argument("--case-reps", type=int, default=0, help="repeats for each saved case (default: --reps)")
    ap.add_argument("--cases-strict", action="store_true",
                    help='exit 1 when a saved case fails every repeat: a fixed mistake is back (cases marked "open" are listed, not counted)')
    ap.add_argument("--min-pass", type=float, default=0, help="exit 1 when any build passes less than this share of its tasks")
    ap.add_argument("--tasks", choices=["everyday", "speed"], default="everyday", help="speed: five lookups and four quotes")
    ap.add_argument("--interleave", action="store_true", help="take the tasks in turns on every build (needs --tasks, not --cases)")
    ap.add_argument("--out")
    ap.add_argument("--keep", action="store_true")
    ap.add_argument("--env", nargs=2, action="append", default=[], metavar=("LABEL", "KEY=VALUE"), help="a setting for one build only")
    args = ap.parse_args()
    key = open(os.path.expanduser(args.key_file)).read().strip()
    CASES.extend(c for c in (load_cases(args.cases) if args.cases else []) if not args.only or c["id"] in args.only.split(","))
    builds = [b.split("=", 1) for b in args.builds]
    if args.interleave:
        report = run_interleaved(builds, key, args)
    else:
        report = {label: run_build(label, binary, key, args) for label, binary in builds}
    print()
    if args.tasks == "speed":
        speed_summary(report)
    for label, rs in report.items():
        n = len(rs)
        print(f"{label}: {sum(r['ok'] for r in rs)}/{n} passed, "
              f"{sum(r['prompt_tokens'] for r in rs) // max(n, 1)} prompt tokens per task, "
              f"{sum(r['secs'] for r in rs) / max(n, 1):.1f} s per task, "
              f"{TROUBLE[label][0]} unreadable replies, {TROUBLE[label][1]} model failures")
    back, still_open = {}, {}
    known = {c["id"] for c in CASES if c.get("open")}
    for label, rs in report.items():
        for case in {r["task"] for r in rs if r["task"].startswith("case ")}:
            mine = [r for r in rs if r["task"] == case]
            if not any(r["ok"] for r in mine):
                (still_open if case[5:] in known else back).setdefault(label, []).append(case[5:])
        if label in back:
            print(f"{label}: saved cases that failed every repeat: {', '.join(sorted(back[label]))}")
        if label in still_open:
            print(f"{label}: known open cases (not counted): {', '.join(sorted(still_open[label]))}")
    if args.out:
        json.dump(report, open(args.out, "w"), indent=1)
    return int(any(sum(r["ok"] for r in rs) < args.min_pass * len(rs) for rs in report.values()) or (args.cases_strict and bool(back)))


if __name__ == "__main__":
    sys.exit(main())
