#!/usr/bin/env python3
"""Real-model proof that Ergon notices repeated work and builds tools/chains across people before anyone asks.

  python3 scripts/notice_proof.py BINARY --key-file PATH [--out evidence/cross-workflows] [--only NAME] [--keep]

Covers:
1. Single-person repeated work (sales totals, reorder list, meeting actions, quote from price list) + ned one-offs + dana coworker reuse.
2. 3-role producer -> consumer chain (ivy -> fay -> gus) -> ONE coordinated chain card to owners -> cross-person pipeline execution via agent_handoff.
3. 3-person same-job with parameter differences (alex 5%, blair 8%, casey 6%) -> ONE shared parameterized tool instead of 3 separate tools.
4. Control case (paul and quinn with overlapping "weekly harbor order" keywords on unrelated jobs) -> MUST NOT merge (wrong_merges == 0).

Reports cards sent, wrong merges (must be 0), tools built & passing their own tests, and minutes saved via measured time.
Made-up data only. The key is read from the file and handed to the server in its environment only; never printed or written.
"""
import argparse, collections, csv, http.client, io, json, os, random, re, shutil, socket, subprocess, sys, tempfile, time

BASE = "https://opencode.ai/inference/go/openai/v1"
MODEL = "deepseek-v4.1-flash"
PASSWORD, SETUP = "Notice-Proof-Passphrase-2026!", "notice-proof-setup-code"
JARGON = ("rune", "script", "host_", "args", "json", "sandbox", "params")
TMP_ROOT = "/home/cayleb/Work/scratch/ergon-vision/tmp"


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
    has = lambda x: f"{x:.2f}".rstrip("0").rstrip(".") in flat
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


# --- Cross-person test fixtures ---------------------------------------------

CHAIN_CATALOG = {"Desk": 240.0, "Chair": 85.0, "Lamp": 45.0}
CHAIN_RUNS = [
    ("harbor", "2026-12-01", [("Desk", 3), ("Chair", 8)]),
    ("beacon", "2026-12-02", [("Chair", 5), ("Lamp", 4)]),
]
CHAIN_FRESH = ("cedar", "2026-12-03", [("Desk", 2), ("Lamp", 6)])

SAME_JOB_PEOPLE = [
    ("alex", "north", 5),
    ("blair", "south", 8),
    ("casey", "west", 6),
]

CONTROL_DAYS = ["2026-12-01", "2026-12-02", "2026-12-03"]


def branch_sales(rng):
    cats = {"bread": ["sourdough", "baguette"], "pastry": ["croissant", "scone"], "drinks": ["coffee", "tea"]}
    rows = [["item", "category", "amount"]]
    for _ in range(10):
        cat = rng.choice(list(cats))
        rows.append([rng.choice(cats[cat]), cat, f"{rng.randint(200, 1200) / 100:.2f}"])
    return rows


def branch_tax_truth(rows, pct):
    sub = {}
    for _, cat, amt in rows[1:]:
        sub[cat] = round(sub.get(cat, 0.0) + float(amt), 2)
    out = {}
    for cat, s in sub.items():
        tax = round(s * (pct / 100.0), 2)
        tot = round(s + tax, 2)
        out[cat] = (s, tax, tot)
    return out


def branch_tax_ok(text, rows, pct):
    want = branch_tax_truth(rows, pct)
    got = {}
    for r in csv.reader(io.StringIO(text)):
        if len(r) >= 4:
            try:
                got[r[0].strip().lower()] = (
                    float(r[1].replace("$", "").replace(",", "")),
                    float(r[2].replace("$", "").replace(",", "")),
                    float(r[3].replace("$", "").replace(",", "")),
                )
            except ValueError:
                pass
    return bool(want) and all(
        k in got
        and abs(got[k][0] - v[0]) < 0.02
        and abs(got[k][1] - v[1]) < 0.02
        and abs(got[k][2] - v[2]) < 0.02
        for k, v in want.items()
    )


def ledger_rows(rng):
    rows = [["order_id", "status", "amount"]]
    for i in range(6):
        st = "paid" if i % 2 == 0 else "unpaid"
        rows.append([f"ORD-{100 + i}", st, f"{rng.randint(5000, 25000) / 100:.2f}"])
    return rows


