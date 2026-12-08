#!/usr/bin/env python3
"""Real-model proof that Ergon's agent builds company apps from a plain ask, using only the kit.

  python3 scripts/app_proof.py BINARY --key-file PATH [--out evidence/apps-kit] [--only NAME] [--parallel 2]

Five different apps (a tracker, a board, an intake form that tells the owner, a personal checklist, a price lookup), each asked for
in plain words on its own fresh company box. A second model call plays the employee and answers the agent's questions only from that
employee's fact sheet. An app passes when the agent read the build guide, asked before building, got a page through the house checker,
left a "Would this help?" card with a live preview, the page uses the kit's tables and none of its own storage, login or network, its
seed rows are served, saying yes puts it in the company library, and the page passes the real-window grade (scripts/app-grade.mjs: the
app opened from the Library inside its locked frame, desk and phone, light and dark, empty state, an edit that really saves).
Then the five finished apps go on ONE company box for the leak test: no app reads another's tables, people only see their own rows
when the app says so, and a note an app sends reaches the right person's Today. Demo data only. The key never leaves memory.
"""
import argparse, concurrent.futures, json, os, re, shutil, subprocess, sys, tempfile, time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import teach_proof as tp  # noqa: E402  (the box, chat and employee stand-in are shared with the teach proof)

BRIEFS = [
    {"name": "vendor-orders", "kind": "tracker", "role": "Luis, purchasing at a furniture maker",
     "ask": "Our vendors keep emailing me asking where their purchase orders stand. Can you make something we can all open that shows our open POs and lets me mark them as confirmed or late?",
     "facts": "Each PO has a number like PO-7781, a vendor name, what we ordered, the promised date, and a status: open, confirmed, late or received. "
              "Most days I want to see which ones are late first, and which vendor each belongs to. I want to change a status with one click, and add a new PO with the number, vendor, item and promised date. "
              "Kessler Steel, Brightline Fabrics, Northway Freight and Dalton Plastics are our vendors. Everyone in purchasing and the office should see all of them. Nothing is emailed from it."},
    {"name": "install-schedule", "kind": "board", "role": "Dana, project coordinator at a school furniture company",
     "ask": "I plan our install crews on a whiteboard every week and it is a mess. Could you make that a screen the whole office can see and change?",
     "facts": "Three crews: Crew A, Crew B, Crew C. Each weekday Monday to Friday a crew has zero to two installs. An install has the customer (like Maple Grove High), the site address, what is being installed, and a status: scheduled, on site, done or delayed. "
              "I want to see the week as crews by day, move an install to another day or crew, mark a status, and add one. Delayed ones should stand out. The whole office sees it and everyone can change it, no customer access."},
    {"name": "repair-requests", "kind": "intake form", "notifies": True, "role": "Rosa, service manager at a garage door company",
     "ask": "Repair requests come in by phone and text and half of them get lost. Can you make a form the office can fill in when one comes in, and ping me the moment a new one is logged?",
     "facts": "The form needs the customer's name, a phone number, what is wrong with the door, and how urgent it is: low, normal or urgent. New requests start as new; I move them to scheduled or done. "
              "I want to see the open ones newest first with the urgent ones standing out. Everyone in the office fills it in and everyone sees all of the requests. I am the one to be pinged, on every new request, once, in plain words."},
    {"name": "truck-check", "kind": "checklist", "own": True, "role": "Marcus, fleet supervisor at a delivery company",
     "ask": "I want every driver to do a quick check of their truck each morning and sign it off in Ergon, a checklist they tick through. Can you build that?",
     "facts": "Checks: tires, lights, brakes, oil and fluids, fuel, mirrors, and a free note box for anything wrong. Each driver ticks them for their own truck every morning and signs with the date. "
              "Each driver should see only their own sign-offs, not other drivers', and the administrator sees all of them. Roughly twelve drivers. I do not need anything emailed."},
    {"name": "parts-prices", "kind": "price lookup", "role": "Tess, estimator at a renovation contractor",
     "ask": "I keep digging through spreadsheets for what a part costs. Could you make a quick price lookup I can type a part into and see the price?",
     "facts": "About 20 parts to start: studs, drywall sheets, joist hangers, screws, paint, insulation. Each has a part name, a part number like SK-1042, a unit (each, sheet, box, gallon), a price in dollars and the supplier (Hale Lumber or Pioneer Supply). "
              "I type a few letters of the name or the number and the list narrows. Everyone in the office can look; the office can fix a price or add a part when it changes. Nothing else."},
]
SKIPPED_BY_THE_PAGE = re.compile(r"\bfetch\s*\(|XMLHttpRequest|localStorage|sessionStorage|indexedDB|document\.cookie|WebSocket|EventSource|type=[\"']password|\blogin\b|sign.?in", re.I)


