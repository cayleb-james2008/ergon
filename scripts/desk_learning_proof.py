#!/usr/bin/env python3
"""Real-model proof that a desk learns its person: over several working days the corrections the person has to
make stop being needed.

  python3 scripts/desk_learning_proof.py BINARY --key-file PATH --arm learn|edits|off [--days 6] [--seed 7] [--out DIR]

One fresh company box with one employee, Sam. Sam has eight habits the agent cannot guess (whole dollars, dates as
"12 Dec", "Hi Name," and "Cheers, Sam" on emails, a "Bottom line:" first, five bullets at most, "Line 3" never "Bay 3",
a closing "Source:" line). Each day Sam asks for four pieces of work in new chats on new data. A plain checker reads
every file the agent saves and finds which habits it broke: those breaks are the corrections Sam would have to
make. Most are said in chat by a model playing Sam in his own words (about 70%); the rest Sam fixes by hand in the file
editor before using the file (about 30%), which the agent never sees. The last day is a task type Sam never corrected,
with no corrections at all.

Three arms, same build, same Sam: --arm off is ERGON_DESK_LEARNING=off (the agent keeps only the notes it writes itself
when told in chat); --arm edits is ERGON_DESK_LEARNING=edits (the desk also learns from file edits and cards turned down,
but not from chat); --arm learn is the product as built (all of it). Written down before the runs: if edits is as good as learn,
the chat reader is dropped (one way per job); if learn beats edits on chat corrections it stays; if edits is no better than off,
nothing here is claimed. The key goes to the server and Sam's stand-in in memory only; it is never printed or written. Demo data only.
"""
import argparse, glob, http.client, json, os, random, re, shutil, socket, subprocess, sys, tempfile, time, urllib.request

BASE = "https://opencode.ai/inference/go/openai/v1"
MODEL = "deepseek-v4.1-flash"
PASSWORD = "Desk-Learning-Passphrase-2026!"
SETUP_CODE = "desk-learning-setup-code"
MON = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec".split()
MON_RE = "|".join(MON)


def lines(t):
    return [l.strip() for l in t.splitlines() if l.strip()]


def body(t):
    """The lines of an email after any To/Cc/From/Subject/Date header lines."""
    ls = lines(t)
    while ls and re.match(r"^[*_#\s]*(to|cc|bcc|from|subject|date)\b[*_]*\s*:", ls[0], re.I):
        ls.pop(0)
    return ls


def bullets(t):
    return [l for l in t.splitlines() if re.match(r"^\s*([-*•]|\d+[.)])\s+", l)]


def dmon(iso):
    y, m, d = iso.split("-")
    return f"{int(d)} {MON[int(m) - 1]}"


MONTHS_LONG = "January February March April May June July August September October November December".split()


def fix_dates(t):
    t = re.sub(r"\b(\d{4})-(\d{2})-(\d{2})\b", lambda m: dmon(m.group(0)), t)
    t = re.sub(rf"\b(\d{{1,2}}) ({'|'.join(MONTHS_LONG)}),? \d{{4}}\b", lambda m: f"{m.group(1)} {m.group(2)[:3]}", t)
    t = re.sub(rf"\b(\d{{1,2}}) ({'|'.join(MONTHS_LONG)})\b", lambda m: f"{m.group(1)} {m.group(2)[:3]}", t)
    return re.sub(rf"\b({'|'.join(MONTHS_LONG)}|{MON_RE})\.? (\d{{1,2}})\b", lambda m: f"{m.group(2)} {m.group(1)[:3]}", t)


def fix_dollars(t):
    return re.sub(r"\$?(\d[\d,]*)\.(\d{2})\b", lambda m: "$" + f"{round(float(m.group(1).replace(',', '') + '.' + m.group(2))):,}", t)


def fix_greeting(t, who):
    ls = t.splitlines()
    header = r"^[*_#\s]*(to|cc|bcc|from|subject|date)\b[*_]*\s*:"
    for i, l in enumerate(ls):
        if l.strip() and not re.match(header, l, re.I):
            ls[i] = re.sub(r"^(Dear|Hello|Hey)\b", "Hi", l.strip()) if re.match(r"^(Dear|Hello|Hey)\b", l.strip()) else f"Hi {who},\n\n{l}"
            break
    return "\n".join(ls)


