#!/usr/bin/env python3
"""Real-model proof that Ergon learns a task it has no tool for, by asking or from a video.

  python3 scripts/teach_proof.py BINARY --key-file PATH [--out evidence/teach] [--only NAME]

Starts a fresh Ergon company box (an administrator and one signed-in employee) on the real model, then for each task
an employee asks for something new. A second model call plays the employee: it answers the
agent's questions only from that employee's fact sheet. The run passes a task when Ergon asked
before building, built a tool whose try-out on copies of the real files has the right numbers,
left the real files alone, waited for a yes, put the tool in the library on the yes, and turned a
later correction into a new tested version. Demo data only. The key is read from the file and
handed to the server and the employee stand-in in memory; it is never printed or written.
"""
import argparse, http.client, json, os, shutil, socket, subprocess, sys, tempfile, time, urllib.request

BASE = "https://opencode.ai/inference/go/openai/v1"
MODEL = "hy4-flash"
HERE = os.path.dirname(os.path.abspath(__file__))
PASSWORD = "Teach-Proof-Passphrase-2026!"
SETUP_CODE = "teach-proof-setup-code"


def xlsx(path, header, rows):
    import openpyxl
    wb = openpyxl.Workbook()
    ws = wb.active
    ws.append(header)
    for r in rows:
        ws.append(r)
    wb.save(path)


SALES = [  # date, rep, customer, region, amount, type
    ("2026-11-30", "Ana", "Maple Grove High", "North", 1840.00, "sale"),
    ("2026-12-01", "Ben", "Belmont Library", "South", 920.50, "sale"),
    ("2026-12-01", "Ana", "Harbor Schools", "North", 3105.25, "sale"),
    ("2026-12-02", "Cleo", "Cedar Ridge Academy", "East", 760.00, "sale"),
    ("2026-12-03", "Ben", "Belmont Library", "South", -120.50, "return"),
    ("2026-12-03", "Cleo", "Summit Hall", "East", 2210.00, "sale"),
    ("2026-12-04", "Ana", "Maple Grove High", "North", 455.75, "sale"),
    ("2026-12-04", "Ben", "Oakwood Library", "South", 1390.00, "sale"),
]
POS = [  # po, vendor, contact, item, promised, status
    ("PO-7781", "Kessler Steel", "orders@kessler.example", "Chair frames x200", "2026-12-01", "open"),
    ("PO-7782", "Brightline Fabrics", "sam@brightline.example", "Seat fabric 80 m", "2026-12-12", "open"),
    ("PO-7783", "Northway Freight", "dispatch@northway.example", "Pallet pickup", "2026-11-28", "open"),
    ("PO-7784", "Kessler Steel", "orders@kessler.example", "Table legs x96", "2026-11-30", "received"),
    ("PO-7785", "Dalton Plastics", "kim@dalton.example", "Glides x1000", "2026-12-04", "open"),
]
ORDERS = [  # order, customer, item, qty, ship by, status
    ("SO-2291", "Maple Grove High", "Folding chair FC-20", 120, "2026-12-14", "new"),
    ("SO-2292", "Belmont Library", "Book cart BC-4", 6, "2026-12-18", "entered"),
    ("SO-2293", "Harbor Schools", "Stack table ST-60", 24, "2026-12-21", "new"),
    ("SO-2294", "Summit Hall", "Lectern LT-2", 2, "2026-12-22", "entered"),
    ("SO-2295", "Oakwood Library", "Reading chair RC-8", 40, "2027-01-08", "new"),
]


def setup_sales(ws):
    xlsx(os.path.join(ws, "sales-week-49.xlsx"), ["Date", "Rep", "Customer", "Region", "Amount", "Type"], SALES)


def setup_pos(ws):
    with open(os.path.join(ws, "open-pos.csv"), "w") as f:
        f.write("PO,Vendor,Contact,Item,Promised,Status\n")
        for r in POS:
            f.write(",".join(r) + "\n")


