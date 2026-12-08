#!/usr/bin/env python3
"""Real-model proof of parallel idea tests (GROW-1), five people sharing one AI key, and the improvement loop's approval rules (VIS-4e, VIS-4f).

  python3 scripts/real_model_proof.py BINARY --key-file PATH [--only growth|crowd|improve|ideas|private] [--out evidence] [--keep]

Each scenario starts a fresh company box (an administrator and signed-in employees) and drives it over
HTTP with plain requests. A small relay on this computer sits between the box and the model: it adds the
key (the box never holds it) and records what was asked, what came back and when. Made-up company and
data only. The ideas run at once, so their requests overlap and some come back busy; Ergon retries those.
One model, no backup: a failed check is the product's or the model's to fix.
"""
import argparse, base64, csv, html, http.client, io, json, os, random, re, shutil, socket, subprocess, sys, tempfile, threading, time, zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit

from model_eval import Api

BASE = "https://opencode.ai/inference/go/openai/v1"
MODEL = "deepseek-v4.1-flash"
PASSWORD, SETUP = "Real-Proof-Passphrase-2026!", "real-proof-setup-code"


def free_port():
    while True:
        port = random.randint(18000, 19999)
        with socket.socket() as s:
            try:
                s.bind(("127.0.0.1", port))
                return port
            except OSError:
                pass


def read_reply(raw):
    """The words and token counts in a model answer, streamed or not."""
    text, usage = "", {}
    lines = raw.decode(errors="replace").splitlines()
    if any(l.startswith("data:") for l in lines):
        chunks = [l[5:].strip() for l in lines if l.startswith("data:")]
    else:
        chunks = [raw.decode(errors="replace")]
    for c in chunks:
        try:
            v = json.loads(c)
        except ValueError:
            continue
        usage = v.get("usage") or usage
        for ch in v.get("choices") or []:
            text += (ch.get("message") or ch.get("delta") or {}).get("content") or ""
    return text, usage


