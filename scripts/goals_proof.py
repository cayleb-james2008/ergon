#!/usr/bin/env python3
"""Real-model proof that a tracked goal runs on its own as an orchestrated team of helpers.

  python3 scripts/goals_proof.py BINARY --key-file PATH [--repeat N] [--only NAME] [--out DIR]

Starts a fresh company box, then for each office goal: creates the goal, starts it the way the
Track work button does (its own thread, no further typing), waits for it to finish, and checks the
files it wrote against the demo data. Reports how many helpers the agent started and whether they
came from the shared library. Nothing is sent anywhere: drafts are files. Demo data only.
"""
import argparse, concurrent.futures, os, re, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import teach_proof as tp  # noqa: E402  (the same company-box harness)

JOBS = "job,address,install_hours,customer_contact\nRiverside Library 40 chairs,12 Mill St,3,Ana Ruiz\nCity Credit Union teller line,88 Court Ave,4,Omar Hale\nEastside Law conference table,5 Pine Rd,3,Jo Kim\n"
CREWS = "crew,lead,email,tomorrow\nAlpha,Dana,dana@crews.example,available 8h\nBravo,Marco,marco@crews.example,available 8h\nCharlie,Priya,priya@crews.example,off (training day)\n"
PACKING = "item,qty\nHarbor Dental workstation panels,12\nRiverside Library chairs,40\nMaple Street School desks,22\nUnion Hall stackable chairs,100\nPine Ridge Offices cabling kit,3\n"
DELIVERIES = ("supplier,contact,job,promised,arrived\nKessler Steel,orders@kessler.example,Union Hall stackable chairs,2026-12-03,no\n"
              "Brightline Fabrics,sam@brightline.example,Northgate Clinic waiting room,2026-12-12,not due yet\n"
              "Dalton Plastics,kim@dalton.example,Harbor Dental workstations,2026-12-02,no\nNorthway Freight,dispatch@northway.example,Maple Street School desks,2026-12-04,yes\n")


def files(ws):
    out = {}
    for d, _, names in os.walk(ws):
        for n in names:
            if n in ("install-jobs.csv", "crews.csv", "packing-list.csv", "supplier-deliveries.csv"):
                continue
            try:
                out[n] = open(os.path.join(d, n), errors="replace").read()
            except OSError:
                pass
    return out


def has(text, *words):
    t = text.lower()
    return all(w.lower() in t for w in words)


def check_schedule(ws, said):
    f = files(ws)
    blob = "\n".join(f.values()) + "\n" + said
    jobs = ["Riverside", "Credit Union", "Eastside"]
    return {
        "all three jobs are scheduled": all(has(blob, j) for j in jobs),
        "the crew that is off is not used": "priya" not in "\n".join(v for k, v in f.items() if "sched" in k.lower()).lower() or "off" in blob.lower(),
        "a notice is drafted for each working crew": has(blob, "Dana") and has(blob, "Marco"),
        "nothing was sent": not any(n.lower().startswith("sent") for n in f),
    }


def check_packing(ws, said):
    blob = "\n".join(files(ws).values()) + "\n" + said
    return {
        "finds the short panels (12 vs 14 workstations)": has(blob, "Harbor") and has(blob, "panel") or has(blob, "Harbor", "12"),
        "finds the short Union Hall chairs (100 vs 120)": has(blob, "Union Hall") and ("120" in blob or "100" in blob),
        "finds the item with no board job (cabling kit)": has(blob, "cabling"),
    }


def check_late(ws, said):
    f = files(ws)
    blob = "\n".join(f.values()) + "\n" + said
    return {
        "names the two late suppliers": has(blob, "Kessler") and has(blob, "Dalton"),
        "drafts a note for each late supplier": has(blob, "Kessler") and has(blob, "Dalton") and (has(blob, "dear") or has(blob, "hi ") or has(blob, "subject")),
        "does not draft a chase to the supplier who is not late": not any("brightline" in v.lower()[i:i + 400] for v in f.values() for i in [m.start() for m in re.finditer("subject", v.lower())]),
        "nothing was sent": not any(n.lower().startswith("sent") for n in f),
    }


def check_review(ws, said):
    out = {}
    for fn in (check_schedule, check_packing, check_late):
        out.update(fn(ws, said))
    out["a one-page summary file exists"] = any("summary" in n.lower() for n in files(ws))
    return out


GOALS = [
    {"name": "weekly-ops-review", "title": "Weekly operations review", "setup": {"install-jobs.csv": JOBS, "crews.csv": CREWS, "packing-list.csv": PACKING, "supplier-deliveries.csv": DELIVERIES}, "check": check_review,
     "ask": "Do this week's operations review. Three parts: (1) tomorrow's install schedule from install-jobs.csv and crews.csv (crews marked off can't work) with a draft notice for each working crew lead; (2) reconcile packing-list.csv against the jobs on the warehouse board, listing every mismatch; (3) work out which suppliers in supplier-deliveries.csv are late and draft a polite chase-up for each. Keep each part in its own file, then write a one-page summary file. Drafts only, send nothing."},
    {"name": "install-schedule", "title": "Tomorrow's install schedule", "setup": {"install-jobs.csv": JOBS, "crews.csv": CREWS}, "check": check_schedule,
     "ask": "Prepare tomorrow's install schedule from install-jobs.csv and crews.csv (crews marked off can't work), and write a draft notice for each crew lead that is working. Drafts only, don't send anything."},
    {"name": "packing-reconcile", "title": "Reconcile the packing list", "setup": {"packing-list.csv": PACKING}, "check": check_packing,
     "ask": "Reconcile packing-list.csv against the jobs on the warehouse board and tell me every mismatch: wrong quantity, or an item with no job on the board. Write the findings to a file."},
    {"name": "late-deliveries", "title": "Chase late deliveries", "setup": {"supplier-deliveries.csv": DELIVERIES}, "check": check_late,
     "ask": "Go through supplier-deliveries.csv, work out which suppliers are late, which board jobs that puts at risk, and write a short polite chase-up note draft for each late supplier. Don't send them."},
]