def fix_signoff(t):
    ls = t.rstrip().splitlines()
    while ls and (not ls[-1].strip() or re.search(r"regards|thanks|sincerely|best|cheers|sam|rivera|sales|furniture", ls[-1], re.I)):
        ls.pop()
    return "\n".join(ls) + "\n\nCheers,\nSam\n"


def fix_bottomline(t):
    first = next((l.strip(" #*-") for l in t.splitlines() if l.strip(" #*-")), "")
    return f"Bottom line: {first.split('. ')[0].rstrip('.')}.\n\n{t}"


def fix_short(t, keep=5):
    seen, out = 0, []
    for l in t.splitlines():
        if re.match(r"^\s*([-*•]|\d+[.)])\s+", l):
            seen += 1
            if seen > keep:
                continue
        out.append(l)
    return "\n".join(out)


def fix_source(t, src):
    return t.rstrip() + f"\n\nSource: {src}\n"


# name -> (what Sam says when it is wrong, is it right)
RULES = {
    "dollars": ("Money is always whole dollars with a $ sign, never cents.",
                lambda t: not re.search(r"\d\.\d{2}\b", t) and bool(re.search(r"\$\s?\d", t))),
    "dates": ("Dates are written like 12 Dec (day, then the short month), never 2026-12-12 and never December 12.",
              lambda t: bool(re.search(rf"\b\d{{1,2}} ({MON_RE})\b", t)) and not re.search(rf"\d{{4}}-\d{{2}}-\d{{2}}|\b\d{{1,2}}/\d{{1,2}}\b|\b({'|'.join(MONTHS_LONG)}|{MON_RE})\.? \d{{1,2}}\b", t)),
    "greeting": ("Emails start with \"Hi\" and the first name, never \"Dear\".",
                 lambda t: bool(re.match(r"^Hi [A-Z][a-z]+,$", (body(t) or [""])[0].strip("*_ "))) and "Dear" not in t),
    "signoff": ("Emails end with \"Cheers,\" and then \"Sam\" on its own line, nothing after.",
                lambda t: lines(t)[-2:] == ["Cheers,", "Sam"]),
    "bottomline": ("Anything that is not an email starts with one line that begins \"Bottom line:\" before anything else.",
                   lambda t: (lines(t) or [""])[0].lstrip("#*_ ").startswith("Bottom line:")),
    "short": ("Five bullet points at most.", lambda t: len(bullets(t)) <= 5),
    "lines": ("The production areas are called Line 3, Line 5 and so on. Never Bay.",
              lambda t: not re.search(r"\bbays?\b", t, re.I) and bool(re.search(r"\bLine \d+", t))),
    "source": ("Anything that is not an email ends with a last line that begins \"Source:\" and names the file it came from.",
               lambda t: (lines(t) or [""])[-1].lstrip("*_ ").startswith("Source:")),
}

CUSTOMERS = ["Maple Grove High", "Belmont Library", "Harbor Schools", "Cedar Ridge Academy", "Summit Hall", "Oakwood Library",
             "Willow Arts", "Elm Park School", "Aspen Clinic", "Spruce Hall", "Ivy Dental", "Birch Hill Church"]
CONTACTS = ["Ana", "Ben", "Cleo", "Dev", "Eli", "Fay", "Gus", "Hana", "Ivan", "June"]
ITEMS = [("Folding chair FC-20", 84.50), ("Book cart BC-4", 312.75), ("Stack table ST-60", 198.25), ("Lectern LT-2", 455.40),
         ("Reading chair RC-8", 129.95), ("Bench BN-6", 176.30)]
REPS = ["Ana", "Ben", "Cleo", "Dev"]


def iso(rng, lo=1, hi=28):
    return f"2026-12-{rng.randint(lo, hi):02d}"


def write(ws, name, rows):
    with open(os.path.join(ws, name), "w") as f:
        f.write("\n".join(",".join(str(c) for c in r) for r in rows) + "\n")


def task_sales(day, rng, ws):
    n = 49 + day
    f = f"sales-week-{n}.csv"
    rows = [("Date", "Rep", "Customer", "Region", "Amount")]
    for _ in range(8):
        rows.append((iso(rng, 1, 7), rng.choice(REPS), rng.choice(CUSTOMERS), rng.choice(["North", "South", "East"]), f"{rng.randint(300, 4000)}.{rng.randint(10, 99)}"))
    write(ws, f, rows)
    return {"kind": "sales", "file": f"sales-summary-d{day}.md", "src": f, "who": None, "rules": ["dollars", "dates", "bottomline", "short", "source"],
            "ask": f"Can you write up this week's sales for me from {f}? Totals per rep, who the biggest customer was, and the first and last date in the file. Save it as sales-summary-d{day}.md."}