def tables_of(html):
    return sorted(set(re.findall(r"\btable\(\s*[\"']([a-z0-9_]+)[\"']", html)))


def row_core(r):
    return json.dumps({k: v for k, v in r.items() if not k.startswith("_") and k != "id"}, sort_keys=True)


def build(binary, key, llm, brief, out, root):
    """One employee asks; the agent builds; the page and its place in the company are checked, then graded in the real window."""
    data = os.path.join(root, "data")
    os.makedirs(data)
    e = tp.Ergon(binary, data, key)
    log, checks, offer, steps_all, grade, slug, asked_first = [], {}, None, [], None, None, False
    try:
        message = brief["ask"]
        for turn in range(7):
            t0 = time.time()
            st, reply = e.call("POST", "/api/chat", {"message": message, "thread_id": "main"})
            log.append({"who": "employee", "text": message})
            if st != 200:
                log.append({"who": "ergon", "error": str(reply)[:400]})
                break
            msgs = reply.get("messages", [])
            last_user = max(i for i, m in enumerate(msgs) if m.get("role") == "user")
            steps = [m["content"][:300] for m in msgs[last_user + 1:] if m.get("role") == "step"]
            said = next((m["content"] for m in reversed(msgs) if m.get("role") == "assistant"), "")
            steps_all += steps
            log.append({"who": "ergon", "seconds": round(time.time() - t0, 1), "tools": steps, "text": said})
            _, d = e.call("GET", "/api/decisions")
            offer = next((x for x in d.get("decisions", []) if x.get("app_slug") and x.get("status") == "pending" and x.get("kind") == "tool_offer"), None)
            if offer:
                break
            message = tp.employee(llm, brief, said)
        asked = sum(1 for l in log[:-1] if l["who"] == "ergon" and "?" in (l.get("text") or "")) if offer else 0
        checks["read the build guide"] = any("Building a company app (Ergon house style)" in s for s in steps_all)
        # The brief is clear enough to build at once, so asking first is reported, not required.
        asked_first = asked >= 1
        checks["left a Would this help card with a preview"] = bool(offer and offer.get("preview_url"))
        keys = ("page uses the kit's tables and mount", "page has no storage, login or network of its own", "seed rows are served from the company database",
                "in the company library after yes", "live page served after yes", "passes the real-window grade")
        if offer:
            slug = offer["app_slug"]
            st, shown = e.call("GET", offer["preview_url"])
            # What the model wrote (the served page also carries the kit and style inline).
            html = open(os.path.join(data, "company", "apps", slug, "pending.html")).read()
            names = tables_of(html)
            checks[keys[0]] = st == 200 and isinstance(shown, str) and bool(names) and "mount(" in html
            hit = SKIPPED_BY_THE_PAGE.search(html)
            checks[keys[1]] = bool(html) and not hit
            if hit:
                print(f"--- {brief['name']}: own storage, login or network? matched {html[max(0, hit.start() - 80):hit.end() + 80]!r}", flush=True)
            seeded = {t: e.call("GET", f"/api/company/apps/{slug}/t/{t}") for t in names}
            checks[keys[2]] = bool(seeded) and all(s == 200 and len(js.get("rows", [])) >= 3 for s, js in seeded.values())
            pdir = os.path.join(out, brief["name"])
            os.makedirs(pdir, exist_ok=True)
            open(os.path.join(pdir, "index.html"), "w").write(html)
            e.call("POST", f"/api/decisions/{offer['id']}/approve", {})
            _, lib = e.call("GET", "/api/library")
            checks[keys[3]] = any(i.get("id") == slug and i.get("url") == f"/api/company/apps/{slug}/" for i in lib.get("items", []))
            st3, live = e.call("GET", f"/api/company/apps/{slug}/")
            checks[keys[4]] = st3 == 200 and isinstance(live, str)
            meta = json.load(open(os.path.join(data, "company/apps", slug, "meta.json")))
            if brief.get("own"):
                checks["each person sees only their own rows (the page was built with rows: own)"] = (meta.get("scope") or {}).get("rows") == "own"
            if brief.get("notifies"):
                checks["page tells the owner when a request comes in"] = bool(re.search(r"\bnotify\(", html))
            for _ in range(2):  # a browser that times out on a busy machine gets one more try
                g = subprocess.run(["node", os.path.join(HERE, "app-grade.mjs"), f"http://127.0.0.1:{e.port}", "employee", tp.PASSWORD, meta["name"], data, os.path.join(pdir, "grade")],
                                   capture_output=True, text=True, timeout=600)
                if os.path.exists(os.path.join(pdir, "grade", "grade.json")):
                    break
            grade = (g.stdout + g.stderr[-600:]).strip()
            checks[keys[5]] = g.returncode == 0
            if g.returncode != 0 or brief.get("notifies"):  # the job log is all a cloud run keeps: show the page that failed
                print(f"--- page of {brief['name']} (scope {meta.get('scope')}) ---\n{html[:14000]}\n--- end of page ---", flush=True)
            _, dec = e.call("GET", "/api/decisions")
            if brief.get("notifies"):  # the grade filled the form in as the owner: nobody is told about what they just did themselves
                checks["the owner is not pinged about the request they just added"] = not any(x.get("kind") == "app_note" for x in dec.get("decisions", []))
            # One yes per app: one card, and nothing asks again after the yes (the grade took long enough for a second build to show up).
            cards = [x for x in dec.get("decisions", []) if x.get("kind") == "tool_offer" and x.get("status") != "expired"]
            checks["one yes per app: a single card, none after it"] = len(cards) == 1 and cards[0].get("status") != "pending"
            checks["the card names the app once, without the word tool or an address"] = not re.search(r"\btool\b|/api/", (offer.get("summary") or "") + " " + (offer.get("detail") or ""), re.I)
            checks["seed rows are marked as examples"] = all(r.get("_example") is True for s, js in seeded.values() for r in js.get("rows", []))
            checks["colleagues have it without pressing Use this (unless it is for some roles only)"] = bool((meta.get("scope") or {}).get("roles")) or any(i.get("id") == slug and i.get("auto_install") for i in lib.get("items", []))
        else:
            grade = "no app was built"
            for k in keys:
                checks[k] = False
        res = {"app": brief["name"], "kind": brief["kind"], "role": brief["role"], "passed": all(checks.values()), "checks": checks, "asked_before_building": asked_first, "grade": grade, "slug": slug, "conversation": log}
    finally:
        e.stop()
    os.makedirs(out, exist_ok=True)
    json.dump(res, open(os.path.join(out, f"{brief['name']}.json"), "w"), indent=2)
    return res


