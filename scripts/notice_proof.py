#!/usr/bin/env python3
"""Real-model proof that Ergon notices repeated work and builds the tool before anyone asks.

  python3 scripts/notice_proof.py BINARY --key-file PATH [--out evidence/notice] [--only NAME] [--keep]

A fresh company box (an administrator, three employees and a coworker) on the real model. Three
employees each do the same kind of job three times through plain chat; a fourth only does three
unrelated one-offs. Nobody asks for a tool. Then the box's own housekeeping pass runs (the one
the heartbeat runs every hour; here the administrator route asks for it) and the run passes when:
a "Would this help?" card is waiting for each repeater and for nobody else, the tool behind it
passed its own tests and was tried on a real earlier file, nothing is shared before the yes, the
yes puts it in the library, the next job (and a coworker's job) runs through the tool and gets
numbers that match the file. Made-up data only. The key is read from the file and handed to the
server in its environment only; it is never printed or written.
"""
import argparse, collections, csv, http.client, io, json, os, random, re, shutil, socket, subprocess, sys, tempfile, time

BASE = "https://opencode.ai/inference/go/openai/v1"
MODEL = "deepseek-v4.1-flash"
PASSWORD, SETUP = "Notice-Proof-Passphrase-2026!", "notice-proof-setup-code"
JARGON = ("rune", "script", "host_", "args", "json", "sandbox", "params")


# --- The made-up work -------------------------------------------------------

def register(day, rng):
    cats = {"bread": ["sourdough", "baguette", "rye loaf"], "pastry": ["croissant", "danish", "scone"],
            "drinks": ["coffee", "tea", "juice"], "other": ["jam jar", "tote bag"]}
    rows = [["time", "item", "category", "amount"]]
    for i in range(rng.randint(24, 36)):
        cat = rng.choice(list(cats))
        rows.append([f"{7 + i // 4:02}:{(i * 7) % 60:02}", rng.choice(cats[cat]), cat, f"{rng.randint(150, 1450) / 100:.2f}"])
    return rows


def register_truth(rows):
    totals = {}
    for _, _, cat, amt in rows[1:]:
        totals[cat] = round(totals.get(cat, 0) + float(amt), 2)
    return totals


def register_ok(text, rows):
    got = {}
    for r in csv.reader(io.StringIO(text)):
        if len(r) >= 2:
            try:
                got[r[0].strip().lower()] = float(r[1].replace("$", "").replace(",", ""))
            except ValueError:
                pass
    want = register_truth(rows)
    return all(abs(got.get(k, -1) - v) < 0.011 for k, v in want.items())


def stock(day, rng):
    sup = {"Kessler Flour": ["rye flour", "bread flour", "yeast"], "Dalton Dairy": ["butter", "cream", "milk"], "Brightline Packaging": ["bags", "boxes", "labels"]}
    rows = [["item", "on_hand", "reorder_at", "supplier"]]
    for s, items in sup.items():
        for it in items:
            at = rng.randint(5, 20)
            rows.append([f"{it} ({day[5:]})", str(rng.randint(1, 30)), str(at), s])
    return rows


def stock_low(rows):
    return {r[0] for r in rows[1:] if int(r[1]) <= int(r[2])}


def stock_ok(text, rows):
    low, every = stock_low(rows), {r[0] for r in rows[1:]}
    return all(i in text for i in low) and not any(i in text for i in every - low)

OWNERS = ["Dana", "Sam", "Lena", "Omar"]
THINGS = ["call Northwind about the lobby chairs", "send the revised floor plan", "book the loading dock", "confirm the paint colour",
          "chase the delivery date", "order the extra shelving", "check the fire exit sign", "update the install schedule"]


def notes(day, rng):
    rows = [["owner", "action", "due"]]
    for t in rng.sample(THINGS, 5):
        rows.append([rng.choice(OWNERS), t, f"{rng.choice(['Dec', 'Jan'])} {rng.randint(2, 28)}"])
    return rows


def notes_text(rows):
    """What the meeting notes look like on the page: headings, chatter and the actions mixed in."""
    out = ["# Ops sync", "Attendees: everyone", "Weather was bad so we started late.", ""]
    for i, (o, a, d) in enumerate(rows[1:]):
        out.append(f"- [{o}] {a} (due {d})")
        if i == 1:
            out.append("Side chat about parking, nothing to do.")
    return "\n".join(out) + "\n"