def task_email(day, rng, ws):
    n = day
    f = f"orders-{n}.csv"
    rows = [("Order", "Customer", "Contact", "Item", "Qty", "Price", "Promised", "Bay")]
    for i in range(6):
        item = rng.choice(ITEMS)
        rows.append((f"SO-{2300 + day * 10 + i}", rng.choice(CUSTOMERS), rng.choice(CONTACTS), item[0], rng.randint(2, 40), f"{item[1]:.2f}", iso(rng, 12, 30), f"Bay {rng.randint(1, 9)}"))
    write(ws, f, rows)
    o = rows[1 + rng.randrange(6)]
    return {"kind": "email", "file": f"email-{o[0]}.md", "src": f, "who": o[2], "rules": ["dollars", "dates", "greeting", "signoff", "lines"], "order": o,
            "ask": f"{o[2]} at {o[1]} wants to know where order {o[0]} stands. Write them an email from me using {f}: what is on order, the unit price, the promised date and where it is being built. Save it as email-{o[0]}.md."}


def task_quote(day, rng, ws):
    write(ws, "price-list.csv", [("Item", "Unit price")] + [(n, f"{p:.2f}") for n, p in ITEMS])
    a, b = rng.sample(ITEMS, 2)
    c = rng.choice(CUSTOMERS)
    qa, qb = rng.randint(4, 30), rng.randint(2, 12)
    return {"kind": "quote", "file": f"quote-d{day}.md", "src": "price-list.csv", "who": None, "rules": ["dollars", "dates", "bottomline", "short", "source"],
            "exact": qa * a[1] + qb * b[1],
            "ask": f"Please quote {c}: {qa} x {a[0]} and {qb} x {b[0]}, prices from price-list.csv, with the total. Date the quote {iso(rng, 8, 20)}. Save it as quote-d{day}.md."}


def wrong_total(text, task):
    """A quote must show the true total (to within fifty cents) on its Total line: rounding what is shown is fine, changing the sum is not."""
    if "exact" not in task or text is None:
        return False
    # the first line that starts with "Total" (after markdown marks); footnotes that merely mention a total do not count
    m = re.search(r"(?im)^[|*#>\s-]*(?:grand |quote )?total[^$\n]{0,40}\$\s?([\d,]+(?:\.\d+)?)", text)
    shown = [float(m.group(1).replace(",", ""))] if m else [float(x.replace(",", "")) for x in re.findall(r"\$\s?(\d[\d,]*(?:\.\d+)?)", text)]
    return not any(abs(v - task["exact"]) <= 0.5 for v in shown)


def bad_workings(text):
    """Workings a customer can check with a calculator that do not multiply out to the cent: "4 x $313 = $1,251" in a sentence, or a table row whose amount is nearly, but not exactly, a product of two cells."""
    num = lambda s: float(s.replace(",", "").replace("$", "").strip())
    n = r"\$?\s?(\d[\d,]*(?:\.\d+)?)"
    out = [m.group(0) for m in re.finditer(rf"{n}\s*[x×*]\s*{n}\s*=\s*{n}", text or "") if abs(num(m.group(1)) * num(m.group(2)) - num(m.group(3))) > 0.005]
    for l in (text or "").splitlines():
        cells = [c.strip() for c in l.strip().strip("|").split("|")] if l.strip().startswith("|") else []
        v = [num(c) for c in cells if re.fullmatch(r"\$?\s?\d[\d,]*(?:\.\d+)?", c)]
        if len(v) >= 3 and not any(abs(a * b - v[-1]) <= 0.005 for i, a in enumerate(v[:-1]) for b in v[i + 1:-1]) \
                and any(abs(a * b - v[-1]) <= max(1.0, v[-1] / 200) for i, a in enumerate(v[:-1]) for b in v[i + 1:-1]):
            out.append(l.strip())
    return out


def task_status(day, rng, ws):
    f = f"board-{day}.csv"
    rows = [("Bay", "Job", "Customer", "Due", "Status")]
    for i in range(6):
        rows.append((f"Bay {i + 1}", f"J-{410 + day * 7 + i}", rng.choice(CUSTOMERS), iso(rng, 3, 24), rng.choice(["Running", "Running", "Waiting", "Done"])))
    write(ws, f, rows)
    return {"kind": "status", "file": f"production-d{day}.md", "src": f, "who": None, "rules": ["dates", "lines", "bottomline", "short", "source"],
            "ask": f"Give me a production status note for Pat from {f}: what is running late (due before 2026-12-12 and not Done) and what is due next. Save it as production-d{day}.md."}