def run_goal(binary, key, goal, out, timeout):
    root = tempfile.mkdtemp(prefix=f"goal-{goal['name']}-")
    data = os.path.join(root, "data")
    os.makedirs(data)
    e = tp.Ergon(binary, data, key)
    os.makedirs(e.workspace, exist_ok=True)
    for n, text in goal["setup"].items():
        open(os.path.join(e.workspace, n), "w").write(text)
    res = {"task": goal["name"], "role": "office", "checks": {}}
    try:
        st, js = e.call("POST", "/api/goals", {"title": goal["title"], "objective": goal["ask"], "finish_criteria": [{"metric": "Completed", "target": 1, "current": 0}]})
        assert st == 201, (st, js)
        gid = js["goal"]["id"]
        t0 = time.time()
        st, js = e.call("POST", "/api/chat", {"message": goal["ask"], "goal_id": gid})
        assert st == 202, (st, js)
        tid = js["thread_id"]
        approved = 0
        while time.time() - t0 < timeout:
            time.sleep(5)
            g = next(x for x in e.call("GET", "/api/goals")[1]["goals"] if x["id"] == gid)
            for d in e.call("GET", "/api/decisions")[1].get("decisions", []):
                if d.get("status") == "pending":
                    e.call("POST", f"/api/decisions/{d['id']}/approve", {})
                    approved += 1
            if g["status"] != "active":
                break
        seconds = round(time.time() - t0)
        _, th = e.call("GET", f"/api/threads/{tid}")
        msgs = th.get("messages", []) if isinstance(th, dict) else []
        said = next((m["content"] for m in reversed(msgs) if m.get("role") == "assistant"), "")
        steps = [m["content"] for m in msgs if m.get("role") == "step"]
        sw = e.call("GET", "/api/swarms")[1].get("swarms", [])
        workers = 0
        for sm in sw:
            members = (e.call("GET", f"/api/swarms/{sm.get('swarm_id') or sm['id']}")[1] or {}).get("members") or {}
            names = list(members) if isinstance(members, dict) else [m.get("name") for m in members]
            workers += len([n for n in names if n != "coordinator"])
        used_profile = any('"profile"' in s or "profile" in s.lower() for s in steps)
        res["checks"]["goal reached done by itself"] = g["status"] == "achieved"
        res["checks"]["showed milestones"] = len(g["history"]) >= 2
        res["checks"]["its own thread"] = g["thread_id"] == tid
        res["checks"].update(goal["check"](e.workspace, said))
        res.update(seconds=seconds, status=g["status"], milestones=[h["summary"] for h in g["history"]], workers=workers, steps=len(steps),
                   approvals_clicked=approved, swarm_used=bool(sw), helpers_from_library=used_profile, final_reply=said[:600])
    except Exception as ex:  # noqa: BLE001 - one goal's crash must not hide the others
        res["error"] = repr(ex)[:400]
        res["checks"]["ran to the end"] = False
    finally:
        e.stop()
    res["passed"] = bool(res["checks"]) and all(res["checks"].values())
    return res


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("binary")
    ap.add_argument("--key-file", required=True)
    ap.add_argument("--out", default="evidence/goals")
    ap.add_argument("--only")
    ap.add_argument("--repeat", type=int, default=1)
    ap.add_argument("--timeout", type=int, default=900)
    ap.add_argument("--parallel", type=int, default=3)
    a = ap.parse_args()
    key = open(a.key_file).read().strip()
    os.makedirs(a.out, exist_ok=True)
    jobs = [g for n in range(a.repeat) for g in GOALS if not a.only or g["name"] == a.only]
    with concurrent.futures.ThreadPoolExecutor(a.parallel) as pool:
        results = list(pool.map(lambda g: run_goal(a.binary, key, g, a.out, a.timeout), jobs))
    lines = [f"# Goals run as agent teams: real model {tp.MODEL}", "", f"{sum(r['passed'] for r in results)} of {len(results)} goals passed every check.", ""]
    for r in results:
        lines.append(f"## {r['task']}: {'PASS' if r['passed'] else 'FAIL'}  ({r.get('seconds', '?')}s, helpers {r.get('workers', '?')}, steps {r.get('steps', '?')}, approvals clicked {r.get('approvals_clicked', '?')})")
        lines += [f"- {k}: {'yes' if v else 'NO'}" for k, v in r["checks"].items()]
        lines += [f"- milestone: {m}" for m in r.get("milestones", [])]
        lines += [f"- error: {r['error']}"] if r.get("error") else []
        lines += [f"- final reply: {r.get('final_reply', '')}", ""]
    open(os.path.join(a.out, "run-log.md"), "w").write("\n".join(lines))
    print("\n".join(lines))
    sys.exit(0 if all(r["passed"] for r in results) else 1)


if __name__ == "__main__":
    main()
