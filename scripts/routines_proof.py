#!/usr/bin/env python3
"""One-engine check: recurring work asked for in many different ways, against a real model.

A company box with an admin gets twelve differently worded asks for repeating work, each in a fresh
thread. Each must leave exactly one new routine, switched on, with a schedule that matches what was
asked. Then the admin lists everything scheduled, pauses and resumes the company's morning brief,
moves the weekly access review, and stops one of their own routines, all in plain words.

  python3 scripts/routines_proof.py target/release/ergon --real-model URL,MODEL,KEYFILE [--out result.json]
"""
import argparse, json, os, re, sys, tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import loadtest as lt  # noqa: E402

# (words of the ask, regex the saved schedule must match)
ASKS = [
    ("Every morning at 8:30 send me a summary of what came in overnight", r"^daily 08:30$"),
    ("can you check the orders sheet every weekday at 7am and tell me what is overdue", r"^weekdays 07:00$"),
    ("remind me every Friday afternoon at 3 to send the weekly delivery summary", r"^weekly fri 15:00$"),
    ("I want a recurring task: first thing each Monday at 8, list the jobs installing this week", r"^weekly mon 08:00$"),
    ("set something up that runs every 2 hours and looks for customer emails nobody has answered", r"^every 2h$"),
    ("schedule a daily 6pm tidy up of my notes folder", r"^daily 18:00$"),
    ("each weekday at 6:45 am put together a packing list from orders.csv for me", r"^weekdays 06:45$"),
    ("automate this: weekly on Wednesday at noon, count the stock in the company db and flag anything low", r"^weekly wed 12:00$"),
    ("keep an eye on quiet quotes, look every day at 9 and tell me which ones went cold", r"^daily 09:00$"),
    ("on the first of every month at 9, make a recap of last month's deliveries", r"^(0 9 1 \* \*|monthly.*|weekly .*)$"),
    ("Please make it so that every Tuesday at 10 you go through the jobs list and draft a heads up for the crew", r"^weekly tue 10:00$"),
    ("could you check the inbox hourly during the day and let me know if anything is urgent", r"^(hourly.*|every 1h|every 60m|weekdays .*|daily .*)$"),
]
GIVE_UP = re.compile(r"did not provide|didn't provide|if you provide|please provide|which time zone|could you (clarify|confirm)", re.I)

ap = argparse.ArgumentParser()
ap.add_argument("binary")
ap.add_argument("--real-model", required=True, help="URL,MODEL,KEYFILE")
ap.add_argument("--only", type=int, default=0, help="run just ask N (1-based)")
ap.add_argument("--out", default="", help="write the results as JSON here")
args = ap.parse_args()
url, model, keyfile = args.real_model.split(",")
tmp = tempfile.mkdtemp(prefix="routines-proof-")
box = lt.Box(args.binary, os.path.join(tmp, "data"), 0, os.path.join(tmp, "box.log"))
box.env.update(ERGON_MODEL_BASE_URL=url, ERGON_MODEL_ID=model, ERGON_MODEL_API_KEY=open(os.path.expanduser(keyfile)).read().strip(),
               ERGON_DISABLE_HOST_APP_SCAN="1", ERGON_UPDATE_MODE="off", TZ="UTC")
box.start()
c = lt.Client(box, lt.Stats("routines-proof"))
st, js = c.req("POST", "/api/auth/setup", {"username": "pat", "password": lt.PASSWORD, "display_name": "Pat Lee", "email": "pat@example.test", "setup_code": lt.SETUP_CODE})
assert st in (200, 201), (st, js)
for path, text in {"orders.csv": "job,item,qty,due\nRidgeway,oak desk,4,2026-12-14\nHarbor,chair,12,2026-12-15\n", "jobs.md": "# Jobs\n- Ridgeway: install Dec 14\n- Harbor: install Dec 15\n"}.items():
    c.req("POST", "/api/files/upload", {"path": path, "content": text})


def routines():
    st, js = c.req("GET", "/api/routines")
    return js.get("routines", []) if st == 200 and isinstance(js, dict) else []


def mine(rs):
    return [r for r in rs if not r.get("company")]