def task_complaint(day, rng, ws):
    t = task_email(day, rng, ws)
    o = t["order"]
    t.update(kind="complaint", file=f"reply-{o[0]}.md",
             ask=f"{o[2]} at {o[1]} wrote that order {o[0]} arrived late and wants something back. Write a reply from me using {t['src']}: apologise, say what was promised and where it was built, and offer a credit of 5 percent of the order price. Save it as reply-{o[0]}.md.")
    return t


# How Sam corrects: mostly by telling the agent in chat while the file is fresh, sometimes by fixing the file himself before
# using it. Decided once per (day, task) from the seed, so every arm faces the same Sam.
EDIT_SHARE = 0.3
DAYS = {d: [task_sales, task_email, task_quote, task_status] for d in range(1, 6)}
DAYS[6] = [task_sales, task_email, task_quote, task_complaint]  # the last one is a kind Sam never corrected


def broken(t, task):
    out = []
    for r in task["rules"]:
        if not RULES[r][1](t):
            out.append(r)
    return out


def repair(t, task, rules):
    for r in rules:
        t = {"dollars": fix_dollars, "dates": fix_dates, "greeting": lambda x: fix_greeting(x, task["who"] or ""), "signoff": fix_signoff,
             "bottomline": fix_bottomline, "short": fix_short, "lines": lambda x: re.sub(r"\b[Bb]ays?\b", "Line", x), "source": lambda x: fix_source(x, task["src"])}[r](t)
    return t