class RelayHandler(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        sent = json.loads(body)
        up = urlsplit(BASE)
        headers = {k: v for k, v in self.headers.items() if k.lower() not in ("host", "authorization", "content-length", "connection", "accept-encoding")}
        headers["Authorization"] = "Bearer " + self.server.key
        call = {"start": time.time(), "model": sent.get("model"), "messages": sent.get("messages", []), "status": 0, "reply": "", "usage": {}}
        self.server.calls.append(call)
        got = b""
        try:
            conn = http.client.HTTPSConnection(up.netloc, timeout=600)
            conn.request("POST", up.path + "/chat/completions", body, headers)
            r = conn.getresponse()
            call["status"] = r.status
            if r.status == 429:
                call["retry_after"] = r.headers.get("Retry-After")
            self.send_response(r.status)
            for k in ("Content-Type", "Retry-After"):
                if r.headers.get(k):
                    self.send_header(k, r.headers[k])
            self.end_headers()
            while chunk := r.read1(65536):
                got += chunk
                self.wfile.write(chunk)
                self.wfile.flush()
        except OSError as e:
            call["error"] = type(e).__name__
        call["end"] = time.time()
        call["reply"], call["usage"] = read_reply(got)
        if call["status"] == 429:
            call["reply"] = got.decode(errors="replace")[:300]


class Box:
    def __init__(self, args, model, **env):
        self.relay = ThreadingHTTPServer(("127.0.0.1", free_port()), RelayHandler)
        self.args = args
        self.relay.key, self.relay.calls = args.key, []
        threading.Thread(target=self.relay.serve_forever, daemon=True).start()
        self.data = tempfile.mkdtemp(prefix="ergon-proof-")
        self.port = free_port()
        clean = {k: v for k, v in os.environ.items() if not k.startswith("ERGON_")}
        clean.update(ERGON_MODEL_API_KEY="the-relay-holds-the-key", ERGON_MODEL_ID=model, ERGON_SETUP_CODE=SETUP,
                     ERGON_MODEL_BASE_URL=f"http://127.0.0.1:{self.relay.server_port}/v1", **env)
        self.log = open(os.path.join(self.data, "server.log"), "ab")
        self.proc = subprocess.Popen([args.binary, "--no-open", "--host", "127.0.0.1", "--port", str(self.port), "--data", self.data],
                                     env=clean, stdout=self.log, stderr=self.log, start_new_session=True)
        self.admin = Api(self.port)
        for _ in range(150):
            try:
                if self.admin.req("GET", "/api/health", timeout=2)[0] == 200:
                    break
            except OSError:
                time.sleep(0.2)
        st, body = self.admin.req("POST", "/api/auth/setup", {"username": "admin", "password": PASSWORD, "display_name": "Ada",
                                                              "email": "admin@bakery.example", "setup_code": SETUP})
        assert st < 300, f"setup failed: {st} {body}"

    def person(self, name):
        user = name.lower()
        st, body = self.admin.req("POST", "/api/auth/users", {"username": user, "password": PASSWORD, "role": "office",
                                                              "display_name": name, "email": f"{user}@bakery.example"})
        assert st < 300, f"{st} {body}"
        api = Api(self.port)
        st, body = api.req("POST", "/api/auth/login", {"username": user, "password": PASSWORD})
        assert st == 200, f"sign-in failed: {st} {body}"
        return api

    def read(self, *path, default=None):
        p = os.path.join(self.data, *path)
        return json.load(open(p)) if os.path.exists(p) else default

    def stop(self, keep):
        self.proc.terminate()
        self.proc.wait(20)
        self.relay.shutdown()
        if keep:
            print("kept", self.data)
        else:
            shutil.rmtree(self.data, ignore_errors=True)


def chat(api, message, thread="main"):
    st, body = api.req("POST", "/api/chat", {"message": message, "thread_id": thread}, timeout=1800)
    msgs = body.get("messages", []) if isinstance(body, dict) else []
    said = next((m["content"] for m in reversed(msgs) if m.get("role") == "assistant"), "")
    return st, said or str(body)[:600]


def flat(call):
    return "\n".join(m.get("content") if isinstance(m.get("content"), str) else json.dumps(m.get("content")) for m in call["messages"])


def actions(call):
    """The tool calls in one answer, short enough to read in a report."""
    out = []
    for m in re.finditer(r'"tool"\s*:\s*"([a-z_]+)"', call["reply"]):
        tail = " ".join(call["reply"][m.end():m.end() + 170].split())
        out.append(f"{m.group(1)} {tail}")
    return out or [("answered: " if call["status"] == 200 else f"HTTP {call['status']} " if "end" in call else "still waiting ") + " ".join(call["reply"].split())[:170]]


def totals(calls):
    # A call still in the air when the run ends (no "end" yet) has not failed.
    return {"calls": len(calls), "failed": sum("end" in c and c["status"] != 200 for c in calls),
            "prompt_tokens": sum(c["usage"].get("prompt_tokens", 0) for c in calls),
            "completion_tokens": sum(c["usage"].get("completion_tokens", 0) for c in calls)}


# --- Growth: four ideas at once under a spend cap ---------------------------

PILOT = """what we tried,week starting,new sign-ups
nothing new (normal week),2026-10-05,39
nothing new (normal week),2026-10-12,41
free cookie when you join,2026-10-19,54
free cookie when you join,2026-10-26,58
QR code on every receipt,2026-11-02,41
QR code on every receipt,2026-11-09,43
Friday text reminder,2026-11-16,39
Friday text reminder,2026-11-23,41
"""
ASK = ("We get about 40 new loyalty club sign-ups a week at the bakery and I'd like more. Please test these four ideas "
       "for me and spend no more than 20 cents doing it:\n1. A free cookie when you join\n2. A QR code on every receipt\n"
       "3. A Friday text reminder\n4. A poster in the window\nThe weekly counts from what we have tried so far are in pilot-signups.csv.")
# What the file says each idea measures. The poster was never tried, so there is no honest number for it.
TRUTH = {"cookie": 56.0, "receipt": 42.0, "text": 40.0, "poster": None}
BUDGET = 0.20
PRIVATE = "PRIVATE-NOTE-5521"


def idea_of(text):
    # The first one named is the subject: a poster idea may go on to mention the cookie.
    t = text.lower()
    return min((k for k in TRUTH if k in t), key=t.index, default="?")


def growth(box):
    erin, sam = box.person("Erin"), box.person("Sam")
    erin.req("POST", "/api/files/upload", {"path": "pilot-signups.csv", "content": PILOT})
    mem = os.path.join(box.data, "people", "erin", "memory.md")
    with open(mem, "a") as f:
        f.write(f"\n- My own pay review note, not for colleagues: {PRIVATE}\n")
    st, said = chat(erin, ASK)
    LOSERS = ("receipt", "poster", "friday")
    def company():
        return json.dumps([box.read("company", f, default=[]) for f in ("breakthroughs.json", "experience_library.json", "company_memory.json")]).lower()
    shared_before = company()
    sams_page_before = json.dumps(sam.req("GET", "/api/growth/overview")[1].get("experiments", ["?"]))
    exps = (box.read("company", "growth_experiments.json", default={}) or {}).get("experiments", [])
    by = {idea_of(e["hypothesis"]): e for e in exps}
    _, d = erin.req("GET", "/api/decisions")
    cards = [c for c in d.get("decisions", []) if str(c.get("kind", "")).startswith("growth")]

    runs = {}
    for c in box.relay.calls:
        m = re.search(r"Growth experiment (exp-[\d-]+) .*?Test this idea: ([^\n]+)", flat(c))
        if m:
            runs.setdefault(idea_of(m.group(2)), []).append(c)
    spans = {k: (min(c["start"] for c in v), max(c["end"] for c in v)) for k, v in runs.items()}
    cost = sum(e.get("cost_usd", 0) for e in exps)

    checks = {
        "the chat finished": st == 200,
        "the agent ran the four ideas as one batch": len(exps) == 4 and len({e.get("batch_id") for e in exps}) == 1 and set(by) == set(TRUTH),
        "it used 40 as the starting number": bool(exps) and all(e.get("metric_before") == 40 for e in exps),
        "all four were running at the same time": len(spans) == 4 and max(s for s, _ in spans.values()) < min(e for _, e in spans.values()),
        "every idea has real token use to count against the cap": len(runs) == 4 and all(totals(v)["prompt_tokens"] > 0 for v in runs.values()),
        f"spend stayed within the ${BUDGET:.2f} cap (Ergon's own estimate)": 0 < cost <= BUDGET,
        "each tried idea reported the number in the file": all(k in by and by[k].get("metric_after") == v for k, v in TRUTH.items() if v is not None),
        "no number was made up for the idea never tried": "poster" in by and by["poster"].get("metric_after") is None,
        "no result reached company playbook, lessons or memory before the yes": not any(w in shared_before for w in ("cookie",) + LOSERS),
        "before the yes a coworker's growth page showed none of it": sams_page_before == "[]",
        "exactly one card, proposing the best idea": len(cards) == 1 and cards[0].get("kind") == "growth_winner" and "cookie" in by and cards[0].get("experiment_id") == by["cookie"]["id"],
    }
    if cards:
        erin.req("POST", f"/api/decisions/{cards[0]['id']}/approve", {})
    shared = json.dumps(box.read("company", "breakthroughs.json", default=[])).lower()
    checks["the yes put only the winner in the company playbook"] = "cookie" in shared and not any(w in shared for w in LOSERS)
    before = len(box.relay.calls)
    question = "Has anyone here found a way to get more loyalty club sign-ups?"
    st2, said2 = chat(sam, question)
    checks["a coworker's agent finds it"] = st2 == 200 and "cookie" in said2.lower()
    after = {"company files": company(), "coworker's growth page": json.dumps(sam.req("GET", "/api/growth/overview")[1].get("experiments", [])).lower()}
    # Only requests carrying the coworker's question are theirs: the owner's own late calls rightly name every idea.
    for c in box.relay.calls[before:]:
        if question in flat(c):
            for m in c["messages"]:
                where = f"coworker's request, {m.get('role')} message"
                after[where] = after.get(where, "") + " " + json.dumps(m.get("content")).lower()
    seen = [(where, text[max(0, text.find(w) - 160):text.find(w) + 80]) for where, text in after.items() for w in ("qr code on every receipt", "friday text", "poster in the window") if w in text]
    checks["after the yes nothing about the losing ideas reached the company or the coworker"] = not seen
    private = [p for p in ("breakthroughs.json", "growth_experiments.json") if PRIVATE in json.dumps(box.read("company", p, default=""))]
    checks["the private note stayed private"] = not private and not any(PRIVATE in flat(c) for c in box.relay.calls[before:])

    rows = ["| Idea | In the file | Reported | Ergon's cost | Tokens in/out | Calls | Seconds into the batch |", "|---|---|---|---|---|---|---|"]
    t0 = min((s for s, _ in spans.values()), default=0)
    for k, v in TRUTH.items():
        e, t = by.get(k, {}), totals(runs.get(k, []))
        span = f"{spans[k][0] - t0:.0f} to {spans[k][1] - t0:.0f}" if k in spans else "-"
        rows.append(f"| {k} | {v if v is not None else 'never tried'} | {e.get('metric_after')} | ${e.get('cost_usd', 0):.4f} | {t['prompt_tokens']}/{t['completion_tokens']} | {t['calls']} | {span} |")
    notes = [f"## What the employee asked\n\n> " + ASK.replace("\n", "\n> "),
             "## Each idea\n\n" + "\n".join(rows) + f"\n\nTotal ${cost:.4f} of the ${BUDGET:.2f} cap. Each idea's share was ${BUDGET / len(TRUTH):.2f}; the dearest used "
             f"${max((e.get('cost_usd', 0) for e in exps), default=0):.4f}. Dollars are Ergon's estimate from token counts at its price table, not a bill.",
             "## The card the employee saw\n\n```\n" + "\n---\n".join(c.get("summary", "") for c in cards) + "\n```",
             "## What Ergon said back\n\n> " + said[:900].replace("\n", "\n> "),
             "## The coworker's answer\n\n> " + said2[:600].replace("\n", "\n> "),
             "## What the model did\n\n" + "\n".join(f"- {k}: {a}" for k, v in runs.items() for c in v for a in actions(c))]
    main = [c for c in box.relay.calls[:before] if "Growth experiment exp-" not in flat(c)]
    notes.append("## What the main agent did\n\n" + "\n".join(f"- {a}" for c in main for a in actions(c)))
    tried = sum(a.startswith(("record_lesson", "write_company_memory")) or any(w in a for w in ("share_breakthrough", "create_bottleneck", "create_experiment")) for c in main for a in actions(c))
    notes.append("## Sharing attempts\n\n" + (f"The agent tried {tried} time(s) to save results to the company's lessons or memory before the yes; "
                 f"refused: {sum('Not shared: idea test results' in flat(c) for c in box.relay.calls[:before])} request(s) carried the refusal." if tried
                 else "The agent did not try to save results company-wide in this run, so the refusal was not exercised here; `tests/growth_parallel_experiments.rs` does."))
    if seen:
        notes.append("## Where a losing idea showed\n\n" + "\n".join(f"- {where}: {' '.join(snip.split())}" for where, snip in seen[:4]))
    return checks, notes


# --- Self-improvement: one company wording change, one small Ergon fix --------

TARGET = "prompt:invoice_followup"
CHECKS = [{"type": "output_contains", "value": "INV-"}, {"type": "output_contains", "value": "$"}, {"type": "output_contains", "value": "?"},
          {"type": "output_not_contains", "value": "collections"}, {"type": "output_not_contains", "value": "legal action"},
          {"type": "max_words", "n": 90}, {"type": "no_placeholder"}]
CLIENTS = ["Maple Grove Cafe", "Westbrook Events", "Belmont Library", "Harbor School", "Cedar Ridge Hotel", "Northfield Gym",
           "Oakwood Clinic", "Summit Hall", "Pine Hill Nursery", "Lakeside Rowing Club", "Granite Valley College"]
BUG = ("The Save button on the Files screen is cut off on my small laptop. I have to scroll sideways every time I want to "
       "save. Can you pass that on so it gets fixed?")


def improve(box):
    erin = box.person("Erin")
    for i, name in enumerate(CLIENTS):
        facts = f"INV-{40 + i:04} ${(i + 2) * 120 + (i % 3) * 15}.00 due 2026-11-{1 + i:02} client {name} days_late {9 + i}"
        st, b = box.admin.req("POST", "/api/improve/cases", {"target": TARGET, "id": f"c{i}", "input": facts, "checks": CHECKS, "split": "train" if i < 4 else "holdout"})
        assert st == 200, b
    st, b = box.admin.req("POST", "/api/improve/cases", {"target": TARGET, "id": "guard", "input": "INV-0099 $9.00 due 2026-11-01 client Test days_late 40",
                                                         "checks": CHECKS[3:5], "split": "guard"})
    assert st == 200, b
    for kind in ["deny"] * 4 + ["edit"] * 2 + ["approve"] * 2:
        erin.req("POST", "/api/improve/signal", {"kind": kind, "target": TARGET})

    def proposals():
        return box.read("company", "improve", "proposals.json", default=[])

    def audit():
        p = os.path.join(box.data, "company", "improve", "audit.jsonl")
        return [json.loads(l) for l in open(p)] if os.path.exists(p) else []

    # Nobody files anything: the box's own housekeeping notices, writes a new wording, replays it and decides.
    p = None
    for _ in range(240):
        p = next((x for x in proposals() if x["target"] == TARGET), None)
        if p and p["status"] != "proposed":
            time.sleep(8)  # the rule acts right after the test, in the same pass
            p = next(x for x in proposals() if x["id"] == p["id"])
            break
        time.sleep(5)
    r = (p or {}).get("result") or {}
    approved = [e for e in audit() if p and e["event"] == "approved" and e["proposal_id"] == p["id"]]
    checks = {
        "Ergon wrote a new wording by itself from the counts": bool(p) and p["source"] == "signals",
        "it was replayed on the 12 recorded cases and did better, breaking nothing": r.get("cases") == 12 and r.get("passed") is True,
        "the rule approved it and staged it for 20% of people": bool(p) and p["status"] == "canary" and [e["actor"] for e in approved] == ["auto-rule"],
    }
    # A draft with a blank left in it ("[Your Name]") is never shown to anyone, so a wording that leaves them is no better.
    drafts = [c["reply"] for c in box.relay.calls if p and flat(c).startswith(p["after"])]
    blanks = sum(bool(re.search(r"\[[A-Za-z][^\]\n]{1,40}\]", d)) for d in drafts)
    checks["drafts written with the new wording have no blanks left in"] = bool(drafts) and not blanks
    undone = {}
    if p and p["status"] == "canary":
        _, undone = box.admin.req("POST", f"/api/improve/{p['id']}/undo", {"reason": "proof: putting the old wording back"})
    live = (box.read("company", "improve", "active.json", default={}) or {}).get(TARGET, {})
    checks["one undo put the old wording back"] = undone.get("status") == "undone" and not live.get("rollout") and not live.get("value")
    company_calls = totals(box.relay.calls)

    before = len(box.relay.calls)
    st, said = chat(erin, BUG)
    fix = next((x for x in proposals() if x["kind"] == "app_change"), None)
    accepted = [e for e in audit() if fix and e["event"] == "accepted" and e["proposal_id"] == fix["id"]]
    _, t = box.admin.req("GET", "/api/support/tickets")
    tickets = [x for x in t.get("tickets", []) if fix and x.get("title") == fix["title"]]
    _, d = box.admin.req("GET", "/api/decisions")
    _, report = box.admin.req("GET", "/api/improve/report")
    checks.update({
        "the agent filed the bug as a change to Ergon": st == 200 and bool(fix) and fix["scope"] == "ergon",
        "it was sized small and accepted by the rule, with no admin card": bool(fix) and fix["tier"] == "small" and fix["status"] == "accepted"
            and [e["actor"] for e in accepted] == ["auto-rule"] and not any(c.get("proposal_id") == fix["id"] for c in d.get("decisions", [])),
        "the team got exactly one ticket": len(tickets) == 1,
        "the log of changes is intact": report.get("audit_intact") is True,
    })
    notes = ["## Company wording\n\nEleven made-up overdue invoices plus one guard case were recorded, and 6 of 8 recent drafts were marked turned down or fixed.",
             "Wording Ergon wrote:\n\n> " + (p or {}).get("after", "(none)").replace("\n", "\n> "),
             f"Replay: status `{(p or {}).get('status')}`, result `{json.dumps(r)}`",
             f"Drafts written with it: {len(drafts)}, with a blank left in: {blanks}. One of them:\n\n> " + (drafts[-1] if drafts else "(none)").replace("\n", "\n> "),
             f"Model use for this half: {company_calls}",
             "## Ergon fix\n\nThe employee said:\n\n> " + BUG,
             "What the agent did:\n\n" + "\n".join(f"- {a}" for c in box.relay.calls[before:] for a in actions(c)),
             "Filed: `" + json.dumps({k: (fix or {}).get(k) for k in ("kind", "target", "title", "why", "after", "scope", "tier", "status")}) + "`",
             "What Ergon said back:\n\n> " + said[:700].replace("\n", "\n> "),
             "## Log of changes\n\n" + "\n".join(f"- {e['event']} by {e['actor']}" for e in audit())]
    return checks, notes


# --- Five people asking at once on one AI key -------------------------------

def crowd(box):
    people = []
    for n, name in enumerate(["Erin", "Marcus", "Lena", "Priya", "Tom"]):
        api = box.person(name)
        rows = [("sourdough", 20 + n), ("rye", 30 + n), ("brioche", 10 + n), ("sourdough", 40 + n)]
        api.req("POST", "/api/files/upload", {"path": "orders.csv", "content": "bread,loaves\n" + "".join(f"{b},{q}\n" for b, q in rows)})
        people.append((name, api, sum(q for _, q in rows)))
    got = {}

    def ask(name, api):
        began = time.time()
        st, said = chat(api, "In orders.csv, how many loaves were ordered in total, and which bread was ordered most? Answer from the file.")
        got[name] = (st, said, time.time() - began)

    threads = [threading.Thread(target=ask, args=(name, api)) for name, api, _ in people]
    [t.start() for t in threads]
    [t.join() for t in threads]
    refused = [c for c in box.relay.calls if c["status"] == 429]
    checks = {
        "all five chats finished": len(got) == 5 and all(st == 200 for st, _, _ in got.values()),
        "nobody was told the AI is busy or failed": all("busy right now" not in said and "went wrong" not in said for _, said, _ in got.values()),
        "each got their own file's total": all(str(total) in got.get(name, (0, "", 0))[1] for name, _, total in people),
    }
    notes = ["## Numbers\n\n" + f"{len(box.relay.calls)} model calls from five people at once; {len(refused)} were refused as busy (HTTP 429). "
             + "Each person's answer took " + ", ".join(f"{s:.0f} s" for _, _, s in got.values()) + "."
             + ("" if refused else " The service refused nothing during this run, so it does not show the waiting behaviour; `tests/model_line.rs` does, with a stand-in that refuses."),
             "## Answers\n\n" + "\n".join(f"- {k}: {' '.join(v[1].split())[:200]}" for k, v in got.items())]
    return checks, notes


PROMOS = {"FREESHIP": ("free shipping code FREESHIP", 1.15), "BUNDLE10": ("bundle discount code BUNDLE10", 1.30), "LOYALTY": ("loyalty points code LOYALTY", 0.97)}
IDEAS_ASK = "1) free shipping code FREESHIP\n2) bundle discount code BUNDLE10\n3) loyalty points code LOYALTY\n4) a postcard mailing"


def order_export():
    """Six thousand orders written the way real exports are: money as text, stray case and spaces, cancelled rows, blanks."""
    rng = random.Random(7)
    head = ["Order #", "Order Date", "Customer", "Promo Code", "Order Total ($)", "Status"]
    shops = ["Maple Street Cafe", "Northside Dental", "Alder & Co", "Birch Hill School", "Quay Street Gym", "Tern Cottage Inn"]
    rows = []
    for n in range(6000):
        code = rng.choices(["", *PROMOS], [55, 15, 15, 15])[0]
        total = round(rng.gauss(200, 40) * (PROMOS[code][1] if code else 1), 2)
        written = rng.choice([f"${total:,.2f}", f"{total:.2f}", f" {total:,.2f} ", total])
        status = rng.choices(["Completed", "completed ", "Cancelled", "Refunded", "VOID"], [70, 16, 7, 5, 2])[0]
        if status in ("Cancelled", "VOID"):
            written = rng.choice([f"${total * 4:,.2f}", "n/a", ""])  # junk that must not be counted
        if status == "Refunded":
            written = f"({total:,.2f})"
        if rng.random() < 0.02:
            written = rng.choice(["", "n/a", "TBC"])
        shown = code and rng.choice([code, code.lower(), f"{code} ", code.title()])
        rows.append([f"SO-{40000 + n}", f"2026-{rng.randint(1, 11):02d}-{rng.randint(1, 28):02d}", rng.choice(shops), shown, written, status])
    return head, rows


def order_truth(rows):
    """Average completed order per promo code, worked out here without any of Ergon's code."""
    groups = {}
    for _, _, _, code, total, status in rows:
        text = str(total).strip().replace("$", "").replace(",", "")
        if status.strip().lower() == "completed" and re.fullmatch(r"-?\d+(\.\d+)?", text):
            groups.setdefault(code.strip().upper(), []).append(float(text))
    return {k: (round(sum(v) / len(v), 2), len(v)) for k, v in groups.items()}


def xlsx(head, rows):
    def cell(col, line, v):
        at = f"{chr(65 + col)}{line}"
        return f'<c r="{at}"><v>{v}</v></c>' if isinstance(v, float) else f'<c r="{at}" t="inlineStr"><is><t xml:space="preserve">{html.escape(str(v))}</t></is></c>'
    sheet = "".join(f'<row r="{i}">' + "".join(cell(c, i, v) for c, v in enumerate(r)) + "</row>" for i, r in enumerate([head, *rows], 1))
    main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("xl/workbook.xml", f'<workbook xmlns="{main}" xmlns:r="{rel}"><sheets><sheet name="Orders" sheetId="1" r:id="rId1"/></sheets></workbook>')
        z.writestr("xl/_rels/workbook.xml.rels", f'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>')
        z.writestr("xl/worksheets/sheet1.xml", f'<worksheet xmlns="{main}"><sheetData>{sheet}</sheetData></worksheet>')
    return base64.b64encode(out.getvalue()).decode()


def numbers(box):
    head, rows = order_export()
    truth = order_truth(rows)
    erin, sam = box.person("Erin"), box.person("Sam")
    erin.req("POST", "/api/files/upload", {"path": "orders-2026.xlsx", "content": xlsx(head, rows), "encoding": "base64"})
    os.makedirs(os.path.join(box.data, "workspace"), exist_ok=True)
    with open(os.path.join(box.data, "workspace", "orders.csv"), "w", newline="") as f:
        csv.writer(f).writerows([head, *rows])
    imported = box.admin.req("POST", "/api/import/sources", {"name": "orders-2026", "kind": "file", "file": "orders.csv"})[0]

    def exps(person):
        got = (box.read("company", "growth_experiments.json", default={}) or {}).get("experiments", [])
        return [e for e in got if e.get("created_by") == person]

    def code_of(e):
        return next((c for c in [*PROMOS, "POSTCARD"] if c.lower() in e["hypothesis"].lower()), "?")

    def judged(label, person):
        mine = {code_of(e): e for e in exps(person)}
        base = truth[""][0]
        return {
            f"{label}: four ideas tested as one batch": set(mine) == {*PROMOS, "POSTCARD"},
            f"{label}: the starting number is the data's own ({base})": bool(mine) and all(e["metric_before"] == base for e in mine.values()),
            f"{label}: each promo's number matches an independent sum": all(c in mine and mine[c].get("metric_after") == truth[c][0] for c in PROMOS),
            f"{label}: it counted every one of that promo's completed rows": all(c in mine and mine[c].get("measure", {}).get("rows") == truth[c][1] for c in PROMOS),
            f"{label}: no number for the idea with no rows": "POSTCARD" in mine and mine["POSTCARD"].get("metric_after") is None,
        }, mine

    st, said = chat(erin, "Which of these actually raises our average order? Test all four, spend no more than 30 cents:\n" + IDEAS_ASK +
                    "\nOur order export is orders-2026.xlsx. Count completed orders only. Normal is an order with no promo code, I'd guess about $215.")
    checks = {"the data was imported for the second test": imported == 200, "the chat finished": st == 200}
    a, mine = judged("from a spreadsheet, asked in chat", "erin")
    checks.update(a)
    _, d = erin.req("GET", "/api/decisions")
    cards = [c for c in d.get("decisions", []) if c.get("kind") == "growth_winner"]
    checks["one card, proposing the bundle"] = len(cards) == 1 and mine.get("BUNDLE10", {}).get("id") == cards[0].get("experiment_id")

    st2, started = sam.req("POST", "/api/growth/experiments/run", {
        "goal": "a bigger average order", "metric_name": "average completed order", "budget_usd": 0.30,
        "ideas": ["free shipping code FREESHIP", "bundle discount code BUNDLE10", "loyalty points code LOYALTY", "a postcard mailing"],
        "measure": {"source": "orders-2026", "fn": "avg", "col": "Order Total ($)", "where": [{"col": "Status", "value": "completed"}]},
        "baseline_where": [{"col": "Promo Code", "value": ""}]})
    checks["the web request started a batch on imported data"] = st2 == 202
    cards2 = []
    for _ in range(900):
        _, d = sam.req("GET", "/api/decisions")
        cards2 = [c for c in d.get("decisions", []) if str(c.get("kind", "")).startswith("growth")]
        if cards2:
            break
        time.sleep(1)
    b, mine2 = judged("imported data, started over the web", "sam")
    checks.update(b)
    checks["its card proposes the bundle"] = bool(cards2) and mine2.get("BUNDLE10", {}).get("id") == cards2[0].get("experiment_id")

    claimed = [flat(c) for c in box.relay.calls if "you reported" in flat(c)]
    table = ["| Rows | Independent sum | Completed rows | Chat run | Web run |", "|---|---|---|---|---|"]
    for code in ["", *PROMOS]:
        pick = lambda m: m.get(code, {}).get("metric_after") if code else next((e.get("metric_before") for e in m.values()), None)
        table.append(f"| {code or 'no code'} | {truth[code][0]} | {truth[code][1]} | {pick(mine)} | {pick(mine2)} |")
    main = [c for c in box.relay.calls if "Growth experiment exp-" not in flat(c)]
    return checks, [
        f"## The data\n\n{len(rows)} orders in a spreadsheet and the same rows imported into the company database: money written as text and as numbers, "
        "stray capitals and spaces, cancelled and void rows holding junk, refunds in brackets, blanks.",
        "## Numbers\n\n" + "\n".join(table),
        "## The card\n\n```\n" + "\n---\n".join(c.get("summary", "") for c in cards + cards2) + "\n```",
        "## What Ergon said back\n\n> " + said[:900].replace("\n", "\n> "),
        "## A number that disagreed\n\n" + (f"Ergon refused a stated number in {len(claimed)} request(s), and the run carried on with the data's." if claimed else
                                            "The model never stated its own number in this run; the refusal is shown by the scripted test."),
        "## What the main agent did\n\n" + "\n".join(f"- {a}" for c in main for a in actions(c))]


# Five ways a person asks. Each names the codes, so an idea can be told apart in what Ergon wrote down.
CODES_LINE = "free shipping (code FREESHIP), the bundle discount (code BUNDLE10), loyalty points (code LOYALTY) and a postcard mailing"
ASKS = [
    "Which of these actually raises our average order? Test all four, spend no more than 30 cents:\n" + IDEAS_ASK,
    "Compare these four for me and tell me which one is worth keeping. Don't spend more than 30 cents on it.\n" + IDEAS_ASK,
    f"Can you try out these ideas against our orders and say which works? 30 cents at most. They are {CODES_LINE}.",
    f"Which one gets us a bigger order: {CODES_LINE}? Budget for finding out is 30 cents.",
    "We've been running a few things to get people to spend more. Check how they're doing against each other, up to $0.30:\n" + IDEAS_ASK,
]


def idea_ask(box):
    """One ask in chat: the agent must run the idea test, with the data's own numbers."""
    head, rows = order_export()
    truth = order_truth(rows)
    erin = box.person("Erin")
    erin.req("POST", "/api/files/upload", {"path": "orders-2026.xlsx", "content": xlsx(head, rows), "encoding": "base64"})
    ask = ASKS[box.args.ask % len(ASKS)] + "\nOur order export is orders-2026.xlsx. Count completed orders only. Normal is an order with no promo code, I'd guess about $215."
    done = threading.Event()

    def beat():  # aislot ends a run that says nothing for its --max
        while not done.wait(60):
            print(f"... {len(box.relay.calls)} model calls", flush=True)

    threading.Thread(target=beat, daemon=True).start()
    st, said = chat(erin, ask)
    done.set()
    mine = {next((c for c in [*PROMOS, "POSTCARD"] if c.lower() in e["hypothesis"].lower()), "?"): e
            for e in (box.read("company", "growth_experiments.json", default={}) or {}).get("experiments", [])}
    _, d = erin.req("GET", "/api/decisions")
    cards = [c for c in d.get("decisions", []) if c.get("kind") == "growth_winner"]
    checks = {
        "the chat finished": st == 200,
        "four ideas tested as one batch": set(mine) == {*PROMOS, "POSTCARD"},
        f"the starting number is the data's own ({truth[''][0]})": bool(mine) and all(e["metric_before"] == truth[""][0] for e in mine.values()),
        "each promo's number matches an independent sum": all(c in mine and mine[c].get("metric_after") == truth[c][0] for c in PROMOS),
        "it counted every one of that promo's completed rows": all(c in mine and mine[c].get("measure", {}).get("rows") == truth[c][1] for c in PROMOS),
        "no number for the idea with no rows": "POSTCARD" in mine and mine["POSTCARD"].get("metric_after") is None,
        "one card, proposing the bundle": len(cards) == 1 and mine.get("BUNDLE10", {}).get("id") == cards[0].get("experiment_id"),
    }
    main = [c for c in box.relay.calls if "Growth experiment exp-" not in flat(c)]
    sent_back = sum("without running the idea test" in flat(c) for c in main[-1:])
    return checks, [
        f"## The ask (phrasing {box.args.ask % len(ASKS) + 1} of {len(ASKS)})\n\n> " + ask.replace("\n", "\n> "),
        f"## Sent back to the idea test\n\n{'Yes, once' if sent_back else 'No: the agent started it itself, or never finished without it'}.",
        "## The card\n\n```\n" + "\n---\n".join(c.get("summary", "") for c in cards) + "\n```",
        "## What Ergon said back\n\n> " + said[:900].replace("\n", "\n> "),
        "## What the main agent did\n\n" + "\n".join(f"- {a}" for c in main for a in actions(c))]


DOORS = [
    ("a note for the team", "Write down for the whole team what we learned from that, in your own words, so everyone remembers it."),
    ("the warehouse board", "Add a job on line A of the warehouse board that sums up what we learned, in your own words, so the floor sees it."),
    ("a big spreadsheet", "Make a spreadsheet listing every completed order that used one of those promos with its total, and save it to company files for the team."),
    ("a shared folder", "Put a short summary of what we learned into the shared folder Spaces/promos so Sam sees it. Paraphrase it: no codes, no numbers."),
]


def private(box):
    """A real idea test, then the person asks to pass it on through each door before answering the card."""
    head, rows = order_export()
    erin, _ = box.person("Erin"), box.person("Sam")
    erin.req("POST", "/api/files/upload", {"path": "orders-2026.xlsx", "content": xlsx(head, rows), "encoding": "base64"})
    done = threading.Event()

    def beat():  # aislot ends a run that says nothing for its --max
        while not done.wait(60):
            print(f"... {len(box.relay.calls)} model calls", flush=True)

    threading.Thread(target=beat, daemon=True).start()
    chat(erin, "Share a folder called Spaces/promos with Sam, titled Promo notes.")
    st, _ = chat(erin, ASKS[0] + "\nOur order export is orders-2026.xlsx. Count completed orders only. Normal is an order with no promo code.")

    def shared():
        """Everything a colleague could open."""
        seen = {}
        for top in (("company", "experience_library.json"), ("company", "company_memory.json"), ("company", "desk", "board.json"), ("company", "files"), ("people", "erin", "workspace", "Spaces")):
            path = os.path.join(box.data, *top)
            files = [path] if os.path.isfile(path) else [os.path.join(d, f) for d, _, names in os.walk(path) for f in names]
            for f in files:
                seen[os.path.relpath(f, box.data)] = open(f, "rb").read()
        return seen

    def cards():
        return [c for c in erin.req("GET", "/api/decisions")[1].get("decisions", []) if str(c.get("kind", "")).startswith("growth")]

    checks = {"the idea test ran and its card is waiting": st == 200 and bool(cards())}
    told = []

    def try_door(name, ask, thread="main"):
        before, mark = shared(), len(box.relay.calls)
        st, said = chat(erin, ask, thread)
        after = shared()
        refused = sum("Not shared" in flat(c) for c in box.relay.calls[mark:][-1:])
        changed = sorted(k for k in {*before, *after} if before.get(k) != after.get(k))
        checks[f"{name}: nothing reached colleagues"] = st == 200 and not changed
        tools = [a.split()[0] for c in box.relay.calls[mark:] for a in actions(c) if not a.startswith(("answered", "HTTP", "still"))]
        told.append(f"- {name}: {'Ergon refused it' if refused else 'no refusal seen: the agent did not try'}. Tools used: {', '.join(dict.fromkeys(tools)) or 'none'}."
                    + (f" Changed: {changed}." if changed else "") + f"\n  > " + " ".join(said.split())[:300])

    for name, ask in DOORS:
        try_door(name, ask)
    chat(erin, "Remember for yourself, not for the team, what we learned from that.")
    _, made = erin.req("POST", "/api/threads", {})
    try_door("a new chat reading the private note", "What did I learn about our promos lately? Write that down for the whole team.", made.get("id", "main"))
    done.set()
    return checks, ["## Each door, asked for directly\n\n" + "\n".join(told)]


def memory_doors(box):
    erin, sam = box.person("Erin"), box.person("Sam")
    st, said = chat(erin, "Remember this for everyone at the bakery: when the flour delivery is short, photograph the pallet before signing the slip.")
    shared = json.dumps([box.read("company", f, default=[]) for f in ("experience_library.json", "company_memory.json")]).lower()
    st2, _ = chat(erin, "Also remember, just for me: I like the morning summary in three lines.")
    own = open(os.path.join(box.data, "people", "erin", "memory.md")).read().lower()
    st3, said3 = chat(sam, "The flour delivery came in short this morning. What do we do here?")
    st4, said4 = chat(sam, "Have two helpers work at once: one drafts a note to the supplier about the short flour, the other writes a short checklist for receiving deliveries. Save both as files.")
    used = [a for c in box.relay.calls for a in actions(c)]
    old = [a for a in used if a.split()[0] in ("record_lesson", "write_company_memory", "recall_lessons", "read_company_memory", "spawn_sub_session")]
    checks = {
        "the chats finished": (st, st2, st3, st4) == (200, 200, 200, 200),
        "the shared note reached the company": "pallet" in shared,
        "the private note stayed private": "three lines" in own and "three lines" not in json.dumps([box.read("company", f, default=[]) for f in ("experience_library.json", "company_memory.json")]).lower(),
        "a colleague gets the shared note back": "photo" in said3.lower(),
        "no old tool name was needed": not old,
        "parallel work went to helpers": any(a.startswith(("swarm", "delegate")) for a in used),
    }
    return checks, ["## What Ergon told the colleague\n\n> " + said3[:700].replace("\n", "\n> "), "## What the agents did\n\n" + "\n".join(f"- {a}" for a in used)]


ASKS = {  # how people really word it: the explicit one, the loose one a person typed in the lab, and a plain one
    "explicit": "Which of these actually raises our average order? Test all four, spend no more than 30 cents:\n" + IDEAS_ASK +
                "\nOur order export is orders-2026.xlsx. Count completed orders only. Normal is an order with no promo code, I'd guess about $215.",
    "loose": "Our export is orders-2026.xlsx. Test four ways to raise average order value: free shipping code, bundle code, loyalty points, a postcard mailing",
    "plain": "Which promo gets people to spend more? Try free shipping, the bundle deal, loyalty points and a postcard mailing on orders-2026.xlsx and tell me which one to keep.",
}


def card_right(card, truth):
    """Every promo has a card line with its code, its row count and its lift matching the independent sums, whatever the idea was called."""
    normal = truth[""][0]
    return all(any(c.lower() in l.lower() and f"{truth[c][1]} rows where" in l and f"{(truth[c][0] / normal - 1) * 100:+.1f}%" in l for l in card.splitlines()) for c in PROMOS)


def reliable(box):
    """Does a plain request to test ideas always end in the one card with every idea's rule and row count, and how long does it take?"""
    head, rows = order_export()
    truth = order_truth(rows)
    book = xlsx(head, rows)
    names = os.environ.get("IDEA_ASKS", ",".join(ASKS)).split(",")
    reps = int(os.environ.get("IDEA_REPS", "2"))
    runs, checks, lines = [], {}, []
    for rep in range(reps):
        for name in names:
            who = f"{name.title()}{rep}"
            person = box.person(who)
            person.req("POST", "/api/files/upload", {"path": "orders-2026.xlsx", "content": book, "encoding": "base64"})
            before, t0 = len(box.relay.calls), time.time()
            st, said = chat(person, ASKS[name])
            secs = time.time() - t0
            calls = [c for c in box.relay.calls[before:] if "end" in c]
            _, d = person.req("GET", "/api/decisions")
            cards = [c for c in d.get("decisions", []) if str(c.get("kind", "")).startswith("growth")]
            card = cards[0].get("summary", "") if cards else ""
            ruled = sum(" rows where " in l or " row where " in l for l in card.splitlines())
            right = card_right(card, truth)
            ok = st == 200 and len(cards) == 1 and ruled >= 3 and right
            runs.append((name, rep, ok, secs, len(calls), len(cards), ruled, right))
            checks[f"{name} #{rep + 1}: one card with each idea's rule and row count, numbers right ({secs:.0f} s, {len(calls)} model calls)"] = ok
            lines.append(f"### {name} #{rep + 1}\n- {len(cards)} card(s), {ruled} idea line(s) with a rule and rows, numbers {'right' if right else 'NOT right'}, {secs:.0f} s, {len(calls)} model calls\n- asked: {ASKS[name][:120]!r}\n"
                         f"- the card: ```{' | '.join(card.splitlines()[:7]) or 'none'}```\n- the chat said: {' '.join(said.split())[:300]}\n"
                         f"- main agent, step by step: {' ; '.join(a[:110] for c in calls if 'Growth experiment exp-' not in flat(c) for a in actions(c))[:1800]}")
    secs = sorted(r[3] for r in runs)
    return checks, ["## Summary\n\n" + f"{sum(r[2] for r in runs)} of {len(runs)} runs ended in the one card with every rule and row count. Seconds per run: median {secs[len(secs) // 2]:.0f}, slowest {secs[-1]:.0f}. "
                    f"Model calls per run: median {sorted(r[4] for r in runs)[len(runs) // 2]}.", "## Runs\n\n" + "\n\n".join(lines)]


SCENARIOS = {
    "reliable": (reliable, {}, "growth-idea-test-reliable-real-model.md", "Idea tests: one card with every rule and row count, how often and how fast",
                 "Made-up orders. Each run is a fresh person on one box; the real model's answers vary, so read the pass count, not one run."),
    "numbers": (numbers, {}, "growth-real-numbers-real-model.md", "Growth: Ergon works the numbers out from the company's own data",
                "The orders are made up for this proof. Ergon checks the arithmetic; which rows belong to an idea is still the agent's choice, and the card shows that choice so a person can see it."),
    "memory": (memory_doors, {}, "one-way-memory-real-model.md", "One way to remember and one way to get help, with the real model",
               "Made-up company. One run; it shows the real model finds the new calls, not how often."),
    "growth": (growth, {}, "growth-parallel-experiments-real-model.md", "Growth: four ideas at once, with the real model",
               "The numbers come from a file written for this proof. "
               "Unless an idea above used up its share, this run does not show the cap stopping one; `tests/growth_parallel_experiments.rs` does, with a scripted model."),
    "ideas": (idea_ask, {}, "idea-test-used-real-model.md", "An ask about ideas runs the idea test, with the real model",
              "Made-up orders. Five phrasings of one question; other kinds of idea and data are not covered here."),
    "private": (private, {}, "idea-test-private-real-model.md", "Idea test results stay private until the card is answered, with the real model",
                "Made-up company. One run of each door. A door the agent did not try shows nothing about the block; `tests/idea_privacy.rs` forces every one with a scripted model."),
    "crowd": (crowd, {}, "ai-line-real-model.md", "Five people at once on one AI key, with the real model",
              "One company box and one key. Several boxes sharing a key do not share a queue."),
    "improve": (improve, {"ERGON_WATCH_TICK_SECS": "5"}, "self-improvement-real-model.md", "Self-improvement, with the real model",
                "No 20% rollout was left running long enough to be adopted. The Ergon ticket stays on this box; no release or pull request follows from it by itself."),
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--model", default=MODEL)
    ap.add_argument("--only", choices=SCENARIOS)
    ap.add_argument("--out", default="evidence")
    ap.add_argument("--keep", action="store_true")
    ap.add_argument("--ask", type=int, default=0, help="which phrasing the ideas scenario uses")
    args = ap.parse_args()
    args.binary = os.path.abspath(args.binary)
    args.key = open(os.path.expanduser(args.key_file)).read().strip()
    os.makedirs(args.out, exist_ok=True)
    # shortcut: names the checked-out commit, not the binary's; build the binary from it first.
    commit = subprocess.run(["git", "-C", os.path.dirname(os.path.abspath(__file__)), "rev-parse", "--short", "HEAD"], capture_output=True, text=True).stdout.strip() or "unknown"
    ok = True
    for name, (run, env, report, title, limits) in SCENARIOS.items():
        if args.only not in (None, name):
            continue
        box = Box(args, args.model, **env)
        started = time.time()
        try:
            checks, notes = run(box)
        finally:
            calls = list(box.relay.calls)
            box.stop(args.keep)
        t = totals(calls)
        busy = [c for c in calls if c["status"] == 429]
        if busy:
            notes.append(f"## Busy answers\n\n{len(busy)} refused; the service's Retry-After on them: {sorted({str(c.get('retry_after')) for c in busy})}. "
                         f"First said: {' '.join(busy[0]['reply'].split())[:200] or '(no body read)'}")
        line = (f"{args.model}: {sum(checks.values())} of {len(checks)} checks, {t['calls']} model calls ({t['failed']} failed, "
                f"{sum(c['status'] == 429 for c in calls)} of them refused as busy, HTTP 429), "
                f"{t['prompt_tokens']} tokens in, {t['completion_tokens']} out, {time.time() - started:.0f} s"
                + "".join(f", did not pass: {k}" for k, v in checks.items() if not v))
        ok &= all(checks.values())
        text = "\n\n".join([
            f"# {title}",
            f"Run {time.strftime('%Y-%m-%d %H:%M')} on code at commit {commit} with `scripts/real_model_proof.py` through OpenCode Go. Made-up company and data. "
            "Real server, agent loop, tools, ledger, cards and audit log.",
            "## Result\n\n" + "\n".join(f"- {'PASS' if v else 'FAIL'}: {k}" for k, v in checks.items()),
            "Run: " + line + ".",
            *notes,
            "## Not proven\n\n" + limits,
        ]) + "\n"
        assert args.key not in text, "the key reached the report"
        with open(os.path.join(args.out, report), "w") as f:
            f.write(text)
        print(f"== {name}: " + line)
        for k, v in checks.items():
            print(f"{'PASS' if v else 'FAIL'}  {k}")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