def notes_ok(text, rows):
    """The output is a table with exactly the notes' action items (any capitals), and none of the chatter."""
    got = [[c.strip().lower() for c in r] for r in csv.reader(io.StringIO(text)) if any(c.strip() for c in r)][1:]
    want = [[c.lower() for c in r] for r in rows[1:]]
    return sorted(got) == sorted(want) and "parking" not in text.lower()


PRICES = {"Folding chair": 41.5, "Stack table": 118.0, "Lectern": 260.0, "Book cart": 189.9}


def order(day, rng):
    rows = [["item", "qty"]]
    for it in rng.sample(list(PRICES), 3):
        rows.append([it, str(rng.randint(2, 40))])
    return rows


def order_ok(text, rows):
    flat = text.replace(",", "")
    has = lambda x: f"{x:.2f}".rstrip("0").rstrip(".") in flat  # 1234.50 may be written 1234.5
    return has(sum(int(q) * PRICES[i] for i, q in rows[1:])) and all(has(int(q) * PRICES[i]) for i, q in rows[1:])


def order_total_ok(text, rows):
    total = sum(int(q) * PRICES[i] for i, q in rows[1:])
    return f"{total:.2f}".rstrip("0").rstrip(".") in text.replace(",", "")


SCENARIOS = [
    {"name": "sales totals", "who": "erin", "role": "office", "make": register, "ok": register_ok, "tool_ok": register_ok,
     "days": ["2026-12-01", "2026-12-02", "2026-12-03"], "fresh": "2026-12-04",
     "file": "register-{d}.csv", "out": "sales-by-category-{d}.csv",
     "asks": ["Here's yesterday's register export, register-{d}.csv. Please total the sales per category and save it as sales-by-category-{d}.csv with the columns category and total.",
              "register-{d}.csv is today's export. Same thing as yesterday: sales per category, saved as sales-by-category-{d}.csv (category,total).",
              "Can you do the category totals for register-{d}.csv again? Save it as sales-by-category-{d}.csv, columns category,total."],
     "fresh_ask": "Category totals for register-{d}.csv please, the usual. Save it as sales-by-category-{d}.csv.",
     "count_re": r"(\d+)\s+(?:register\s+)?(?:line items?|lines?|rows?|entries|sales|transactions)", "count_ok": lambda rows: {len(rows) - 1} | set(collections.Counter(r[2] for r in rows[1:]).values())},
    {"name": "reorder list", "who": "sam", "role": "office", "make": stock, "ok": stock_ok,
     "days": ["2026-11-10", "2026-11-17", "2026-11-24"], "fresh": "2026-12-01",
     "file": "stock-{d}.csv", "out": "reorder-{d}.csv",
     "asks": ["stock-{d}.csv is this week's count. List everything at or below its reorder level, grouped by supplier, and save it as reorder-{d}.csv with the columns supplier,item,on_hand,reorder_at.",
              "Weekly count is in stock-{d}.csv. Same as last week: what is at or below its reorder level, by supplier, saved as reorder-{d}.csv (supplier,item,on_hand,reorder_at).",
              "Please make the reorder list from stock-{d}.csv again, by supplier, as reorder-{d}.csv with supplier,item,on_hand,reorder_at."],
     "fresh_ask": "Reorder list from stock-{d}.csv please, by supplier. Save it as reorder-{d}.csv."},
    {"name": "meeting actions", "who": "lena", "role": "office", "make": notes, "ok": notes_ok, "text": notes_text,
     "days": ["2026-12-01", "2026-12-02", "2026-12-03"], "fresh": "2026-12-04",
     "file": "notes-{d}.md", "out": "actions-{d}.csv",
     "asks": ["Pull the action items out of notes-{d}.md into a table with owner, action and due, saved as actions-{d}.csv.",
              "Same as last time for notes-{d}.md: just the action items (owner,action,due), no chatter. Save as actions-{d}.csv.",
              "notes-{d}.md from today's sync. Action items table please, owner,action,due, as actions-{d}.csv."],
     "fresh_ask": "Action items from notes-{d}.md, like always, into actions-{d}.csv."},
    {"name": "quote from price list", "who": "omar", "role": "office", "make": order, "ok": order_ok, "tool_ok": order_total_ok, "shared": {"prices.csv": [["item", "unit_price"]] + [[k, str(v)] for k, v in PRICES.items()]},
     "days": ["2026-12-01", "2026-12-02", "2026-12-03"], "fresh": "2026-12-04",
     "file": "order-{d}.csv", "out": "quote-{d}.csv",
     "asks": ["Price order-{d}.csv from prices.csv: a line total for each item and a TOTAL row. Save it as quote-{d}.csv with item,qty,unit_price,line_total.",
              "Another one: order-{d}.csv needs a quote from the usual prices.csv, line totals and a TOTAL row, saved as quote-{d}.csv.",
              "Please quote order-{d}.csv against prices.csv, same layout as before (item,qty,unit_price,line_total plus TOTAL), as quote-{d}.csv."],
     "fresh_ask": "Quote for order-{d}.csv from the price list please, the usual layout, saved as quote-{d}.csv."},
]