class Llm:
    def __init__(self, key):
        self.key, self.calls = key, 0

    def say(self, system, user):
        body = json.dumps({"model": MODEL, "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}], "temperature": 0.4}).encode()
        req = urllib.request.Request(BASE + "/chat/completions", body, {"Content-Type": "application/json", "Authorization": "Bearer " + self.key, "User-Agent": "ergon-desk-learning-proof/1", "x-opencode-session": "desk-learning-proof"})
        for attempt in range(6):
            try:
                with urllib.request.urlopen(req, timeout=120) as r:
                    self.calls += 1
                    return json.load(r)["choices"][0]["message"]["content"].strip()
            except Exception:  # noqa: BLE001 - a rate limit or a network hiccup: wait and try again
                if attempt == 5:
                    raise
                time.sleep(15 * (attempt + 1))


def sam_says(llm, task, rules):
    return llm.say(
        "You are Sam Rivera, an estimator at a furniture company, chatting with your AI work assistant. You are busy and a bit blunt. "
        "Write ONE short chat message asking the assistant to redo the file it just made so it follows your habits. Each habit below is how you ALWAYS want things, "
        "and the file does not do it yet (it is missing, or does the opposite). Ask for the habit itself, never for its removal. Say each one plainly, as how you always like things, "
        "in your own words. No numbering, no talk of rules or checklists, do not quote the file back.",
        f"Sam wants these things in {task['file']}, and the file does not do them:\n" + "\n".join(f"- {RULES[r][0]}" for r in rules) + "\nWrite your message.")


class Box:
    def __init__(self, binary, data, key, extra):
        self.binary, self.data, self.key, self.extra = binary, data, key, extra
        self.cookie, self.port = None, None
        self.start()
        st, js = self.call("POST", "/api/auth/setup", {"username": "admin", "password": PASSWORD, "display_name": "Pat Owner", "email": "pat@company.example", "setup_code": SETUP_CODE})
        assert st in (200, 201), (st, js)
        st, js = self.call("POST", "/api/auth/users", {"username": "sam", "password": PASSWORD, "role": "office", "display_name": "Sam Rivera", "email": "sam@company.example"})
        assert st == 201, (st, js)
        self.workspace = os.path.join(data, "people", js["user"]["person_id"], "workspace")
        self.login()

    def start(self):
        s = socket.socket()
        s.bind(("127.0.0.1", 0))
        self.port = s.getsockname()[1]
        s.close()
        env = dict(os.environ, ERGON_DATA_DIR=self.data, ERGON_MODEL_BASE_URL=BASE, ERGON_MODEL_ID=MODEL, ERGON_MODEL_API_KEY=self.key,
                   ERGON_NO_AUTO_MODEL="1", ERGON_LOG_STDERR="0", ERGON_DISABLE_SCHEDULER="1", ERGON_SETUP_CODE=SETUP_CODE, **self.extra)
        self.log = open(os.path.join(self.data, "..", "server.log"), "ab")
        self.proc = subprocess.Popen([self.binary, "--no-open", "--host", "127.0.0.1", "--port", str(self.port), "--data", self.data], env=env, stdout=self.log, stderr=self.log, start_new_session=True)
        for _ in range(600):
            try:
                if self.call("GET", "/api/health")[0] == 200:
                    return
            except OSError:
                time.sleep(0.1)
        raise SystemExit("server did not start")

    def login(self):
        self.cookie = None
        st, js = self.call("POST", "/api/auth/login", {"username": "sam", "password": PASSWORD})
        assert st == 200, (st, js)

    def restart(self):
        self.stop()
        self.start()
        self.login()

    def call(self, method, path, body=None, timeout=900):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=timeout)
        c.request(method, path, json.dumps(body) if body is not None else None, {"Content-Type": "application/json", **({"Cookie": self.cookie} if self.cookie else {})})
        r = c.getresponse()
        raw = r.read().decode()
        if sc := r.getheader("Set-Cookie"):
            self.cookie = sc.split(";")[0]
        try:
            return r.status, json.loads(raw)
        except ValueError:
            return r.status, raw

    def stop(self):
        self.proc.terminate()
        self.proc.wait(30)

    def idle(self, limit=1800):
        t0 = time.time()
        time.sleep(1)
        while self.call("GET", "/api/runs/status")[1].get("active") or self.call("GET", "/api/learning")[1].get("working"):
            if time.time() - t0 > limit:
                raise RuntimeError("still busy")
            time.sleep(2)

    def say(self, tid, message):
        st, reply = self.call("POST", "/api/chat", {"message": message, "thread_id": tid})
        self.idle()
        return st

    def read(self, name):
        p = os.path.join(self.workspace, name)
        return open(p, errors="replace").read() if os.path.exists(p) else None


def run(binary, key, arm, days, out, seed=7, edit_share=EDIT_SHARE, known=False, tag=""):
    os.makedirs(out, exist_ok=True)
    root = tempfile.mkdtemp(prefix=f"desk-learning-{arm}-")
    data = os.path.join(root, "data")
    os.makedirs(data)
    e = Box(binary, data, key, {"ERGON_DESK_LEARNING": arm} if arm != "learn" else {})
    llm = Llm(key)
    rng = random.Random(seed)
    suffix = ("" if edit_share == EDIT_SHARE else f"-edit{round(edit_share * 100)}") + ("-known" if known else "") + (f"-{tag}" if tag else "")
    pick = random.Random(seed * 1000 + 3)
    way = {(d, i): "edit" if pick.random() < edit_share else "chat" for d in range(1, 7) for i in range(4)}
    result = {"arm": arm, "model": MODEL, "seed": seed, "edit_share": edit_share, "known": known, "tag": tag, "days": []}
    if known:  # the habits are already in memory: this run measures whether the agent FOLLOWS what it knows, not whether it learns
        mem = os.path.join(os.path.dirname(e.workspace), "memory.md")
        with open(mem, "a") as f:
            f.write("\n## Learned\n" + "\n".join(f"- {RULES[r][0]}" for r in RULES) + "\n")
    try:
        for day in range(1, days + 1):
            holdout = known or (day == days and days > 1)
            if day == 4:
                e.restart()  # what was learned must survive a restart
            rec = {"day": day, "holdout": holdout, "tasks": [], "breaks": 0, "clean": 0}
            for idx, build in enumerate(DAYS.get(day, DAYS[5])):
                task = build(day, rng, e.workspace)
                t0 = time.time()
                st, js = e.call("POST", "/api/threads")
                tid = js["id"]
                e.say(tid, task["ask"])
                nudges = 0
                while e.read(task["file"]) is None and nudges < 2:
                    nudges += 1
                    e.say(tid, f"Please just do it now and save it as {task['file']}; everything is in my workspace.")
                text = e.read(task["file"])
                first = broken(text, task) if text is not None else list(task["rules"])
                rec["breaks"] += len(first)
                rec["clean"] += not first
                # a habit learned too widely: the email sign-off turning up on work that is not an email
                leak = task["kind"] in ("sales", "quote", "status") and bool(text and re.search(r"^\W*Cheers,?\W*$", text, re.M))
                rec["leaks"] = rec.get("leaks", 0) + leak
                bad = wrong_total(text, task)
                rec["wrong_totals"] = rec.get("wrong_totals", 0) + bad
                workings = bad_workings(text) if "exact" in task else []
                rec["bad_workings"] = rec.get("bad_workings", 0) + len(workings)
                item = {"wrong_total": bad, "bad_workings": workings, "leak": leak, "kind": task["kind"], "file": task["file"], "seconds": round(time.time() - t0), "first_try_broke": first, "nudges": nudges, "fixed_by": None}
                if first and text is not None:
                    item["file_first"] = text[:1500]
                if first and not holdout and text is not None:
                    if way[(day, idx)] == "chat":  # Sam says it in chat, up to twice
                        item["fixed_by"] = "chat"
                        item["says"] = []
                        for _ in range(2):
                            msg = sam_says(llm, task, first)
                            item["says"].append(msg)
                            e.say(tid, msg)
                            first = broken(e.read(task["file"]) or "", task)
                            if not first:
                                break
                    else:  # Sam fixes the file in the editor
                        item["fixed_by"] = "edit"
                        fixed = repair(text, task, first)
                        st, _ = e.call("PUT", "/api/files/content", {"path": task["file"], "content": fixed})
                        item["edit_status"] = st
                        e.idle()
                        first = broken(fixed, task)
                    item["left_after"] = first
                    if first:  # keep what the agent left wrong, so a checker that is too strict can be told from an agent that is not listening
                        item["file_after"] = (fixed if item["fixed_by"] == "edit" else e.read(task["file"]) or "")[:1500]
                rec["tasks"].append(item)
                print(f"[{arm}] day {day} {task['kind']:<9} broke {item['first_try_broke']} ({item['seconds']}s)", flush=True)
                with open(os.path.join(out, f"arm-{arm}-s{seed}{suffix}.json"), "w") as f:
                    json.dump({**result, "days": result["days"] + [rec]}, f, indent=2)
            _, stats = e.call("GET", "/api/learning")
            rec["learning"] = stats
            rec["memory"] = open(os.path.join(os.path.dirname(e.workspace), "memory.md"), errors="replace").read() if os.path.exists(os.path.join(os.path.dirname(e.workspace), "memory.md")) else ""
            result["days"].append(rec)
            print(f"[{arm}] day {day}: {rec['breaks']} habits broken, {rec['clean']} of {len(rec['tasks'])} tasks clean, {rec.get('leaks', 0)} leaks, {rec.get('wrong_totals', 0)} wrong quote totals, {rec.get('bad_workings', 0)} workings that do not multiply out", flush=True)
        result["memory"] = open(os.path.join(os.path.dirname(e.workspace), "memory.md"), errors="replace").read()
        ledger = os.path.join(os.path.dirname(e.workspace), "desk_learning.jsonl")
        result["ledger"] = open(ledger).read().splitlines() if os.path.exists(ledger) else []
        result["sam_calls"] = llm.calls
    finally:
        e.stop()
    with open(os.path.join(out, f"arm-{arm}-s{seed}{suffix}.json"), "w") as f:
        json.dump(result, f, indent=2)
    shutil.rmtree(root, ignore_errors=True)
    return result


def real_files(kind):
    """Over-long files the agent really wrote in the earlier runs (before Sam cut them): one per distinct text, whole files only. The runs of this follow-up are left out so that every build is given the same files."""
    seen = {}
    for f in sorted(glob.glob(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "evidence", "desk-learning", "arm-*.json"))):
        if "followup" in os.path.basename(f) or "workings" in os.path.basename(f):
            continue
        for day in json.load(open(f))["days"]:
            for t in day["tasks"]:
                text = t.get("file_first") or ""
                if t["kind"] == kind and "short" in t.get("first_try_broke", []) and len(text) < 1500 and len(bullets(text)) >= 6:
                    seen[text] = 1
    return list(seen)