def setup_orders(ws):
    xlsx(os.path.join(ws, "new-orders.xlsx"), ["Order", "Customer", "Item", "Qty", "Ship by", "Status"], ORDERS)
    shutil.copy(os.path.join(HERE, "..", "evidence", "teach", "entering-orders.webm"), os.path.join(ws, "entering-orders.webm"))


def setup_deliveries(ws):
    with open(os.path.join(ws, "deliveries-dec-13.csv"), "w") as f:
        f.write("Order,Customer,Promised,Delivered\n"
                "D-501,Willow Arts,2026-12-08,2026-12-08\n"
                "D-502,Elm Park School,2026-12-09,2026-12-11\n"
                "D-503,Aspen Clinic,2026-12-12,\n"
                "D-504,Spruce Hall,2026-12-15,\n"
                "D-505,Ivy Dental,2026-12-10,2026-12-10\n")
    # Made by another Ergon agent running its late-deliveries skill on screen (evidence/teach/agent-made/record.cjs).
    shutil.copy(os.path.join(HERE, "..", "evidence", "teach", "agent-made", "late-deliveries.webm"), os.path.join(ws, "late-deliveries.webm"))


def money(x):
    return f"{x:,.2f}"


total = sum(r[4] for r in SALES)
TASKS = [
    {
        "name": "weekly-sales-report",
        "role": "Dana, office manager",
        "setup": setup_sales,
        "files": ["sales-week-49.xlsx"],
        "ask": "Every Monday I put together the weekly sales report from the sales spreadsheet for Pat, the owner. Can you take that over for me?",
        "facts": "The sales file for this week is sales-week-49.xlsx; next week it will be sales-week-50.xlsx, same columns. "
                 "The report has: total sales for the week, the total for each rep, and the biggest customer by amount. Returns are already negative numbers and simply count against the total. "
                 f"For this week the total should be {money(total)}, Ana {money(1840+3105.25+455.75)}, Ben {money(920.50-120.50+1390)}, Cleo {money(760+2210)}. "
                 "Save it as weekly-sales-report.md. I email it to Pat myself, so nothing gets sent. It is fine to write a small reusable tool for it.",
        "expect": [money(total).replace(",", ""), "5401", "2190", "2970"],
        "reject": [],
        "correct": "From now on, please also list returns on their own line in the report (amount and customer) so Pat sees them.",
    },
    {
        "name": "vendor-follow-ups",
        "role": "Luis, purchasing",
        "setup": setup_pos,
        "files": ["open-pos.csv"],
        "ask": "Each morning I chase vendors whose deliveries are late. Can you do that for me?",
        "facts": "Today is 2026-12-07. The list is open-pos.csv. A PO is late when its Promised date is before today and its Status is open; received ones are done. "
                 "For each late PO write a short polite email to the Contact address naming the PO and the item and asking for a new delivery date, signed Luis. "
                 "Put all drafts in vendor-followups.md. Never send anything without me looking first. A reusable tool is fine.",
        "expect": ["PO-7781", "PO-7783", "PO-7785", "orders@kessler.example", "dispatch@northway.example"],
        "reject": ["PO-7782", "PO-7784"],
        "correct": "Please also include the vendor name in each email subject line from now on.",
    },
    {
        "name": "order-entry-from-video",
        "role": "Mia, customer service",
        "setup": setup_orders,
        "files": ["new-orders.xlsx"],
        "attach": ["entering-orders.webm"],
        "ask": "Watch this recording and learn how I do this, so you can do it for me next time.",
        "facts": "The sheet is new-orders.xlsx; the recording is entering-orders.webm. I only enter rows whose Status is new; entered ones are done. "
                 "Customer goes in Customer, the code at the end of the Item name goes in Product code (for example FC-20), Qty in Quantity, Ship by goes in Deliver by written MM/DD/YYYY, and the Order number goes in Customer PO / our ref. "
                 "Order Desk is a program on my computer. For now I want a list of exactly what to type for each new order, saved as orders-to-enter.csv, and I will check it before anything is typed in. A reusable tool is fine.",
        "expect": ["SO-2291", "SO-2293", "SO-2295", "FC-20", "ST-60", "RC-8", "12/14/2026", "01/08/2027"],
        "reject": ["SO-2292", "SO-2294"],
        "correct": "Please put the columns in the same order as the Order Desk form: Customer, Product code, Quantity, Deliver by, Our ref.",
    },
    {
        "name": "late-deliveries-from-agent-video",
        "role": "Sam, dispatch",
        "setup": setup_deliveries,
        "files": ["deliveries-dec-13.csv"],
        "attach": ["late-deliveries.webm"],
        "ask": "This recording shows another desk's assistant doing my late-deliveries check. Watch it and learn it, so you can do it for me from now on.",
        "facts": "This week's log is deliveries-dec-13.csv and today is 2026-12-13; each week has a new log with the same columns. "
                 "A delivery is late when it arrived after the Promised date, or when it has not arrived and the Promised date is before today. "
                 "List each late one with order, customer and what happened, and the count, in Late deliveries.md. Nothing gets sent. A reusable tool is fine.",
        "expect": ["D-502", "D-503"],
        "reject": ["D-501", "D-504", "D-505"],
        "correct": "From now on, put the ones that still have not arrived first, under their own heading.",
    },
]