ONE_OFFS = ["Write a short thank-you note to Acme Supply for order 1042 and save it as thanks-acme.md.",
            "Draft three names for our new spring pastry and save them as pastry-names.md.",
            "Write a polite two-line note telling the landlord the back door lock is broken. Save it as landlord-note.md."]


# --- The box ----------------------------------------------------------------

def free_port():
    while True:
        p = int.from_bytes(os.urandom(2), "big") % 1000 + 19000
        with socket.socket() as s:
            try:
                s.bind(("127.0.0.1", p))
                return p
            except OSError:
                pass


class Box:
    def __init__(self, binary, key, keep):
        self.root = tempfile.mkdtemp(prefix="notice-proof-")
        self.data, self.keep, self.port, self.cookies = os.path.join(self.root, "data"), keep, free_port(), {}
        os.makedirs(self.data)
        env = dict(os.environ, ERGON_DATA_DIR=self.data, ERGON_MODEL_BASE_URL=BASE, ERGON_MODEL_ID=MODEL, ERGON_MODEL_API_KEY=key,
                   ERGON_NO_AUTO_MODEL="1", ERGON_LOG_STDERR="0", ERGON_DISABLE_SCHEDULER="1", ERGON_SETUP_CODE=SETUP)
        self.proc = subprocess.Popen([binary, "--no-open", "--host", "127.0.0.1", "--port", str(self.port), "--data", self.data], env=env,
                                     stdout=open(os.path.join(self.root, "server.log"), "ab"), stderr=subprocess.STDOUT, start_new_session=True)
        for _ in range(600):
            try:
                if self.call("GET", "/api/health")[0] == 200:
                    break
            except OSError:
                time.sleep(0.1)
        else:
            raise SystemExit("server did not start")
        st, js = self.call("POST", "/api/auth/setup", {"username": "admin", "password": PASSWORD, "display_name": "Pat Owner", "email": "pat@bakery.example", "setup_code": SETUP}, who="admin")
        assert st in (200, 201), (st, js)
        self.person = {}
        for u in ("erin", "sam", "lena", "omar", "ned", "dana"):
            st, js = self.call("POST", "/api/auth/users", {"username": u, "password": PASSWORD, "role": "office", "display_name": u.title(), "email": f"{u}@bakery.example"}, who="admin")
            assert st == 201, (st, js)
            self.person[u] = js["user"]["person_id"]
            assert self.call("POST", "/api/auth/login", {"username": u, "password": PASSWORD}, who=u)[0] == 200

    def workspace(self, who):
        p = os.path.join(self.data, "people", self.person[who], "workspace")
        os.makedirs(p, exist_ok=True)
        return p

    def call(self, method, path, body=None, who="admin", timeout=1800):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=timeout)
        headers = {"Content-Type": "application/json", **({"Cookie": self.cookies[who]} if who in self.cookies else {})}
        c.request(method, path, json.dumps(body) if body is not None else None, headers)
        r = c.getresponse()
        raw = r.read().decode()
        if sc := r.getheader("Set-Cookie"):
            self.cookies[who] = sc.split(";")[0]
        try:
            return r.status, json.loads(raw)
        except ValueError:
            return r.status, raw

    def chat(self, who, message):
        st, js = self.call("POST", "/api/chat", {"message": message, "thread_id": "main"}, who=who)
        msgs = js.get("messages", []) if isinstance(js, dict) else []
        last = max((i for i, m in enumerate(msgs) if m.get("role") == "user"), default=-1)
        steps = [m["content"][:300] for m in msgs[last + 1:] if m.get("role") == "step"]
        said = next((m["content"] for m in reversed(msgs) if m.get("role") == "assistant"), "")
        return st, said, steps

    def offers(self, who):
        _, d = self.call("GET", "/api/decisions", who=who)
        return [x for x in d.get("decisions", []) if x.get("kind") == "tool_offer" and x.get("status") == "pending"] if isinstance(d, dict) else []

    def suggestions(self, who):
        """Everything else Ergon put in front of this person as a suggestion."""
        _, d = self.call("GET", "/api/offers", who=who)
        return [x.get("title") for x in d.get("offers", []) if x.get("status") == "pending"] if isinstance(d, dict) else []

    def library_ids(self):
        _, lib = self.call("GET", "/api/library", who="admin")
        return {i["id"] for i in lib.get("items", []) if not i.get("builtin")}

    def tokens(self):
        """Model use so far by kind of call, read from the app log."""
        out = {}
        for name in os.listdir(os.path.join(self.data, "logs")) if os.path.isdir(os.path.join(self.data, "logs")) else []:
            for l in open(os.path.join(self.data, "logs", name), errors="replace"):
                m = re.search(r"call (\S+): (\d+) ms, (\d+) tokens in .*?, (\d+) out", l)
                if m:
                    c = out.setdefault(m.group(1), [0, 0, 0])
                    c[0] += 1
                    c[1] += int(m.group(3))
                    c[2] += int(m.group(4))
        return out

    def stop(self):
        self.proc.terminate()
        try:
            self.proc.wait(30)
        except subprocess.TimeoutExpired:
            self.proc.kill()
        if self.keep:
            print("kept", self.root)
        else:
            shutil.rmtree(self.root, ignore_errors=True)