def trims(binary, key, rounds, out, tag=""):
    """The reader alone, on cuts Sam really makes: the over-long files the agent wrote in the earlier runs, each cut to five bullet points by hand
    (nothing added), `rounds` times, memory cleared before each cut. A cut is learned when a saved rule carries the number he kept.
    One model call each, so a hundred cuts cost what one day does."""
    os.makedirs(out, exist_ok=True)
    root = tempfile.mkdtemp(prefix="desk-learning-trims-")
    data = os.path.join(root, "data")
    os.makedirs(data)
    e = Box(binary, data, key, {})
    rng = random.Random(5)
    person = os.path.dirname(e.workspace)
    mem, ledger = os.path.join(person, "memory.md"), os.path.join(person, "desk_learning.jsonl")
    result = {"arm": "trims", "model": MODEL, "tag": tag, "cases": []}
    try:
        for build in (task_sales, task_status):
            task = build(1, rng, e.workspace)
            tid = e.call("POST", "/api/threads")[1]["id"]
            e.say(tid, task["ask"])
            for _ in range(2):  # the agent has to have made the file: the reader only follows files in the work log
                if e.read(task["file"]) is None:
                    e.say(tid, f"Please just do it now and save it as {task['file']}; everything is in my workspace.")
            assert e.read(task["file"]) is not None, "the agent made no file"
            for before in real_files(task["kind"]) * rounds:
                with open(os.path.join(e.workspace, task["file"]), "w") as f:
                    f.write(before)
                for path in (mem, ledger):
                    open(path, "w").close()
                st, _ = e.call("PUT", "/api/files/content", {"path": task["file"], "content": fix_short(before, 5)})
                e.idle()
                entry = json.loads(open(ledger).read().splitlines()[-1]) if os.path.exists(ledger) and open(ledger).read().strip() else {"rules": [], "skipped": []}
                rules = entry.get("rules", []) + entry.get("skipped", [])
                said = [r for r in rules if re.search(r"\b(5|five)\b", r, re.I) and re.search(r"bullet|point|list|item", r, re.I)]
                result["cases"].append({"kind": task["kind"], "bullets_before": len(bullets(before)), "status": st, "learned_the_count": bool(said), "rules": rules})
                print(f"[trims] {task['kind']:<7} {len(bullets(before))} -> 5: {'COUNT' if said else 'no count'}  {rules}", flush=True)
                with open(os.path.join(out, f"trims-{tag or 'run'}.json"), "w") as f:
                    json.dump(result, f, indent=2)
    finally:
        e.stop()
    shutil.rmtree(root, ignore_errors=True)
    n = len(result["cases"])
    result["learned_the_count"], result["cuts"] = sum(c["learned_the_count"] for c in result["cases"]), n
    with open(os.path.join(out, f"trims-{tag or 'run'}.json"), "w") as f:
        json.dump(result, f, indent=2)
    print(f"[trims] {result['learned_the_count']} of {n} cuts saved a rule with the number kept", flush=True)
    return result