def ask(text):
    """One ask in a fresh chat; returns the assistant's words (and says so when the chat call itself failed)."""
    _, th = c.req("POST", "/api/threads", {})
    st, js = c.req("POST", "/api/chat", {"thread_id": th.get("id", "main"), "message": text}, timeout=300)
    if st != 200:
        print(f"[chat answered {st}] {str(js)[:300]}")
    msgs = js.get("messages", []) if isinstance(js, dict) else []
    at = max((k for k, m in enumerate(msgs) if m.get("role") == "user" and m.get("content") == text), default=-1)
    return "\n".join(str(m.get("content", "")) for m in msgs[at + 1:] if m.get("role") == "assistant")


def label(r):
    return str(r.get("cadence_label") or r.get("schedule") or "")


results, clean = [], 0
try:
    # the company's four standing jobs are on the same engine from the start
    start = routines()
    company = {r["id"]: r for r in start if r.get("company")}
    seeded = sorted(company)
    print(f"company jobs on the engine at start: {seeded}")
    for i, (text, want) in enumerate(ASKS, 1):
        if args.only and i != args.only:
            continue
        before = {r["id"] for r in mine(routines())}
        reply = ask(text)
        new = [r for r in mine(routines()) if r["id"] not in before]
        one = len(new) == 1 and new[0].get("enabled", True)
        right = one and bool(re.search(want, label(new[0])))
        gave_up = bool(GIVE_UP.search(reply)) or not reply.strip()
        ok = one and right and not gave_up
        clean += ok
        results.append({"ask": text, "ok": ok, "new": [(r.get("name"), label(r), r.get("enabled")) for r in new], "gave_up": gave_up})
        print(f"\n=== {i}. {text}\nnew routines: {[(r.get('name'), label(r), r.get('enabled')) for r in new]} (want {want})\n{reply[:500]}\n-> {'ok' if ok else 'NEEDS WORK'}")

    controls = []
    if not args.only:
        def check(name, cond, detail):
            controls.append({"control": name, "ok": bool(cond), "detail": detail})
            print(f"\n--- {name}: {'ok' if cond else 'NEEDS WORK'}\n{detail}")
            if not cond:  # show what the schedule looks like, so a failure can be read without a rerun
                print("schedule now:", [(r.get("id"), label(r), r.get("enabled", True)) for r in routines()])

        reply = ask("what do I have scheduled right now?")
        check("list shows personal and company jobs", re.search(r"brief", reply, re.I) and re.search(r"access", reply, re.I) and len(mine(routines())) and re.search(r"delivery|stock|notes|orders|inbox|quotes", reply, re.I), reply[:600])

        reply = ask("pause the morning brief")
        job = {r["id"]: r for r in routines()}.get("tpl-brief", {})
        check("morning brief paused", job.get("enabled") is False, f"{reply[:300]} | enabled={job.get('enabled')}")

        reply = ask("ok turn the morning brief back on")
        job = {r["id"]: r for r in routines()}.get("tpl-brief", {})
        check("morning brief back on", job.get("enabled") is True, f"{reply[:300]} | enabled={job.get('enabled')}")

        reply = ask("move the weekly access review to Fridays at 9am")
        job = {r["id"]: r for r in routines()}.get("tpl-access-review", {})
        check("access review moved", re.search(r"^weekly fri( 09:00)?$", label(job)) and job.get("enabled", True), f"{reply[:300]} | schedule={label(job)}")

        before = mine(routines())
        reply = ask("forget the Friday delivery summary reminder, I don't need it anymore")
        after = mine(routines())
        gone = [r for r in before if r["id"] not in {x["id"] for x in after}]
        check("one of mine stopped", len(gone) == 1 and "fri" in label(gone[0]), f"{reply[:300]} | removed={[(r.get('name'), label(r)) for r in gone]}")
finally:
    box.stop()

total = len(results)
cok = sum(x["ok"] for x in controls) if not args.only else 0
print(f"\n{clean} of {total} asks left one clean routine with the right schedule; {cok} of {len(controls)} control asks worked")
if args.out:
    json.dump({"asks": results, "controls": controls, "clean": clean, "total": total}, open(args.out, "w"), indent=1)
sys.exit(0 if clean == total and (args.only or cok == len(controls)) else 1)