def write_csv(path, rows):
    with open(path, "w", newline="") as f:
        csv.writer(f).writerows(rows)


def read(path):
    try:
        return open(path, encoding="utf-8", errors="replace").read()
    except OSError:
        return ""


# --- The run ----------------------------------------------------------------

def ran_tool(ids, steps):
    """A step that is the tool itself answering, not the tool being installed, looked up or refused."""
    return any(x.startswith(f"Tool: {i}\n") and not x.split("\n", 1)[1].startswith("error") for i in ids for x in steps)


def run(box, only):
    rng = random.Random(7)
    checks, notes, files = {}, [], {}
    scs = [s for s in SCENARIOS if not only or only in s["name"]]
    for s in scs:
        ws = box.workspace(s["who"])
        for name, rows in s.get("shared", {}).items():
            write_csv(os.path.join(ws, name), rows)
        for d in s["days"] + [s["fresh"]]:
            rows = s["make"](d, rng)
            files[(s["name"], d)] = rows
            if "text" in s:
                open(os.path.join(ws, s["file"].format(d=d)), "w").write(s["text"](rows))
            else:
                write_csv(os.path.join(ws, s["file"].format(d=d)), rows)
    log = []
    t_jobs = time.time()
    for s in scs:  # the jobs, one per "day", asked the way a person would
        for d, ask in zip(s["days"], s["asks"]):
            st, said, steps = box.chat(s["who"], ask.format(d=d))
            ok = st == 200 and s["ok"](read(os.path.join(box.workspace(s["who"]), s["out"].format(d=d))), files[(s["name"], d)])
            log.append(f"- {s['who']} job {d}: {'right' if ok else 'WRONG or missing'} ({', '.join(x.split(' ')[0] for x in steps[:6])})")
    for ask in ONE_OFFS:
        box.chat("ned", ask)
    notes.append("## The jobs\n\n" + "\n".join(log) + f"\n\n{len(scs)} people each did one job three times, and one person did three unrelated one-offs: {time.time() - t_jobs:.0f} s.")

    before_lib = box.library_ids()
    tokens_before = box.tokens()
    t0 = time.time()
    st, ran = box.call("POST", "/api/improve/library/run", {}, who="admin")
    checks["the housekeeping pass ran"] = st == 200
    # The pass starts the builds; a card turns up when a tool has passed its own tests.
    cards = {}
    deadline = time.time() + 900
    while time.time() < deadline:
        cards = {s["who"]: box.offers(s["who"]) for s in scs}
        if all(cards.values()):
            break
        time.sleep(5)
    wait = time.time() - t0
    used = {k: [v[0] - tokens_before.get(k, [0, 0, 0])[0], v[1] - tokens_before.get(k, [0, 0, 0])[1], v[2] - tokens_before.get(k, [0, 0, 0])[2]] for k, v in box.tokens().items()}
    notes.append(f"## The wait\n\nFrom the housekeeping pass to the last card: {wait:.0f} s. Model calls since then (calls, tokens in, tokens out): {used}.")
    pat_cards = box.offers("ned") + box.suggestions("ned")
    checks["nobody with only one-offs was offered anything"] = not pat_cards
    other = {s["who"]: box.suggestions(s["who"]) for s in scs}
    checks["nothing unrelated was suggested to the people who repeat a job"] = not any(other.values())
    if any(other.values()):
        notes.append(f"Unrelated suggestions shown: {other}")
    shown = []
    for s in scs:
        mine = cards.get(s["who"], [])
        c = mine[0] if mine else {}
        n = s["name"]
        checks[f"{n}: a Would-this-help card is waiting"] = bool(mine) and c.get("summary", "").startswith("Would this help?")
        rep = c.get("test_report") or {}
        checks[f"{n}: the tool passed its own tests"] = bool(rep) and rep.get("all_passed") is True and rep.get("total", 0) >= 1
        checks[f"{n}: it was tried on a real earlier file before asking"] = "ried" in c.get("detail", "") and bool(c.get("path"))
        checks[f"{n}: the card is plain words"] = bool(c) and not any(w in (c.get("summary", "") + " " + c.get("detail", "")).lower() for w in JARGON)
        shown.append(f"### {n} ({s['who']})\n\n```\n{c.get('summary')}\n{c.get('detail')}\ntried on: {c.get('path')}\n```")
    notes.append("## The cards\n\n" + "\n\n".join(shown) + (f"\n\nNed (one-offs only) was shown: {[c.get('summary') if isinstance(c, dict) else c for c in pat_cards]}" if pat_cards else ""))
    checks["nothing was shared before the yes"] = box.library_ids() == before_lib

    for s in scs:  # the yes
        for c in cards.get(s["who"], [])[:1]:
            box.call("POST", f"/api/decisions/{c['id']}/approve", {}, who=s["who"])
    after = box.library_ids()
    checks["the yes put a tool in the library for each"] = len(after - before_lib) >= len(scs)
    new_ids = after - before_lib

    for s in scs:  # next time: the same job, then a coworker's
        d = s["fresh"]
        ws = box.workspace(s["who"])
        st, said, steps = box.chat(s["who"], s["fresh_ask"].format(d=d))
        out = read(os.path.join(ws, s["out"].format(d=d)))
        used = ran_tool(new_ids, steps)
        checks[f"{s['name']}: next time it ran the tool, and the numbers match"] = st == 200 and used and s["ok"](out, files[(s["name"], d)])
        if s.get("tool_ok"):  # the tool's own answer, before the agent can mend the file by hand
            said_by_tool = next((x for i in new_ids for x in steps if x.startswith(f"Tool: {i}\n")), "")
            checks[f"{s['name']}: the tool's own answer had the right numbers"] = s["tool_ok"](said_by_tool, files[(s["name"], d)])
        if s.get("count_re"):  # a number the reply states about the file must be the file's
            valid = s["count_ok"](files[(s["name"], d)])  # the file's total, or a category's own count
            checks[f"{s['name']}: the reply gets the row count right (or leaves it out)"] = all(int(n) in valid for n in re.findall(s["count_re"], said))
        notes.append(f"### {s['name']}, next time\n\nSteps: {steps}\n\nSaid: {said[:300]}")
    s = scs[0]
    if s["name"] == "sales totals":
        d, ws = s["fresh"], box.workspace("dana")
        write_csv(os.path.join(ws, s["file"].format(d=d)), files[(s["name"], d)])
        st, said, steps = box.chat("dana", s["fresh_ask"].format(d=d))
        out = read(os.path.join(ws, s["out"].format(d=d)))
        checks["a coworker's agent used the shared tool and got the right numbers"] = st == 200 and ran_tool(new_ids, steps) and s["ok"](out, files[(s["name"], d)])
        notes.append(f"### coworker\n\nSteps: {steps}")
    return checks, notes


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--out", default="evidence/notice")
    ap.add_argument("--only")
    ap.add_argument("--keep", action="store_true")
    a = ap.parse_args()
    key = open(os.path.expanduser(a.key_file)).read().strip()
    box = Box(os.path.abspath(a.binary), key, a.keep)
    try:
        checks, notes = run(box, a.only)
    finally:
        box.stop()
    os.makedirs(a.out, exist_ok=True)
    body = "# Does Ergon notice repeated work and build the tool by itself?\n\nReal model: " + MODEL + ". Made-up bakery data.\n\n## Checks\n\n" + \
           "\n".join(f"- {'PASS' if v else 'FAIL'}: {k}" for k, v in checks.items()) + "\n\n" + "\n\n".join(notes) + "\n"
    open(os.path.join(a.out, "run.md"), "w").write(body)
    print(body)
    sys.exit(0 if all(checks.values()) else 1)


if __name__ == "__main__":
    main()