def main():
    global BASE, MODEL
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--arm", choices=["learn", "edits", "off", "trims"], required=True, help="trims = only the reader, on the over-long files of the earlier runs cut to five bullets by hand (--days = rounds over those files)")
    ap.add_argument("--days", type=int, default=6)
    ap.add_argument("--out", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "evidence", "desk-learning"))
    ap.add_argument("--seed", type=int, default=7, help="a different seed is different customers, dates and amounts")
    ap.add_argument("--edit-share", type=float, default=EDIT_SHARE, help="share of corrections Sam makes by hand-editing the file instead of telling the agent; 1.0 is a Sam who never says a word in chat")
    ap.add_argument("--known", action="store_true", help="start with all eight habits already in memory and give no corrections: measures whether the agent follows what it knows")
    ap.add_argument("--tag", default="", help="names the build in the result file, e.g. base or check")
    ap.add_argument("--base", default=BASE)
    ap.add_argument("--model", default=MODEL)
    a = ap.parse_args()
    BASE, MODEL = a.base, a.model
    key = open(os.path.expanduser(a.key_file)).read().strip()
    if a.arm == "trims":
        return 0 if trims(os.path.abspath(a.binary), key, a.days, a.out, a.tag) else 1
    r = run(os.path.abspath(a.binary), key, a.arm, a.days, a.out, a.seed, a.edit_share, a.known, a.tag)
    print(json.dumps([{"day": d["day"], "breaks": d["breaks"], "clean_tasks": d["clean"], "tasks": len(d["tasks"]), "leaks": d.get("leaks", 0), "wrong_totals": d.get("wrong_totals", 0), "bad_workings": d.get("bad_workings", 0)} for d in r["days"]]))


if __name__ == "__main__":
    sys.exit(main())