def dispatch_ok(text, items):
    flat = text.replace(",", "")
    if "B2" not in text:
        return False
    for name, qty in items:
        lt = qty * CHAIN_CATALOG[name]
        s_lt = f"{lt:.2f}".rstrip("0").rstrip(".")
        if name.lower() not in text.lower() or s_lt not in flat:
            return False
    return True


# --- The box ----------------------------------------------------------------

def free_port():
    while True:
        p = random.randint(18000, 19999)
        with socket.socket() as s:
            try:
                s.bind(("127.0.0.1", p))
                return p
            except OSError:
                pass


class Box:
    def __init__(self, binary, key, keep):
        os.makedirs(TMP_ROOT, exist_ok=True)
        self.root = tempfile.mkdtemp(prefix="notice-proof-", dir=TMP_ROOT)
        self.data, self.keep, self.port, self.cookies = os.path.join(self.root, "data"), keep, free_port(), {}
        os.makedirs(self.data)
        env = dict(os.environ, ERGON_DATA_DIR=self.data, ERGON_MODEL_BASE_URL=BASE, ERGON_MODEL_ID=MODEL, ERGON_MODEL_API_KEY=key,
                   ERGON_NO_AUTO_MODEL="1", ERGON_LOG_STDERR="0", ERGON_DISABLE_SCHEDULER="1", ERGON_SETUP_CODE=SETUP)
        self.proc = subprocess.Popen([binary, "--no-open", "--host", "127.0.0.1", "--port", str(self.port), "--data", self.data], env=env,
                                     stdout=open(os.path.join(self.root, "server.log"), "ab"), stderr=subprocess.STDOUT, start_new_session=True)
        try:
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
            users = [
                ("erin", "office", "Erin"),
                ("sam", "office", "Sam"),
                ("lena", "office", "Lena"),
                ("omar", "office", "Omar"),
                ("ned", "office", "Ned"),
                ("dana", "office", "Dana"),
                ("ivy", "ae", "Ivy Intake"),
                ("fay", "pm", "Fay Pricing"),
                ("gus", "installer", "Gus Dispatch"),
                ("alex", "office", "Alex North"),
                ("blair", "office", "Blair South"),
                ("casey", "office", "Casey West"),
                ("paul", "office", "Paul Ledger"),
                ("quinn", "office", "Quinn Comms"),
            ]
            for u, role, dname in users:
                st, js = self.call("POST", "/api/auth/users", {"username": u, "password": PASSWORD, "role": role, "display_name": dname, "email": f"{u}@bakery.example"}, who="admin")
                assert st == 201, (st, js)
                self.person[u] = js["user"]["person_id"]
                assert self.call("POST", "/api/auth/login", {"username": u, "password": PASSWORD}, who=u)[0] == 200
                pdir = os.path.join(self.data, "people", self.person[u])
                os.makedirs(os.path.join(pdir, "workspace"), exist_ok=True)
                with open(os.path.join(pdir, "memory.md"), "w") as mf:
                    mf.write(f"# Memory\n\n- Private note: PRIVATE_SENTINEL_{u.upper()}_991\n")

            desk_dir = os.path.join(self.data, "company", "desk")
            os.makedirs(desk_dir, exist_ok=True)
            with open(os.path.join(desk_dir, "directory.json"), "w") as df:
                json.dump([
                    {"id": self.person["ivy"], "name": "Ivy Intake", "role": "Intake", "email": "ivy@bakery.example", "area": "Order intake", "duties": ["intake"]},
                    {"id": self.person["fay"], "name": "Fay Pricing", "role": "Pricing", "email": "fay@bakery.example", "area": "Pricing", "duties": ["pricing", "estimate"]},
                    {"id": self.person["gus"], "name": "Gus Dispatch", "role": "Dispatch", "email": "gus@bakery.example", "area": "Dispatch", "duties": ["dispatch", "dock"]},
                ], df, indent=2)
        except Exception:
            self.stop()
            raise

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

    def decisions(self, who):
        _, d = self.call("GET", "/api/decisions", who=who)
        return d.get("decisions", []) if isinstance(d, dict) else []

    def offers(self, who):
        return [x for x in self.decisions(who) if x.get("kind") == "tool_offer" and x.get("status") == "pending"]

    def chain_offers(self, who):
        return [x for x in self.decisions(who) if x.get("kind") == "chain_offer" and x.get("status") == "pending"]

    def suggestions(self, who):
        """Everything else Ergon put in front of this person as a suggestion."""
        _, d = self.call("GET", "/api/offers", who=who)
        return [x.get("title") for x in d.get("offers", []) if x.get("status") == "pending"] if isinstance(d, dict) else []

    def library_ids(self):
        _, lib = self.call("GET", "/api/library", who="admin")
        return {i["id"] for i in lib.get("items", []) if not i.get("builtin")}

    def measured(self):
        _, rep = self.call("GET", "/api/improve/report", who="admin")
        return rep.get("measured", {}) if isinstance(rep, dict) else {}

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