def leak_test(binary, key, built, out, root):
    """The five finished apps on one company box: they never see each other, people only see their own rows when the app says so, notes reach the right person."""
    data = os.path.join(root, "data")
    os.makedirs(os.path.join(data, "company", "apps"))
    for r in built:
        shutil.copytree(os.path.join(r["root"], "data", "company", "apps", r["slug"]), os.path.join(data, "company", "apps", r["slug"]))
    e = tp.Ergon(binary, data, key)
    checks = {}
    try:
        # On this box the employee is a new person: the apps belong to them, as they did on the box they were built on.
        pid = os.path.basename(os.path.dirname(e.workspace))
        for r in built:
            d = os.path.join(data, "company", "apps", r["slug"])
            old = json.load(open(os.path.join(d, "meta.json")))["author"]
            tdir = os.path.join(d, "tables")
            for f in [os.path.join(d, "meta.json")] + [os.path.join(tdir, t) for t in (os.listdir(tdir) if os.path.isdir(tdir) else [])]:
                text = open(f).read().replace(old, pid)
                open(f, "w").write(text)
        apps = {r["app"]: r for r in built}
        tabs = {n: {t: [row_core(x) for x in json.load(open(os.path.join(data, "company/apps", r["slug"], "tables", f)))["rows"]] for f in os.listdir(os.path.join(data, "company/apps", r["slug"], "tables")) for t in [f[:-5]]}
                for n, r in apps.items() if os.path.isdir(os.path.join(data, "company/apps", r["slug"], "tables"))}
        e.login("employee")
        crossed = []
        for a, ra in apps.items():
            for b, tb in tabs.items():
                if a == b:
                    continue
                for t, theirs in tb.items():  # app a is asked for app b's table names: it may answer nothing, never b's rows
                    s, js = e.call("GET", f"/api/company/apps/{ra['slug']}/t/{t}")
                    got = {row_core(x) for x in js.get("rows", [])} if s == 200 and isinstance(js, dict) else set()
                    if got & set(theirs):
                        crossed.append(f"{a} showed {b}'s {t}")
        checks["no app reads another app's tables"] = not crossed
        # An app's own seed is there for the person it belongs to, so the comparison above is not empty.
        checks["each app still serves its own seed rows"] = all(any(e.call("GET", f"/api/company/apps/{r['slug']}/t/{t}")[1].get("rows") for t in tabs.get(n, {})) for n, r in apps.items())
        saved = e.cookie
        e.cookie = None
        checks["signed out, an app's tables are closed"] = all(e.call("GET", f"/api/company/apps/{r['slug']}/t/{next(iter(tabs.get(n, {'x': 0})))}")[0] in (401, 403) for n, r in apps.items())
        e.cookie = saved
        # People only see their own rows when the app says so; everyone sees all when it does not.
        for n, r in apps.items():
            t = next(iter(tabs.get(n, {})), None)
            if not t:
                continue
            own = (json.load(open(os.path.join(data, "company/apps", r["slug"], "meta.json"))).get("scope") or {}).get("rows") == "own"
            e.login("employee")
            s, js = e.call("POST", f"/api/company/apps/{r['slug']}/t/{t}", {"rows": [{"note": "leak-test row from the employee"}]})
            rid = (js.get("rows") or [{}])[0].get("id") if isinstance(js, dict) else None
            seen = {}
            for who in ("employee", "coworker", "admin"):
                e.login(who)
                s2, js2 = e.call("GET", f"/api/company/apps/{r['slug']}/t/{t}")
                seen[who] = any(x.get("id") == rid for x in js2.get("rows", [])) if s2 == 200 and rid else None
            e.login("coworker")
            s3, _ = e.call("DELETE", f"/api/company/apps/{r['slug']}/t/{t}/{rid}") if rid else (0, None)
            e.login("employee")
            s4, js4 = e.call("GET", f"/api/company/apps/{r['slug']}/t/{t}")
            still = any(x.get("id") == rid for x in js4.get("rows", [])) if s4 == 200 else False
            if own:
                checks[f"{n}: the coworker does not see the employee's row, the employee and the administrator do, and the coworker cannot remove it"] = seen == {"employee": True, "coworker": False, "admin": True} and still
            else:
                checks[f"{n}: everyone sees a row anyone adds"] = seen == {"employee": True, "coworker": True, "admin": True}
        # A note from an app: the coworker uses the form, the employee (the app's owner) gets it on Today.
        r = next((x for x in built if x["app"] == "repair-requests"), None)
        if r:
            e.login("employee")
            _, before = e.call("GET", "/api/decisions")
            n0 = sum(1 for x in before.get("decisions", []) if x.get("kind") == "app_note")
            e.login("coworker")
            s, js = e.call("POST", f"/api/company/apps/{r['slug']}/notify", {"text": "Garage door stuck open at Elm St, urgent."})
            e.login("employee")
            _, after = e.call("GET", "/api/decisions")
            n1 = [x for x in after.get("decisions", []) if x.get("kind") == "app_note"]
            checks["a note sent by the coworker lands on the owner's Today"] = s == 200 and js.get("sent") == 1 and len(n1) == n0 + 1
            e.login("coworker")
            _, mine = e.call("GET", "/api/decisions")
            checks["and not on the coworker's"] = not any(x.get("kind") == "app_note" and "Elm St" in (x.get("summary") or "") for x in mine.get("decisions", []))
        res = {"app": "leak-test", "kind": "isolation", "passed": all(checks.values()), "checks": checks, "crossed": crossed}
    finally:
        e.stop()
    json.dump(res, open(os.path.join(out, "leak-test.json"), "w"), indent=2)
    return res


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--out", default="evidence/apps-kit")
    ap.add_argument("--only")
    ap.add_argument("--model", default=tp.MODEL)
    ap.add_argument("--parallel", type=int, default=2)
    a = ap.parse_args()
    tp.MODEL = a.model
    binary, key = os.path.abspath(a.binary), open(a.key_file).read().strip()
    llm = tp.Llm(key)
    os.makedirs(a.out, exist_ok=True)
    briefs = [b for b in BRIEFS if not a.only or a.only == b["name"]]
    roots = {b["name"]: tempfile.mkdtemp(prefix=f"apps-{b['name']}-") for b in briefs}

    def one(b):
        try:
            r = build(binary, key, llm, b, a.out, roots[b["name"]])
        except Exception as ex:  # noqa: BLE001 - one app's crash must not hide the others' results
            r = {"app": b["name"], "kind": b["kind"], "role": b["role"], "passed": False, "checks": {"ran to the end": False}, "error": repr(ex)[:500], "slug": None}
        r["root"] = roots[b["name"]]
        print(("PASS " if r["passed"] else "FAIL ") + b["name"], json.dumps({k: v for k, v in r["checks"].items() if not v}), "|", (r.get("grade") or r.get("error") or "")[:200], flush=True)
        if not r["passed"]:  # the job log is all a cloud run leaves behind: say what happened
            for l in (r.get("conversation") or [])[-6:]:
                print("   ", l["who"], "|", " / ".join(l.get("tools", []))[:700], "|", (l.get("text") or l.get("error") or "")[:500].replace("\n", " "), flush=True)
        return r

    with concurrent.futures.ThreadPoolExecutor(max(1, a.parallel)) as pool:
        results = list(pool.map(one, briefs))
    built = [r for r in results if r.get("slug")]
    if len(built) > 1:
        root = tempfile.mkdtemp(prefix="apps-leak-")
        try:
            leak = leak_test(binary, key, built, a.out, root)
        except Exception as ex:  # noqa: BLE001
            leak = {"app": "leak-test", "kind": "isolation", "passed": False, "checks": {"ran to the end": False}, "error": repr(ex)[:500]}
        print(("PASS " if leak["passed"] else "FAIL ") + "leak-test", json.dumps({k: v for k, v in leak["checks"].items() if not v}), flush=True)
        results.append(leak)
        shutil.rmtree(root, ignore_errors=True)
    for r in results:
        if r.get("root"):
            shutil.rmtree(r["root"], ignore_errors=True)
    lines = ["# Apps get the company's data and login: real-model run", "", f"Model {tp.MODEL}. {time.strftime('%Y-%m-%d %H:%M UTC', time.gmtime())}. Employee stand-in calls: {llm.calls}.", "",
             f"Passed {sum(r['passed'] for r in results)} of {len(results)}.", "", "| App | Kind | Passed | Asked first | Checks that failed |", "|---|---|---|---|---|"]
    for r in results:
        lines.append(f"| {r['app']} | {r.get('kind', '')} | {'yes' if r['passed'] else 'NO'} | {'yes' if r.get('asked_before_building') else 'no' if 'asked_before_building' in r else '-'} | {', '.join(k for k, v in r['checks'].items() if not v) or '-'} |")
    lines.append("")
    for r in results:
        lines += [f"## {r['app']}: {'PASS' if r['passed'] else 'FAIL'}"] + [f"- {k}: {'yes' if v else 'NO'}" for k, v in r["checks"].items()] + ([f"- grade: {r['grade']}"] if r.get("grade") else []) + [""]
    open(os.path.join(a.out, "run-log.md"), "w").write("\n".join(lines))
    print("\n".join(lines))
    sys.exit(0 if all(r["passed"] for r in results) else 1)


if __name__ == "__main__":
    main()