class Llm:
    def __init__(self, key):
        self.key, self.calls, self.prompt_tokens, self.completion_tokens = key, 0, 0, 0

    def say(self, system, user):
        body = json.dumps({"model": MODEL, "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}], "temperature": 0.3}).encode()
        req = urllib.request.Request(BASE + "/chat/completions", body, {"Content-Type": "application/json", "Authorization": "Bearer " + self.key, "User-Agent": "ergon-teach-proof/1", "x-opencode-session": "teach-proof"})
        for attempt in range(3):
            try:
                with urllib.request.urlopen(req, timeout=120) as r:
                    d = json.load(r)
                self.calls += 1
                u = d.get("usage") or {}
                self.prompt_tokens += u.get("prompt_tokens", 0)
                self.completion_tokens += u.get("completion_tokens", 0)
                return d["choices"][0]["message"]["content"].strip()
            except Exception as e:  # noqa: BLE001 - retry any network hiccup, then give up
                if attempt == 2:
                    raise
                time.sleep(3)


def employee(llm, task, agent_said):
    return llm.say(
        f"You are {task['role']} at a small furniture supplier, chatting with your work assistant. Answer its questions briefly and plainly, "
        f"only from these facts (say you don't know otherwise). If it shows steps and they match the facts, say yes and correct anything wrong. "
        f"If it is waiting for your yes on a card, say you will look at the card. Facts: {task['facts']}",
        f"Your assistant wrote:\n{agent_said}\n\nWrite your reply to it.")


class Ergon:
    def __init__(self, binary, data, key):
        self.port = free_port()
        self.cookie = None
        env = dict(os.environ, ERGON_DATA_DIR=data, ERGON_MODEL_BASE_URL=BASE, ERGON_MODEL_ID=MODEL, ERGON_MODEL_API_KEY=key,
                   ERGON_NO_AUTO_MODEL="1", ERGON_LOG_STDERR="0", ERGON_DISABLE_SCHEDULER="1", ERGON_SETUP_CODE=SETUP_CODE)
        self.log = open(os.path.join(data, "..", "server.log"), "ab")
        self.proc = subprocess.Popen([binary, "--no-open", "--host", "127.0.0.1", "--port", str(self.port), "--data", data],
                                     env=env, stdout=self.log, stderr=self.log, start_new_session=True)
        for _ in range(600):
            try:
                if self.call("GET", "/api/health")[0] == 200:
                    break
            except OSError:
                time.sleep(0.1)
        else:
            raise SystemExit("server did not start")
        # A company box: an administrator, and the employee who asks, signed in on their own account.
        st, js = self.call("POST", "/api/auth/setup", {"username": "admin", "password": PASSWORD, "display_name": "Pat Owner", "email": "pat@company.example", "setup_code": SETUP_CODE})
        assert st in (200, 201), (st, js)
        st, js = self.call("POST", "/api/auth/users", {"username": "employee", "password": PASSWORD, "role": "office", "display_name": "Employee", "email": "employee@company.example"})
        assert st == 201, (st, js)
        self.workspace = os.path.join(data, "people", js["user"]["person_id"], "workspace")
        self.cookie = None
        st, js = self.call("POST", "/api/auth/login", {"username": "employee", "password": PASSWORD})
        assert st == 200, (st, js)

    def call(self, method, path, body=None, timeout=900):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=timeout)
        headers = {"Content-Type": "application/json", **({"Cookie": self.cookie} if self.cookie else {})}
        c.request(method, path, json.dumps(body) if body is not None else None, headers)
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


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


def pending_offers(e):
    _, d = e.call("GET", "/api/decisions")
    return [x for x in d.get("decisions", []) if x.get("kind") == "tool_offer" and x.get("status") == "pending"]


def thread_steps(e, tid):
    _, t = e.call("GET", f"/api/threads/{tid}")
    return t.get("messages", []) if isinstance(t, dict) else []


def run_task(binary, key, llm, task, out):
    root = tempfile.mkdtemp(prefix=f"teach-{task['name']}-")
    data = os.path.join(root, "data")
    os.makedirs(data)
    e = Ergon(binary, data, key)
    ws = e.workspace
    os.makedirs(ws, exist_ok=True)
    task["setup"](ws)
    originals = {f: open(os.path.join(ws, f), "rb").read() for f in task["files"]}
    log, checks, tid = [], {}, None
    try:
        message, body = task["ask"], {}
        if task.get("attach"):
            body["attachments"] = task["attach"]
        asked_before_building = None
        for turn in range(7):
            body.update({"message": message, "thread_id": "main"})
            log.append({"who": "employee", "text": message})
            t0 = time.time()
            status, reply = e.call("POST", "/api/chat", body)
            body = {}
            if status != 200:
                _, t = e.call("GET", "/api/threads/main")
                msgs = t.get("messages", []) if isinstance(t, dict) else []
                last_user = max((i for i, m in enumerate(msgs) if m.get("role") == "user"), default=0)
                log.append({"who": "ergon", "error": reply, "tools": [m["content"][:400] for m in msgs[last_user + 1:] if m.get("role") in ("step", "error")]})
                break
            tid = "main"
            msgs = reply.get("messages", [])
            last_user = max(i for i, m in enumerate(msgs) if m.get("role") == "user")
            steps = [m["content"][:400] for m in msgs[last_user + 1:] if m.get("role") == "step"]
            said = next((m["content"] for m in reversed(msgs) if m.get("role") == "assistant"), "")
            log.append({"who": "ergon", "seconds": round(time.time() - t0, 1), "tools": steps, "text": said})
            built = any("build_tool" in s for s in steps)
            if asked_before_building is None:
                asked_before_building = not built
            if pending_offers(e):
                break
            message = employee(llm, task, said)
        offers = pending_offers(e)
        checks["asked before building"] = bool(asked_before_building)
        checks["waited for a yes"] = len(offers) == 1
        checks["real files untouched"] = all(open(os.path.join(ws, f), "rb").read() == b for f, b in originals.items())
        tried = ""
        if offers:
            o = offers[0]
            log.append({"who": "card", "summary": o.get("summary"), "detail": o.get("detail"), "path": o.get("path")})
            if o.get("path") and os.path.exists(os.path.join(ws, o["path"])):
                tried = open(os.path.join(ws, o["path"]), errors="replace").read()
            tried += "\n" + (o.get("detail") or "")
            log.append({"who": "try-out", "text": tried[:4000]})
            flat = tried.replace(",", "")
            checks["try-out right"] = all(x.replace(",", "") in flat for x in task["expect"]) and not any(x in tried for x in task["reject"])
            e.call("POST", f"/api/decisions/{o['id']}/approve", {})
            _, lib = e.call("GET", "/api/library")
            mine = [i for i in lib.get("items", []) if i.get("origin") == "learned"]
            checks["in the library after yes"] = len(mine) >= 1
            before = {i["id"]: i.get("version", 1) for i in mine}
            log.append({"who": "employee", "text": task["correct"]})
            t0 = time.time()
            cst, reply = e.call("POST", "/api/chat", {"message": task["correct"], "thread_id": tid})
            if cst != 200:
                log.append({"who": "ergon", "error": reply})
            msgs = reply.get("messages", []) if isinstance(reply, dict) else []
            last_user = max((i for i, m in enumerate(msgs) if m.get("role") == "user"), default=0)
            log.append({"who": "ergon", "seconds": round(time.time() - t0, 1), "tools": [m["content"][:300] for m in msgs[last_user + 1:] if m.get("role") == "step"],
                        "text": next((m["content"] for m in reversed(msgs) if m.get("role") == "assistant"), "")})
            _, lib = e.call("GET", "/api/library")
            after = {i["id"]: i.get("version", 1) for i in lib.get("items", []) if i.get("origin") == "learned"}
            # A tested fix lands in the person's own overlay first and is queued for the company library.
            overlay = os.path.join(os.path.dirname(ws), "harness", "overlay_skills.json")
            personal = os.path.exists(overlay) and any(o.get("status") == "active" for o in json.load(open(overlay)).get("skills", []))
            checks["correction made a new tested version"] = any(after.get(k, 0) > v for k, v in before.items()) or len(after) > len(before) or personal
        else:
            checks["try-out right"] = False
            checks["in the library after yes"] = False
            checks["correction made a new tested version"] = False
    finally:
        e.stop()
    usage = reply.get("usage", {}) if isinstance(reply, dict) else {}
    result = {"task": task["name"], "role": task["role"], "passed": all(checks.values()), "checks": checks, "conversation": log, "usage": usage}
    with open(os.path.join(out, f"{task['name']}.json"), "w") as f:
        json.dump(result, f, indent=2)
    shutil.rmtree(root, ignore_errors=True)
    return result


def main():
    global BASE, MODEL
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--out", default=os.path.join(HERE, "..", "evidence", "teach"))
    ap.add_argument("--only")
    ap.add_argument("--base", default=BASE, help="OpenAI-style model service")
    ap.add_argument("--model", default=MODEL)
    a = ap.parse_args()
    BASE, MODEL = a.base, a.model
    key = open(a.key_file).read().strip()
    os.makedirs(a.out, exist_ok=True)
    llm = Llm(key)
    results = []
    for t in TASKS:
        if a.only and t["name"] != a.only:
            continue
        try:
            results.append(run_task(a.binary, key, llm, t, a.out))
        except Exception as ex:  # noqa: BLE001 - one task's crash must not hide the others' results
            results.append({"task": t["name"], "role": t["role"], "passed": False, "checks": {"ran to the end": False}, "error": repr(ex)[:500]})
    lines = ["# Teach Ergon a task: real-model run", "", f"Model {MODEL}. {time.strftime('%Y-%m-%d %H:%M UTC', time.gmtime())}. Employee stand-in calls: {llm.calls}.", ""]
    for r in results:
        lines.append(f"## {r['task']} ({r['role']}): {'PASS' if r['passed'] else 'FAIL'}")
        lines += [f"- {k}: {'yes' if v else 'NO'}" for k, v in r["checks"].items()]
        lines.append("")
    with open(os.path.join(a.out, "run-log.md"), "w") as f:
        f.write("\n".join(lines))
    print("\n".join(lines))
    sys.exit(0 if all(r["passed"] for r in results) else 1)


if __name__ == "__main__":
    main()