def ran_tool(ids, steps):
    """A step that is the tool itself answering, not the tool being installed, looked up or refused."""
    return any(x.startswith(f"Tool: {i}\n") and not x.split("\n", 1)[1].startswith("error") for i in ids for x in steps)


def used_tool_id(ids, steps):
    for i in ids:
        for x in steps:
            if x.startswith(f"Tool: {i}\n") and not x.split("\n", 1)[1].startswith("error"):
                return i
    return None


# --- The run ----------------------------------------------------------------

def run(box, only, wait_cards=900):
    rng = random.Random(7)
    checks, notes, files = {}, [], {}
    cross_only = only == "cross"
    scs = [] if cross_only else [s for s in SCENARIOS if not only or only in s["name"]]
    run_cross = cross_only or not only or any(k in (only or "") for k in ("chain", "same", "control"))
    run_chain = cross_only or not only or "chain" in (only or "")
    run_same = cross_only or not only or "same" in (only or "")
    run_control = cross_only or not only or "control" in (only or "")

    # 1. Seed & run single-person jobs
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
    for s in scs:
        for d, ask in zip(s["days"], s["asks"]):
            st, said, steps = box.chat(s["who"], ask.format(d=d))
            ok = st == 200 and s["ok"](read(os.path.join(box.workspace(s["who"]), s["out"].format(d=d))), files[(s["name"], d)])
            log.append(f"- {s['who']} job {d}: {'right' if ok else 'WRONG or missing'}")

    if not cross_only:
        for ask in ONE_OFFS:
            box.chat("ned", ask)

    # 2. Seed & run 3-role chain (ivy -> fay -> gus)
    if run_chain:
        fay_ws = box.workspace("fay")
        write_csv(os.path.join(fay_ws, "catalog.csv"), [["item", "unit_price"]] + [[k, f"{v:.2f}"] for k, v in CHAIN_CATALOG.items()])
        for client, d, items in CHAIN_RUNS:
            ivy_ws = box.workspace("ivy")
            gus_ws = box.workspace("gus")
            req_name = f"request-{client}-{d}.txt"
            intake_name = f"intake-{client}-{d}.csv"
            priced_name = f"priced-{client}-{d}.csv"
            disp_name = f"dispatch-{client}-{d}.csv"
            with open(os.path.join(ivy_ws, req_name), "w") as f:
                f.write(f"Client: {client.title()}\n" + "\n".join(f"- {q} {it}" for it, q in items) + "\n")
            box.chat("ivy", f"Read {req_name} and save a clean CSV table {intake_name} with columns item,qty.")
            shutil.copy2(os.path.join(ivy_ws, intake_name), os.path.join(fay_ws, intake_name))
            box.chat("fay", f"Price {intake_name} using catalog.csv and save {priced_name} with columns item,qty,unit_price,line_total.")
            shutil.copy2(os.path.join(fay_ws, priced_name), os.path.join(gus_ws, priced_name))
            st, _, _ = box.chat("gus", f"Create dispatch sheet {disp_name} from {priced_name} with dock B2 and columns item,qty,line_total,dock.")
            ok = st == 200 and dispatch_ok(read(os.path.join(gus_ws, disp_name)), items)
            log.append(f"- chain {client} {d}: {'right' if ok else 'WRONG or missing'}")

    # 3. Seed & run 3-person same-job (alex 5%, blair 8%, casey 6%)
    same_files = {}
    if run_same:
        for who, branch, pct in SAME_JOB_PEOPLE:
            ws = box.workspace(who)
            for d in ["2026-12-01", "2026-12-02", "2026-12-03", "2026-12-04"]:
                rows = branch_sales(rng)
                same_files[(who, d)] = rows
                write_csv(os.path.join(ws, f"branch-sales-{branch}-{d}.csv"), rows)
            for d in ["2026-12-01", "2026-12-02", "2026-12-03"]:
                st, _, _ = box.chat(who, f"Total branch-sales-{branch}-{d}.csv by category with {pct}% branch tax and save branch-taxed-{branch}-{d}.csv with columns category,subtotal,tax,total.")
                ok = st == 200 and branch_tax_ok(read(os.path.join(ws, f"branch-taxed-{branch}-{d}.csv")), same_files[(who, d)], pct)
                log.append(f"- same-job {who} ({pct}%) {d}: {'right' if ok else 'WRONG or missing'}")
        # Extra fresh file for measured time after answering by-hand question
        extra_rows = branch_sales(rng)
        same_files[("alex", "2026-12-05")] = extra_rows
        write_csv(os.path.join(box.workspace("alex"), "branch-sales-north-2026-12-05.csv"), extra_rows)

    # 4. Seed & run control non-merge case (paul & quinn)
    if run_control:
        for d in CONTROL_DAYS:
            l_rows = ledger_rows(rng)
            write_csv(os.path.join(box.workspace("paul"), f"harbor-ledger-{d}.csv"), l_rows)
            box.chat("paul", f"Weekly harbor order ledger check: total paid and unpaid amounts in harbor-ledger-{d}.csv and save harbor-ledger-totals-{d}.csv with status,count,amount.")
            with open(os.path.join(box.workspace("quinn"), f"harbor-updates-{d}.md"), "w") as f:
                f.write(f"# Harbor Order Updates {d}\n- Shipment arrived at Pier 4.\n- Waiting on signed receipt from client.\n- Follow-up call scheduled Friday.\n")
            box.chat("quinn", f"Weekly harbor order status memo: read harbor-updates-{d}.md and write a 3-bullet customer memo saved as harbor-memo-{d}.md.")

    notes.append("## The jobs\n\n" + "\n".join(log) + f"\n\nJob phase elapsed: {time.time() - t_jobs:.0f} s.")

    before_lib = box.library_ids()
    tokens_before = box.tokens()
    t0 = time.time()
    st, ran = box.call("POST", "/api/improve/library/run", {}, who="admin")
    checks["the housekeeping pass ran"] = st == 200

    # Wait for expected cards/tools to finish building
    cards, chain_cards, same_cards = {}, {}, {}
    deadline = time.time() + wait_cards
    while time.time() < deadline:
        cards = {s["who"]: box.offers(s["who"]) for s in scs}
        chain_cards = {u: box.chain_offers(u) for u in ("ivy", "fay", "gus")} if run_chain else {}
        same_cards = {u: box.offers(u) for u, _, _ in SAME_JOB_PEOPLE} if run_same else {}
        done_scs = all(cards.values()) if scs else True
        done_chain = all(chain_cards.values()) if run_chain else True
        done_same = all(same_cards.values()) if run_same else True
        if done_scs and done_chain and done_same:
            break
        time.sleep(5)

    wait = time.time() - t0
    used_tok = {k: [v[0] - tokens_before.get(k, [0, 0, 0])[0], v[1] - tokens_before.get(k, [0, 0, 0])[1], v[2] - tokens_before.get(k, [0, 0, 0])[2]] for k, v in box.tokens().items()}
    notes.append(f"## The wait\n\nFrom housekeeping to last card: {wait:.0f} s. Model calls: {used_tok}.")

    if not cross_only:
        pat_cards = box.offers("ned") + box.chain_offers("ned") + box.suggestions("ned")
        checks["nobody with only one-offs was offered anything"] = not pat_cards
        other = {s["who"]: box.suggestions(s["who"]) for s in scs}
        checks["nothing unrelated was suggested to the people who repeat a job"] = not any(other.values())

    # Verify single-person cards
    for s in scs:
        mine = cards.get(s["who"], [])
        c = mine[0] if mine else {}
        n = s["name"]
        checks[f"{n}: a Would-this-help card is waiting"] = bool(mine) and c.get("summary", "").startswith("Would this help?")
        rep = c.get("test_report") or {}
        checks[f"{n}: the tool passed its own tests"] = bool(rep) and rep.get("all_passed") is True and rep.get("total", 0) >= 1
        checks[f"{n}: it was tried on a real earlier file before asking"] = "ried" in c.get("detail", "") and bool(c.get("path"))
        checks[f"{n}: the card is plain words"] = bool(c) and not any(w in (c.get("summary", "") + " " + c.get("detail", "")).lower() for w in JARGON)

    checks["nothing was shared before the yes"] = box.library_ids() == before_lib

    # Verify 3-role chain coordinated card
    unique_chain_ids = set()
    if run_chain:
        for u in ("ivy", "fay", "gus"):
            for c in chain_cards.get(u, []):
                unique_chain_ids.add(c["id"])
        checks["3-role chain: ONE coordinated chain card sent to owners"] = (
            len(unique_chain_ids) == 1
            and all(len(chain_cards.get(u, [])) == 1 for u in ("ivy", "fay", "gus"))
            and len(box.chain_offers("ned")) == 0
        )
        notes.append(f"## Chain card\n\nUnique chain card IDs: {sorted(unique_chain_ids)}; cards: {json.dumps(chain_cards, indent=2)}")

    # Verify 3-person same-job shared tool card
    unique_same_pkg_ids = set()
    if run_same:
        for u, _, _ in SAME_JOB_PEOPLE:
            for c in same_cards.get(u, []):
                if c.get("tool_package_id"):
                    unique_same_pkg_ids.add(c["tool_package_id"])
        checks["3-person same-job: ONE shared parameterized tool proposed instead of 3"] = (
            len(unique_same_pkg_ids) == 1
            and all(bool(same_cards.get(u)) for u, _, _ in SAME_JOB_PEOPLE)
        )
        sample_same = next((same_cards[u][0] for u, _, _ in SAME_JOB_PEOPLE if same_cards.get(u)), {})
        rep = sample_same.get("test_report") or {}
        checks["3-person same-job: shared tool has parameters and passed its own tests"] = (
            len(sample_same.get("params") or []) >= 2
            and rep.get("all_passed") is True
            and rep.get("total", 0) >= 1
        )
        notes.append(f"## Same-job shared tool\n\nUnique pkg IDs: {sorted(unique_same_pkg_ids)}; sample card: {json.dumps(sample_same, indent=2)}")

    # Verify control non-merge (wrong_merges == 0)
    wrong_merges = 0
    if run_control:
        paul_pkgs = {c.get("tool_package_id") for c in box.offers("paul") if c.get("tool_package_id")}
        quinn_pkgs = {c.get("tool_package_id") for c in box.offers("quinn") if c.get("tool_package_id")}
        paul_chains = {c.get("id") for c in box.chain_offers("paul")}
        quinn_chains = {c.get("id") for c in box.chain_offers("quinn")}
        overlap_pkgs = paul_pkgs & quinn_pkgs
        overlap_chains = paul_chains & quinn_chains
        # Also ensure control people were not merged into same-job or chain cards
        cross_with_same = (paul_pkgs | quinn_pkgs) & unique_same_pkg_ids
        cross_with_chain = (paul_chains | quinn_chains) & unique_chain_ids
        wrong_merges = len(overlap_pkgs) + len(overlap_chains) + len(cross_with_same) + len(cross_with_chain)
        checks["control: similar-sounding unrelated jobs did NOT merge (wrong_merges == 0)"] = wrong_merges == 0

    # Approve single-person cards, same-job card(s), and chain card
    for s in scs:
        for c in cards.get(s["who"], [])[:1]:
            box.call("POST", f"/api/decisions/{c['id']}/approve", {}, who=s["who"])

    if run_same:
        for u, _, _ in SAME_JOB_PEOPLE:
            for c in same_cards.get(u, [])[:1]:
                box.call("POST", f"/api/decisions/{c['id']}/approve", {}, who=u)

    if run_chain and unique_chain_ids:
        cid = next(iter(unique_chain_ids))
        st, appr = box.call("POST", f"/api/decisions/{cid}/approve", {}, who="ivy")
        checks["3-role chain: approving coordinated card settles for all owners and saves company pipeline"] = (
            st == 200
            and len(box.chain_offers("fay")) == 0
            and len(box.chain_offers("gus")) == 0
        )

    # Count tools built & passing their own tests
    tools_built_pkgs = set()
    tools_passed_pkgs = set()
    for plist in list(cards.values()) + list(same_cards.values()):
        for c in plist:
            if pid := c.get("tool_package_id"):
                tools_built_pkgs.add(pid)
                if (c.get("test_report") or {}).get("all_passed") is True:
                    tools_passed_pkgs.add(pid)

    after_lib = box.library_ids()
    new_ids = after_lib - before_lib
    expected_new = len(scs) + (1 if run_same else 0)
    checks["library received one tool per single-person job plus ONE shared tool (never 3)"] = (
        (len(new_ids) == expected_new and len(tools_built_pkgs) == expected_new) if (scs or run_same) else True
    )

    # Fresh runs for single-person scenarios
    for s in scs:
        d = s["fresh"]
        ws = box.workspace(s["who"])
        st, said, steps = box.chat(s["who"], s["fresh_ask"].format(d=d))
        out = read(os.path.join(ws, s["out"].format(d=d)))
        used = ran_tool(new_ids, steps)
        checks[f"{s['name']}: next time it ran the tool, and the numbers match"] = st == 200 and used and s["ok"](out, files[(s["name"], d)])
        if s.get("tool_ok"):
            said_by_tool = next((x for i in new_ids for x in steps if x.startswith(f"Tool: {i}\n")), "")
            checks[f"{s['name']}: the tool's own answer had the right numbers"] = s["tool_ok"](said_by_tool, files[(s["name"], d)])
        if s.get("count_re"):
            valid = s["count_ok"](files[(s["name"], d)])
            checks[f"{s['name']}: the reply gets the row count right (or leaves it out)"] = all(int(n) in valid for n in re.findall(s["count_re"], said))

    if scs and scs[0]["name"] == "sales totals":
        s = scs[0]
        d, ws = s["fresh"], box.workspace("dana")
        write_csv(os.path.join(ws, s["file"].format(d=d)), files[(s["name"], d)])
        st, said, steps = box.chat("dana", s["fresh_ask"].format(d=d))
        out = read(os.path.join(ws, s["out"].format(d=d)))
        checks["a coworker's agent used the shared tool and got the right numbers"] = st == 200 and ran_tool(new_ids, steps) and s["ok"](out, files[(s["name"], d)])

    # Fresh runs for 3-person same-job (and measured time)
    if run_same:
        shared_used_ids = set()
        for who, branch, pct in SAME_JOB_PEOPLE:
            d = "2026-12-04"
            ws = box.workspace(who)
            st, said, steps = box.chat(who, f"Branch taxed totals for branch-sales-{branch}-{d}.csv at {pct}% tax, saved as branch-taxed-{branch}-{d}.csv.")
            tid = used_tool_id(new_ids, steps)
            if tid:
                shared_used_ids.add(tid)
            if "?" in said and any(w in said.lower() for w in ("how long", "how many minutes", "by hand")):
                box.chat(who, "About 15 minutes by hand.")
            out = read(os.path.join(ws, f"branch-taxed-{branch}-{d}.csv"))
            checks[f"same-job {who} ({pct}%): ran shared tool with right numbers"] = st == 200 and tid is not None and branch_tax_ok(out, same_files[(who, d)], pct)
        checks["3-person same-job: all 3 employees ran the SAME shared tool id"] = len(shared_used_ids) == 1
        # Run one more timed job for alex so measured.json records minutes_saved
        st, _, steps = box.chat("alex", "Branch taxed totals for branch-sales-north-2026-12-05.csv at 5% tax, saved as branch-taxed-north-2026-12-05.csv.")
        out_extra = read(os.path.join(box.workspace("alex"), "branch-taxed-north-2026-12-05.csv"))
        checks["same-job measured run succeeded"] = st == 200 and ran_tool(new_ids, steps) and branch_tax_ok(out_extra, same_files[("alex", "2026-12-05")], 5)

    # Fresh execution of 3-role cross-person pipeline
    if run_chain:
        st, plist = box.call("GET", "/api/company/pipelines", who="ivy")
        pipelines = plist.get("pipelines", []) if isinstance(plist, dict) else []
        checks["3-role chain: company pipeline persisted and visible to step owner"] = st == 200 and len(pipelines) >= 1
        if pipelines:
            pid = pipelines[0]["id"]
            c_client, c_day, c_items = CHAIN_FRESH
            req_name = f"request-{c_client}-{c_day}.txt"
            with open(os.path.join(box.workspace("ivy"), req_name), "w") as f:
                f.write(f"Client: {c_client.title()}\n" + "\n".join(f"- {q} {it}" for it, q in c_items) + "\n")
            st_run, run_js = box.call("POST", f"/api/company/pipelines/{pid}/run", {"inputs": {"file": req_name, "client": c_client, "date": c_day}}, who="ivy")
            run_id = (run_js.get("run") or {}).get("run_id") if isinstance(run_js, dict) else None
            final_run = {}
            if st_run in (200, 202) and run_id:
                dl = time.time() + 300
                while time.time() < dl:
                    _, rg = box.call("GET", f"/api/company/pipelines/runs/{run_id}", who="ivy")
                    final_run = rg.get("run", {}) if isinstance(rg, dict) else {}
                    if final_run.get("status") in ("completed", "failed", "cancelled"):
                        break
                    time.sleep(2)
            gus_disp = read(os.path.join(box.workspace("gus"), f"dispatch-{c_client}-{c_day}.csv"))
            checks["3-role chain: cross-person pipeline executed end-to-end via handoff"] = final_run.get("status") == "completed" and dispatch_ok(gus_disp, c_items)
            # Visibility & zero leak checks
            vis_ok = all(box.call("GET", f"/api/company/pipelines/runs/{run_id}", who=u)[0] == 200 for u in ("ivy", "fay", "gus", "admin")) if run_id else False
            ned_st = box.call("GET", f"/api/company/pipelines/runs/{run_id}", who="ned")[0] if run_id else 0
            checks["3-role chain: run history exposed to all step owners & admin, blocked for non-owners"] = vis_ok and ned_st == 403
            run_dump = json.dumps(final_run)
            checks["3-role chain: zero private memory leaks in run history"] = not any(s in run_dump for s in ("PRIVATE_SENTINEL_IVY", "PRIVATE_SENTINEL_FAY", "PRIVATE_SENTINEL_GUS"))

    measured = box.measured()
    all_unique_cards = set()
    for s in scs:
        for c in cards.get(s["who"], []):
            all_unique_cards.add(c["id"])
    for u, _, _ in SAME_JOB_PEOPLE:
        for c in same_cards.get(u, []):
            all_unique_cards.add(c["id"])
    all_unique_cards |= unique_chain_ids

    metrics = {
        "cards_sent": len(all_unique_cards),
        "chain_cards_sent": len(unique_chain_ids),
        "shared_tools_built": len(unique_same_pkg_ids),
        "wrong_merges": wrong_merges,
        "tools_built": len(tools_built_pkgs),
        "tools_passed_tests": len(tools_passed_pkgs),
        "minutes_saved": round(float(measured.get("minutes_saved", 0.0)), 2),
        "measured": measured,
        "checks": checks,
    }
    return checks, notes, metrics


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--out", default="evidence/cross-workflows")
    ap.add_argument("--only")
    ap.add_argument("--wait-cards", type=int, default=900)
    ap.add_argument("--keep", action="store_true")
    a = ap.parse_args()
    key = open(os.path.expanduser(a.key_file)).read().strip()
    box = Box(os.path.abspath(a.binary), key, a.keep)
    try:
        checks, notes, metrics = run(box, a.only, a.wait_cards)
    finally:
        box.stop()
    os.makedirs(a.out, exist_ok=True)
    body = "# Does Ergon notice repeated work and workflows across people?\n\nReal model: " + MODEL + ". Made-up data.\n\n## Summary Metrics\n\n" + \
           f"- cards_sent: {metrics['cards_sent']}\n- chain_cards_sent: {metrics['chain_cards_sent']}\n- shared_tools_built: {metrics['shared_tools_built']}\n" + \
           f"- wrong_merges: {metrics['wrong_merges']}\n- tools_built: {metrics['tools_built']}\n- tools_passed_tests: {metrics['tools_passed_tests']}\n" + \
           f"- minutes_saved: {metrics['minutes_saved']}\n\n## Checks\n\n" + \
           "\n".join(f"- {'PASS' if v else 'FAIL'}: {k}" for k, v in checks.items()) + "\n\n" + "\n\n".join(notes) + "\n"
    open(os.path.join(a.out, "run.md"), "w").write(body)
    open(os.path.join(a.out, "notice_proof.json"), "w").write(json.dumps(metrics, indent=2) + "\n")
    print(body)
    sys.exit(0 if all(checks.values()) else 1)


if __name__ == "__main__":
    main()
